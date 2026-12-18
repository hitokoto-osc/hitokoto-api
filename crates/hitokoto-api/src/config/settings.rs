use std::path::PathBuf;

use serde::Deserialize;

use super::source::ConfigError;
use super::values;
use crate::sentence_bundle::IntegrityMode;

/// Hitokoto API configuration for config.yml.
#[derive(Deserialize, Default)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
#[serde(default)]
pub(crate) struct Config {
    /// Instance identifier. Quote numeric names to preserve leading zeros.
    pub(crate) api_name: String,
    /// Error log path. Defaults to logs/hitokoto_error.log in the data directory.
    pub(crate) log_path: Option<PathBuf>,
    /// Emit structured JSON logs.
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) json_logging: bool,
    /// Enable development routes and logging.
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) dev: bool,
    /// Tokio worker threads. Zero selects the runtime default.
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) workers: u16,
    pub(crate) server: Server,
    pub(crate) sentences: Sentences,
    pub(crate) requests: Requests,
    pub(crate) redis: Redis,
    /// Compatibility settings. The Rust service currently keeps telemetry disabled.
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
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
#[serde(default)]
pub(crate) struct Requests {
    /// Milliseconds between request counter checkpoints.
    #[cfg_attr(test, schemars(range(min = 1, max = i32::MAX)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) save_interval_ms: u64,
    /// Hostnames to count separately. An empty list keeps only global counts.
    #[cfg_attr(test, schemars(inner(regex(pattern = r"\S"))))]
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
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
#[serde(default)]
pub(crate) struct Redis {
    /// Redis hostname. Leave empty to disable Redis.
    pub(crate) host: String,
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) port: u16,
    /// Redis database index.
    #[cfg_attr(test, schemars(range(min = 0, max = i64::MAX)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) database: i64,
    /// Prefer the HITOKOTO_REDIS__PASSWORD environment variable.
    pub(crate) password: Option<String>,
    /// Redis username. Quote numeric values.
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
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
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
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
#[serde(default)]
pub(crate) struct Server {
    /// HTTP port. Zero lets the operating system assign a port.
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) port: u16,
    /// Allow HTTP response compression.
    #[serde(deserialize_with = "values::boolean")]
    pub(crate) compress_body: bool,
    /// Worker scheduling mode accepted for v2 compatibility.
    #[cfg_attr(test, schemars(extend("enum" = ["primary", "shared", ""])))]
    pub(super) accept: String,
    /// Listen on these addresses. An empty list binds to all IPv4 interfaces.
    #[cfg_attr(test, schemars(inner(regex(pattern = r"[^0-9\s]"))))]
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
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(deny_unknown_fields))]
#[serde(default)]
pub(crate) struct Sentences {
    #[serde(skip)]
    pub(crate) root: PathBuf,
    /// URL of the remote bundle manifest.
    pub(crate) index_url: String,
    /// Bundle URL template with {bundle_version}. Leave empty to use the manifest directory.
    pub(crate) files_url: String,
    /// Six-field synchronization schedule, starting with seconds.
    #[cfg_attr(test, schemars(regex(pattern = r"^\s*\S+(\s+\S+){5}\s*$")))]
    pub(crate) sync_cron: String,
    /// Per-request timeout in milliseconds.
    #[cfg_attr(test, schemars(range(min = 1, max = i32::MAX)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) timeout_ms: u32,
    /// Maximum bytes per mirrored file.
    #[cfg_attr(test, schemars(range(min = 1, max = u64::MAX)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) max_file_bytes: u64,
    /// Number of snapshots to keep.
    #[cfg_attr(test, schemars(range(min = 1)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) retain: usize,
    /// Startup sync attempts when no usable snapshot exists.
    #[cfg_attr(test, schemars(range(min = 1, max = u32::MAX)))]
    #[serde(deserialize_with = "values::Number::deserialize")]
    pub(crate) startup_retries: u32,
    /// Read a local bundle instead of contacting the mirror when set.
    pub(crate) local_dir: PathBuf,
    /// Require checksums and sizes, or verify them when present in auto mode.
    pub(crate) integrity: IntegrityMode,
    /// Accepted for v2 compatibility. The single-process server ignores this delay.
    #[cfg_attr(test, schemars(range(max = u64::MAX)))]
    #[serde(deserialize_with = "values::OptionalNumber::deserialize")]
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
