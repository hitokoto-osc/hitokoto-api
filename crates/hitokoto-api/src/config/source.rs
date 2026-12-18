//! Merge only recognized overrides. Never emit raw YAML, dotenv lines or environment values.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{Arg, ArgAction, Command};
use config::{Config as Layers, Map, Source, Value as Setting};
use serde_json::Value;
use snafu::{ResultExt as _, Snafu, ensure};
use tempfile::NamedTempFile;

use super::settings::{Config, StatsCommand};

#[derive(Debug, Snafu)]
pub enum ConfigError {
    #[snafu(display("cannot access {stage}: {source}"))]
    Io {
        stage: &'static str,
        source: io::Error,
    },
    #[snafu(display("invalid YAML configuration"))]
    Yaml { source: yaml_serde::Error },
    #[snafu(display("invalid legacy config.json"))]
    Legacy { source: serde_json::Error },
    #[snafu(display("configuration migration failed verification"))]
    Migration,
    #[snafu(display("invalid .env file"))]
    Dotenv { source: dotenvy::Error },
    #[snafu(display("invalid configuration layer"))]
    Layer { source: config::ConfigError },
    #[snafu(display("configuration has an invalid value type"))]
    Type { source: serde_json::Error },
    #[snafu(display("configuration value is not UTF-8"))]
    Encoding,
    #[snafu(display("invalid sentence synchronization limits"))]
    InvalidLimits,
    #[snafu(display("server.accept must be primary or shared"))]
    InvalidMode,
    #[snafu(display("invalid server.hosts list"))]
    InvalidHosts,
    #[snafu(display("invalid requests.save_interval_ms, requests.hosts or redis.database"))]
    InvalidStatistics,
}

const KEYS: &[&str] = &[
    "api_name",
    "workers",
    "log_path",
    "json_logging",
    "dev",
    "server.port",
    "server.hosts",
    "server.accept",
    "server.compress_body",
    "requests.hosts",
    "requests.save_interval_ms",
    "redis.host",
    "redis.port",
    "redis.database",
    "redis.password",
    "redis.username",
    "telemetry.error",
    "telemetry.performance",
    "telemetry.debug",
    "sentences.local_dir",
    "sentences.index_url",
    "sentences.files_url",
    "sentences.timeout_ms",
    "sentences.max_file_bytes",
    "sentences.sync_cron",
    "sentences.startup_retries",
    "sentences.retain",
    "sentences.integrity",
    "sentences.reload_jitter_ms",
];

// Config::try_from (the serializer) omits empty lists. Directly deserialize
// into the source map so an explicit [] replaces the lower-priority list.
#[derive(Clone)]
struct Overlay(Map<String, Setting>);

impl std::fmt::Debug for Overlay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Overlay [redacted]")
    }
}

impl Source for Overlay {
    fn clone_into_box(&self) -> Box<dyn Source + Send + Sync> {
        Box::new(self.clone())
    }
    fn collect(&self) -> Result<Map<String, Setting>, config::ConfigError> {
        Ok(self.0.clone())
    }
}

impl Overlay {
    fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Result<Self, ConfigError> {
        let mut values = Map::new();
        for (key, raw) in pairs {
            let key = key.to_ascii_lowercase();
            if !KEYS.contains(&key.as_str()) || raw == "undefined" {
                continue;
            }
            let value = if matches!(key.as_str(), "redis.password" | "redis.username") {
                Value::String(raw)
            } else {
                serde_json::from_str::<Value>(&raw).unwrap_or(Value::String(raw))
            };
            // Node test runners and deployment scripts also export DEV=0/1.
            let value = match (key.as_str(), value.as_u64()) {
                ("dev", Some(flag @ 0..=1)) => Value::Bool(flag == 1),
                _ => value,
            };
            values.insert(key, serde_json::from_value(value).context(TypeSnafu)?);
        }
        Ok(Self(values))
    }
}

fn command() -> Command {
    let mut command = Command::new("hitokoto-api")
        .arg(
            Arg::new("export-requests")
                .long("export-requests")
                .action(ArgAction::SetTrue)
                .help("Export stopped redb statistics to requests.json for v2"),
        )
        .arg(
            Arg::new("import-requests")
                .long("import-requests")
                .action(ArgAction::SetTrue)
                .conflicts_with("export-requests")
                .help("Resume from v2 requests.json after a rollback"),
        )
        .version(env!("CARGO_PKG_VERSION"))
        .disable_version_flag(true)
        .arg(
            Arg::new("version")
                .short('v')
                .long("version")
                .action(ArgAction::Version),
        )
        .arg(
            Arg::new("config_file")
                .short('c')
                .long("config_file")
                .value_parser(clap::value_parser!(PathBuf)),
        );
    for &key in KEYS {
        if key == "redis.password" {
            continue;
        }
        let mut arg = Arg::new(key).long(key).value_name("VALUE");
        if key == "dev" {
            arg = arg.short('D').num_args(0..=1).default_missing_value("true");
        }
        command = command.arg(arg);
    }
    command
}

pub(crate) fn load() -> Result<Config, ConfigError> {
    let matches = command().get_matches();
    let dir = match env::var_os("HITOKOTO_DATA_DIR") {
        Some(path) => PathBuf::from(path),
        None => env::current_exe()
            .context(IoSnafu {
                stage: "executable path",
            })?
            .with_file_name("data"),
    };
    let cli = KEYS.iter().filter_map(|&key| {
        if key == "redis.password" {
            return None;
        }
        matches
            .get_one::<String>(key)
            .map(|v| (key.to_owned(), v.clone()))
    });
    let mut process = Vec::new();
    for (key, raw) in env::vars_os() {
        let Some(key) = key.to_str().map(str::to_ascii_lowercase) else {
            continue;
        };
        if KEYS.contains(&key.as_str()) {
            process.push((key, raw.into_string().map_err(|_| ConfigError::Encoding)?));
        }
    }
    let mut config = resolve(
        &dir,
        matches
            .get_one::<PathBuf>("config_file")
            .map(PathBuf::as_path),
        cli,
        process,
    )?;
    config.stats_command = if matches.get_flag("export-requests") {
        Some(StatsCommand::Export)
    } else if matches.get_flag("import-requests") {
        Some(StatsCommand::Import)
    } else {
        None
    };
    Ok(config)
}

fn resolve(
    dir: &Path,
    explicit: Option<&Path>,
    cli: impl IntoIterator<Item = (String, String)>,
    process: impl IntoIterator<Item = (String, String)>,
) -> Result<Config, ConfigError> {
    let default = dir.join("config.yml");
    let file = explicit.unwrap_or(&default);
    let legacy = dir.join("config.json");
    let exists = file.try_exists().context(IoSnafu { stage: "YAML file" })?;
    if legacy.try_exists().context(IoSnafu {
        stage: "legacy configuration",
    })? {
        if exists {
            eprintln!("both YAML and legacy config.json exist; using YAML");
        } else {
            migrate(&legacy, file)?;
        }
    }
    let yaml = match fs::read(file) {
        Ok(bytes) => yaml_serde::from_slice::<Option<Map<String, Setting>>>(&bytes)
            .context(YamlSnafu)?
            .unwrap_or_default(),
        Err(e) if e.kind() == io::ErrorKind::NotFound && explicit.is_none() => Map::new(),
        Err(source) => {
            return Err(ConfigError::Io {
                stage: "YAML file",
                source,
            });
        }
    };
    // Use a sibling even for a custom -c path. Do not traverse parents
    // or mutate the process environment (including in concurrent tests).
    let dotenv = file.with_file_name(".env");
    let pairs = if dotenv
        .try_exists()
        .context(IoSnafu { stage: ".env file" })?
    {
        dotenvy::from_path_iter(&dotenv)
            .context(DotenvSnafu)?
            .collect::<Result<Vec<_>, _>>()
            .context(DotenvSnafu)?
    } else {
        Vec::new()
    };
    let merged = Layers::builder()
        .add_source(Overlay(yaml))
        .add_source(Overlay::from_pairs(pairs)?)
        .add_source(Overlay::from_pairs(cli)?)
        .add_source(Overlay::from_pairs(process)?)
        .build()
        .context(LayerSnafu)?;
    // Keep JSON types intact instead of letting config coerce numbers into strings.
    let value = merged.try_deserialize::<Value>().context(LayerSnafu)?;
    let mut config: Config = serde_json::from_value(value).context(TypeSnafu)?;
    config.data_dir = dir.to_owned();
    config.requests.hosts.sort();
    config.requests.hosts.dedup();
    ensure!(
        (1..=i32::MAX as u64).contains(&config.requests.save_interval_ms)
            && !config
                .requests
                .hosts
                .iter()
                .any(|host| host.trim().is_empty())
            && config.redis.database >= 0,
        InvalidStatisticsSnafu
    );
    ensure!(
        matches!(config.server.accept.as_str(), "" | "primary" | "shared"),
        InvalidModeSnafu
    );
    let sentences = &mut config.sentences;
    sentences.root = dir.join("sentences");
    ensure!(
        (1..=i32::MAX as u32).contains(&sentences.timeout_ms)
            && sentences.max_file_bytes > 0
            && sentences.retain > 0
            && sentences.startup_retries > 0,
        InvalidLimitsSnafu
    );
    config
        .log_path
        .get_or_insert_with(|| dir.join("logs/hitokoto_error.log"));
    Ok(config)
}

fn migrate(legacy: &Path, target: &Path) -> Result<(), ConfigError> {
    let read = IoSnafu {
        stage: "legacy configuration",
    };
    let value: Value =
        serde_json::from_slice(&fs::read(legacy).context(read)?).context(LegacySnafu)?;
    ensure!(value.is_object(), MigrationSnafu);
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let write = IoSnafu {
        stage: "configuration migration",
    };
    fs::create_dir_all(parent).context(write)?;
    let mut temp = NamedTempFile::new_in(parent).context(write)?;
    let encoded = yaml_serde::to_string(&value).context(YamlSnafu)?;
    temp.write_all(encoded.as_bytes()).context(write)?;
    temp.as_file().sync_all().context(write)?;
    let saved: Value =
        yaml_serde::from_slice(&fs::read(temp.path()).context(write)?).context(YamlSnafu)?;
    ensure!(saved == value, MigrationSnafu);
    // No overwrite if a concurrent writer installed YAML in the meantime.
    temp.persist_noclobber(target)
        .map_err(|e| e.error)
        .context(write)?;
    Ok(())
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
