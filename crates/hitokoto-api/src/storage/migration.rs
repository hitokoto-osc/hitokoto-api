use std::fs;
use std::path::Path;
use std::time::Duration;

use chrono::Utc;
use redis::IntoConnectionInfo as _;
use serde::Serialize;
use snafu::ResultExt as _;
use tempfile::NamedTempFile;

use super::error::{ExportSnafu, FileSnafu, FormatSnafu, StoreError};
use crate::config::Redis;
use crate::directory;
use crate::requests::Totals;

pub(super) const HISTORY_FILE: &str = "requests.json";
const REDIS_TOTAL_KEY: &str = "cache:requests";
const REDIS_HOSTS_KEY: &str = "cache:requests:hosts";

pub(super) fn read(dir: &Path) -> Result<Totals, StoreError> {
    let bytes = fs::read(dir.join(HISTORY_FILE)).context(FileSnafu)?;
    serde_json::from_slice(&bytes).context(FormatSnafu)
}

pub(super) fn export(dir: &Path, totals: &Totals) -> Result<(), StoreError> {
    let mut temp = NamedTempFile::new_in(dir).context(FileSnafu)?;
    #[derive(Serialize)]
    struct Export<'a> {
        #[serde(flatten)]
        totals: &'a Totals,
        saved_at: String,
    }
    let body = Export {
        totals,
        saved_at: Utc::now().to_rfc3339(),
    };
    serde_json::to_writer(&mut temp, &body).context(FormatSnafu)?;
    temp.as_file().sync_all().context(FileSnafu)?;
    temp.persist(dir.join(HISTORY_FILE)).context(ExportSnafu)?;
    directory::sync(dir).context(FileSnafu)
}

// Discard client diagnostics at this boundary. They can include credentials.
async fn fetch(config: Redis) -> redis::RedisResult<(Option<String>, Option<String>)> {
    let mut settings = redis::RedisConnectionInfo::default()
        .set_db(config.database)
        .set_skip_set_lib_name();
    if let Some(password) = config.password.filter(|s| !s.is_empty()) {
        settings = settings.set_password(password);
    }
    if let Some(username) = config.username {
        settings = settings.set_username(username);
    }
    let info = (config.host.as_str(), config.port)
        .into_connection_info()?
        .set_redis_settings(settings);
    let client = redis::Client::open(info)?;
    let mut conn = client.get_multiplexed_async_connection().await?;
    redis::cmd("MGET")
        .arg(REDIS_TOTAL_KEY)
        .arg(REDIS_HOSTS_KEY)
        .query_async(&mut conn)
        .await
}

/// Called only for a durable, outstanding import. A failed attempt leaves
/// that marker intact so the next launch can finish the migration.
pub(crate) async fn legacy(config: Redis) -> Option<Totals> {
    if config.host.is_empty() {
        return None;
    }
    let (all, hosts) = tokio::time::timeout(Duration::from_secs(2), fetch(config))
        .await
        .ok()?
        .ok()?;
    let all = match all.as_deref() {
        None if hosts.is_none() => 0,
        Some(raw) => serde_json::from_str::<u64>(raw)
            .ok()
            .or_else(|| serde_json::from_str::<String>(raw).ok()?.parse().ok())?,
        _ => return None,
    };
    let hosts = serde_json::from_str(hosts.as_deref().unwrap_or("{}")).ok()?;
    Some(Totals { all, hosts })
}
