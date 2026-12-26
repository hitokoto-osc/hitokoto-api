//! Merge prefixed environment overrides. Never emit raw YAML, dotenv lines or environment values.

use std::env;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::{Arg, ArgAction, Command};
use config::{Config as Layers, Environment, Map, Source, Value as Setting};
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
    #[snafu(display("invalid management environment (expected true/false and port 1..=65535)"))]
    Management,
    #[snafu(display(
        "invalid management push environment (expected an origin, one token source and interval 1..=15 seconds)"
    ))]
    Push,
}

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

// Filter before decoding values. In particular, the data directory is an
// OS path and may be non-UTF-8. Reject config path syntax such as dots or
// brackets here so only double underscores can introduce nested keys.
fn setting_name(key: &str) -> bool {
    let key = key.to_ascii_uppercase();
    let Some(name) = key.strip_prefix("HITOKOTO_") else {
        return false;
    };
    !matches!(name, "DATA_DIR" | "NO_UPDATE_CHECK" | "BANNER")
        && !name.starts_with("TEST_")
        && !matches!(
            name.split("__").next(),
            Some("TELEMETRY" | "MANAGEMENT" | "SENTRY")
        )
        && name.split("__").all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

fn environment(pairs: impl IntoIterator<Item = (String, String)>) -> Environment {
    let source = pairs
        .into_iter()
        .filter(|(key, _)| setting_name(key))
        .collect();
    // Preserve strings (including numeric-looking IDs and credentials).
    // Only typed fields deserialize as numbers, flags or lists.
    Environment::with_prefix("HITOKOTO")
        .prefix_separator("_")
        .separator("__")
        .source(Some(source))
}

fn command() -> Command {
    Command::new("hitokoto-api")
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
        )
        .arg(
            Arg::new("dev")
                .short('D')
                .long("dev")
                .action(ArgAction::SetTrue)
                .help("Enable development routes and logging"),
        )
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
    let mut process = Vec::new();
    for (key, raw) in env::vars_os() {
        if let Some(key) = key.to_str().filter(|key| setting_name(key)) {
            process.push((
                key.to_owned(),
                raw.into_string().map_err(|_| ConfigError::Encoding)?,
            ));
        }
    }
    let mut config = resolve(
        &dir,
        matches
            .get_one::<PathBuf>("config_file")
            .map(PathBuf::as_path),
        matches.get_flag("dev"),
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
    dev: bool,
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
    let mut yaml = match fs::read(file) {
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
    let before = yaml.len();
    yaml.retain(|key, _| keep_setting(key));
    warn_if_stripped(before, yaml.len());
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
    let cli = if dev {
        Map::from([("dev".to_owned(), Setting::from(true))])
    } else {
        Map::new()
    };
    let merged = Layers::builder()
        .add_source(Overlay(yaml))
        .add_source(environment(pairs))
        .add_source(Overlay(cli))
        .add_source(environment(process))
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

// Filter before merging, including explicit false, null and legacy JSON keys.
fn keep_setting(key: &str) -> bool {
    !matches!(
        key.to_ascii_lowercase().as_str(),
        "management" | "telemetry" | "sentry"
    )
}

fn warn_if_stripped(before: usize, after: usize) {
    if before != after {
        eprintln!(
            "ignoring management/telemetry/sentry in configuration file, use process environment variables only"
        );
    }
}

fn migrate(legacy: &Path, target: &Path) -> Result<(), ConfigError> {
    let read = IoSnafu {
        stage: "legacy configuration",
    };
    let mut value: Value =
        serde_json::from_slice(&fs::read(legacy).context(read)?).context(LegacySnafu)?;
    ensure!(value.is_object(), MigrationSnafu);
    // Never copy ignored credentials into the migrated file.
    if let Some(fields) = value.as_object_mut() {
        let before = fields.len();
        fields.retain(|key, _| keep_setting(key));
        warn_if_stripped(before, fields.len());
    }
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
