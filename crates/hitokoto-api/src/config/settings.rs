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
    pub(crate) requests: Requests,
    pub(crate) redis: Redis,
    pub(crate) telemetry: Telemetry,
    #[serde(skip)]
    pub(crate) stats_command: Option<StatsCommand>,
    #[serde(skip)]
    pub(crate) data_dir: PathBuf,
}

#[derive(Clone, Copy)]
pub(crate) enum StatsCommand {
    Export,
    Import,
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub(crate) struct Requests {
    pub(crate) save_interval_ms: u64,
    pub(crate) hosts: Vec<String>,
}

impl Default for Requests {
    fn default() -> Self {
        Self {
            save_interval_ms: 10_000,
            hosts: [
                "v1.hitokoto.cn",
                "international.v1.hitokoto.cn",
                "api.a632079.me",
                "api.hitokoto.cn",
                "sslapi.hitokoto.cn",
            ]
            .map(String::from)
            .into(),
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(default)]
pub(crate) struct Redis {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) database: i64,
    pub(crate) password: Option<String>,
    pub(crate) username: Option<String>,
}

impl Default for Redis {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 6379,
            database: 0,
            username: None,
            password: None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(crate) struct Telemetry {
    pub(crate) error: bool,
    pub(crate) performance: bool,
    pub(crate) debug: bool,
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

#[derive(Clone, Deserialize)]
#[serde(default)]
pub(crate) struct Sentences {
    #[serde(skip)]
    pub(crate) root: PathBuf,
    pub(crate) index_url: String,
    pub(crate) files_url: String,
    pub(crate) sync_cron: String,
    pub(crate) timeout_ms: u32,
    pub(crate) max_file_bytes: u64,
    pub(crate) retain: usize,
    pub(crate) startup_retries: u32,
    pub(crate) local_dir: PathBuf,
    pub(crate) integrity: IntegrityMode,
    pub(crate) reload_jitter_ms: Option<u64>,
}

impl Default for Sentences {
    fn default() -> Self {
        Self {
            root: PathBuf::new(),
            index_url: "https://sentences-bundle.hitokoto.cn/version.json".into(),
            files_url:
                "https://cdn.jsdelivr.net/gh/hitokoto-osc/sentences-bundle@v{bundle_version}/"
                    .into(),
            sync_cron: "1 */30 * * * *".into(),
            timeout_ms: 30_000,
            max_file_bytes: 64 * 1024 * 1024,
            retain: 2,
            startup_retries: 3,
            local_dir: PathBuf::new(),
            integrity: IntegrityMode::Required,
            reload_jitter_ms: None,
        }
    }
}
