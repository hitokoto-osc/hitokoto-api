use std::path::PathBuf;

use serde::Deserialize;

use super::source::ConfigError;
use crate::sentence_bundle::IntegrityMode;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Config {
    pub(crate) api_name: String,
    pub(crate) log_path: Option<PathBuf>,
    pub(crate) json_logging: bool,
    pub(crate) dev: bool,
    pub(crate) workers: u16,
    pub(crate) server: Server,
    pub(crate) sentences: Sentences,
}

#[derive(Deserialize)]
#[serde(default)]
pub(crate) struct Server {
    pub(crate) port: u16,
    pub(crate) compress_body: bool,
    pub(super) accept: String,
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
    pub(crate) reload_jitter_ms: Option<u64>,
}
