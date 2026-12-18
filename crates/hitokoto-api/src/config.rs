use std::path::PathBuf;
use std::{env, fs, io};

use clap::Parser;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::snapshot::IntegrityMode;

#[derive(Parser)]
#[command(version, disable_version_flag = true)]
struct Args {
    #[arg(short = 'c', long = "config_file")]
    file: Option<PathBuf>,
    #[arg(short = 'v', long, action = clap::ArgAction::Version)]
    version: (),
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("cannot read configuration: {0}")]
    Io(#[from] io::Error),
    // YAML diagnostics may quote credential values.
    #[error("invalid configuration: check YAML and environment value types")]
    Invalid,
    #[error("set sentences.local_dir to a local bundle directory")]
    MissingDirectory,
    #[error("server.accept must be primary or shared")]
    InvalidMode,
    #[error("invalid server.hosts list")]
    InvalidHosts,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Config {
    pub(crate) api_name: String,
    pub(crate) workers: u16,
    pub(crate) server: Server,
    pub(crate) sentences: Sentences,
}

#[derive(Deserialize)]
#[serde(default)]
pub(crate) struct Server {
    pub(crate) port: u16,
    pub(crate) compress_body: bool,
    accept: String,
    hosts: Option<Hosts>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            port: 8000,
            compress_body: true,
            accept: "primary".into(),
            hosts: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Hosts {
    List(Vec<String>),
    Text(String),
}

impl Server {
    pub(crate) fn addresses(&self) -> Result<Vec<&str>, ConfigError> {
        let mut result = Vec::new();
        match &self.hosts {
            Some(Hosts::List(hosts)) => {
                for host in hosts {
                    let host = host.trim();
                    if host.is_empty() {
                        return Err(ConfigError::InvalidHosts);
                    }
                    if !result.contains(&host) {
                        result.push(host);
                    }
                }
            }
            Some(Hosts::Text(text)) => {
                for host in text.split(|c: char| c == ',' || c.is_whitespace()) {
                    if !host.is_empty() && !result.contains(&host) {
                        result.push(host);
                    }
                }
            }
            None => {}
        }
        if result.is_empty() {
            result.push("0.0.0.0");
        }
        Ok(result)
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Sentences {
    pub(crate) local_dir: PathBuf,
    pub(crate) integrity: IntegrityMode,
    reload_jitter_ms: Option<u64>,
}

const SETTINGS: &[&str] = &[
    "api_name",
    "workers",
    "server.port",
    "server.hosts",
    "server.accept",
    "server.compress_body",
    "sentences.local_dir",
    "sentences.integrity",
    "sentences.reload_jitter_ms",
];

pub(crate) fn load() -> Result<Config, ConfigError> {
    let args = Args::parse();
    let path = if let Some(file) = args.file {
        Some(file)
    } else {
        let dir = match env::var_os("HITOKOTO_DATA_DIR") {
            Some(dir) => PathBuf::from(dir),
            None => env::current_exe()?.with_file_name("data"),
        };
        let file = dir.join("config.yml");
        file.try_exists()?.then_some(file)
    };
    let mut yaml = match path {
        Some(path) => serde_yaml_ng::from_slice::<Value>(&fs::read(path)?)
            .map_err(|_| ConfigError::Invalid)?,
        None => Value::Object(Default::default()),
    };
    for (name, raw) in env::vars_os() {
        let Some(name) = name.to_str().map(str::to_ascii_lowercase) else {
            continue;
        };
        if !SETTINGS.contains(&name.as_str()) {
            continue;
        }
        let raw = raw.into_string().map_err(|_| ConfigError::Invalid)?;
        let value = serde_json::from_str(&raw).unwrap_or(Value::String(raw));
        let mut target = &mut yaml;
        for field in name.split('.') {
            if target.is_null() {
                *target = Value::Object(Default::default());
            }
            target = target
                .as_object_mut()
                .ok_or(ConfigError::Invalid)?
                .entry(field)
                .or_insert(Value::Null);
        }
        *target = value;
    }
    let config: Config = serde_json::from_value(yaml).map_err(|_| ConfigError::Invalid)?;
    if !matches!(config.server.accept.as_str(), "" | "primary" | "shared") {
        return Err(ConfigError::InvalidMode);
    }
    if config.sentences.local_dir.as_os_str().is_empty() {
        return Err(ConfigError::MissingDirectory);
    }
    if config.sentences.reload_jitter_ms.is_some_and(|ms| ms > 0) {
        eprintln!("sentences.reload_jitter_ms has no effect in a single process");
    }
    Ok(config)
}
