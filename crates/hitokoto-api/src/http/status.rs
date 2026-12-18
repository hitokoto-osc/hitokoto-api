use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::{Router, routing};
use chrono::{Datelike, Local};
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::Mutex;
use tokio::task::{self, JoinError};

use super::error::HttpError;
use super::query::Query;
use super::response;
use super::routes::AppState;

use crate::snapshot::Reader;

#[derive(Clone)]
pub(super) struct StatusState {
    pub(super) reader: Reader,
    sampler: Arc<Sampler>,
    total: Arc<AtomicU64>,
    api_name: Arc<str>,
}

impl StatusState {
    pub(super) fn new(reader: Reader, api_name: String, total: Arc<AtomicU64>) -> Self {
        Self {
            reader,
            api_name: api_name.into(),
            total,
            sampler: Arc::default(),
        }
    }
}

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/status", routing::get(status))
}

#[derive(Default)]
struct Sampler {
    latest: Mutex<Option<(Instant, Value)>>,
}

impl Sampler {
    // Coalesce concurrent /status requests so they cannot flood the blocking pool.
    async fn read(&self) -> Result<Value, JoinError> {
        let mut latest = self.latest.lock().await;
        if let Some((time, sample)) = &*latest
            && time.elapsed() < Duration::from_secs(1)
        {
            return Ok(sample.clone());
        }
        let sample = task::spawn_blocking(sample_system).await?;
        *latest = Some((Instant::now(), sample.clone()));
        Ok(sample)
    }
}

fn sample_system() -> Value {
    const MIB: f64 = 1024.0 * 1024.0;
    let mut system = System::new();
    let pid = Pid::from_u32(std::process::id());
    system.refresh_memory();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        false,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let rss = system.process(pid).map_or(0, |p| p.memory());
    let load = System::load_average();
    json!({
        "memory": {
            "total": system.total_memory() as f64 / MIB,
            "free": system.free_memory() as f64 / MIB,
            "usage": rss as f64 / MIB,
        },
        "load": [load.one, load.five, load.fifteen],
    })
}

async fn status(State(state): State<StatusState>, query: Query) -> Result<Response, HttpError> {
    let mut system = state
        .sampler
        .read()
        .await
        .map_err(|source| HttpError::Sampling { source })?;
    system["hitokoto"] = state.reader.read(|bundle| {
        json!({
            "category": bundle.meta.categories,
            "total": bundle.total,
            "last_updated": bundle.meta.updated_at,
        })
    });
    let now = Local::now();
    let server_id = if state.api_name.is_empty() {
        "unallocated"
    } else {
        &state.api_name
    };
    // Only the process total is available in offline serving. No historical
    // observations or per-host data until the statistics writer is connected.
    let total = state.total.load(Ordering::Relaxed);
    let copyright = format!(
        "MoeCraft © {} All Rights Reserved. Open Source at https://github.com/hitokoto-osc/hitokoto-api .",
        now.year()
    );
    let body = json!({
        "name": "hitokoto",
        "version": env!("CARGO_PKG_VERSION"),
        "message": "Love us? donate at https://hitokoto.cn/donate",
        "website": "https://hitokoto.cn",
        "server_id": server_id,
        "server_status": system,
        "requests": {
            "all": {"total": total, "past_minute": null, "past_hour": null, "past_day": null},
            "hosts": {},
        },
        "feedback": {
            "Kuertianshi": "i@loli.online",
            "freejishu": "i@freejishu.com",
            "a632079": "a632079@qq.com",
            "ada": "adaxh@qq.com",
        },
        "copyright": copyright,
        "now": now.to_rfc2822(),
        "ts": now.timestamp_millis(),
    });
    Ok(response::object(StatusCode::OK, body, &query))
}
