use std::path::PathBuf;

use serde::Deserialize;

use super::source::ConfigError;
use super::values;
use crate::sentence_bundle::IntegrityMode;

#[derive(Deserialize, Default)]
#[serde(default)]
pub(crate) struct Config {
    pub(crate) api_name: String,
    pub(crate) log_path: Option<PathBuf>,
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) json_logging: bool,
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) dev: bool,
    #[serde(deserialize_with = "values::number")]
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
    #[serde(deserialize_with = "values::number")]
    pub(crate) save_interval_ms: u64,
    #[serde(deserialize_with = "values::hosts")]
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
    #[serde(deserialize_with = "values::number")]
    pub(crate) port: u16,
    #[serde(deserialize_with = "values::number")]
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
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) error: bool,
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) performance: bool,
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) debug: bool,
}

#[derive(Deserialize)]
#[serde(default)]
pub(crate) struct Server {
    #[serde(deserialize_with = "values::number")]
    pub(crate) port: u16,
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) compress_body: bool,
    pub(super) accept: String,
    #[serde(deserialize_with = "values::hosts")]
    hosts: Vec<String>,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            port: 8000,
            compress_body: true,
            accept: "primary".into(),
            hosts: Vec::new(),
        }
    }
}

impl Server {
    pub(crate) fn addresses(&self) -> Result<Vec<&str>, ConfigError> {
        let mut result = Vec::new();
        for host in &self.hosts {
            let host = host.trim();
            if host.is_empty() || host.bytes().all(|c| c.is_ascii_digit()) {
                return Err(ConfigError::InvalidHosts);
            }
            if !result.contains(&host) {
                result.push(host);
            }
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
    #[serde(deserialize_with = "values::number")]
    pub(crate) timeout_ms: u32,
    #[serde(deserialize_with = "values::number")]
    pub(crate) max_file_bytes: u64,
    #[serde(deserialize_with = "values::number")]
    pub(crate) retain: usize,
    #[serde(deserialize_with = "values::number")]
    pub(crate) startup_retries: u32,
    pub(crate) local_dir: PathBuf,
    pub(crate) integrity: IntegrityMode,
    #[serde(deserialize_with = "values::optional_number")]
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
