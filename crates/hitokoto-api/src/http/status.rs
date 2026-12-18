use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use chrono::{Datelike, Local};
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::Mutex;
use tokio::task::{self, JoinError};

use super::query::Query;
use super::response;
use super::routes::AppState;

#[derive(Default)]
pub(super) struct Sampler {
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

pub(super) async fn status(State(state): State<AppState>, RawQuery(raw): RawQuery) -> Response {
    let Ok(mut system) = state.sampler.read().await else {
        return response::error(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({"status": 500, "message": "System sampling failed"}),
        );
    };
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
    response::object(
        StatusCode::OK,
        body,
        &Query::parse(raw.as_deref().unwrap_or_default()),
    )
}
