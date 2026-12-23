use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use axum::{Router, routing};
use chrono::{Datelike, Local};
use serde_json::{Value, json};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::watch;
use tokio::task::{self, JoinError};
use tokio_util::sync::CancellationToken;

use super::debug;
use super::query::Query;
use super::response;
use super::routes::AppState;
use crate::requests::Summary;
use crate::snapshot::Reader;

const UNALLOCATED: &str = "unallocated";

// Build once for both routers. Reject opaque bytes and surrounding OWS so
// the wire value and the JSON identifier agree after HTTP parsing.
fn server_header(name: &str) -> HeaderValue {
    if !name.is_empty() {
        if name.trim() == name
            && let Ok(value) = HeaderValue::from_str(name)
            && value.to_str().is_ok()
        {
            return value;
        }
        tracing::warn!("invalid api_name for X-Server-Id; using unallocated");
    }
    HeaderValue::from_static(UNALLOCATED)
}

#[derive(Clone)]
pub(crate) struct StatusState {
    pub(super) reader: Reader,
    pub(super) sampler: watch::Receiver<Arc<SystemSample>>,
    pub(super) summary: watch::Receiver<Arc<Summary>>,
    pub(super) server_header: HeaderValue,
}

impl StatusState {
    pub(super) fn server_id(&self) -> &str {
        self.server_header.to_str().unwrap_or(UNALLOCATED)
    }

    pub(crate) fn new(
        reader: Reader,
        api_name: &str,
        summary: watch::Receiver<Arc<Summary>>,
        sampler: watch::Receiver<Arc<SystemSample>>,
    ) -> Self {
        Self {
            reader,
            server_header: server_header(api_name),
            summary,
            sampler,
        }
    }
}

pub(super) fn router(dev: bool) -> Router<AppState> {
    let routes = Router::new().route("/status", routing::get(status));
    if dev {
        routes.merge(debug::router())
    } else {
        routes
    }
}

pub(crate) struct SystemSample {
    pub(super) sampled_at_s: i64,
    pub(super) rss: u64,
    pub(super) status: Value,
    pub(super) cpu: Value,
}

pub(crate) struct Sampler {
    tx: watch::Sender<Arc<SystemSample>>,
    dev: bool,
}

impl Sampler {
    pub(crate) async fn start(dev: bool) -> Result<Self, JoinError> {
        let initial = task::spawn_blocking(move || sample_system(dev)).await?;
        let (tx, _) = watch::channel(Arc::new(initial));
        Ok(Self { tx, dev })
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<Arc<SystemSample>> {
        self.tx.subscribe()
    }

    pub(crate) async fn run(self, stop: CancellationToken) -> Result<(), JoinError> {
        let dev = self.dev;
        loop {
            tokio::select! {
                _ = stop.cancelled() => return Ok(()),
                _ = tokio::time::sleep(Duration::from_secs(1)) => (),
            }
            let sample = task::spawn_blocking(move || sample_system(dev)).await?;
            self.tx.send_replace(Arc::new(sample));
        }
    }
}

fn sample_system(dev: bool) -> SystemSample {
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
    let cpu = if dev {
        system.refresh_cpu_frequency();
        Value::Array(
            system
                .cpus()
                .iter()
                .map(|cpu| json!({"model":cpu.brand(),"speed":cpu.frequency()}))
                .collect(),
        )
    } else {
        Value::Null
    };
    let status = json!({
        "memory": {
            "total": system.total_memory() as f64 / MIB,
            "free": system.free_memory() as f64 / MIB,
            "usage": rss as f64 / MIB,
        },
        "load": [load.one, load.five, load.fifteen],
    });
    SystemSample {
        status,
        cpu,
        sampled_at_s: chrono::Utc::now().timestamp(),
        rss,
    }
}

async fn status(State(state): State<StatusState>, query: Query) -> Response {
    let mut system = state.sampler.borrow().status.clone();
    let summary = Arc::clone(&state.summary.borrow());
    system["hitokoto"] = state.reader.read(|bundle| {
        json!({
            "category": bundle.meta.categories,
            "total": bundle.total,
            "last_updated": bundle.meta.updated_at,
        })
    });
    let now = Local::now();
    let server_id = state.server_id();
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
        "requests": summary.render(query.coverage),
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
    let mut response = response::object(StatusCode::OK, body, &query);
    if summary.pending_import {
        response.headers_mut().insert(
            "x-hitokoto-history",
            axum::http::HeaderValue::from_static("pending"),
        );
    }
    response
}

#[cfg(test)]
mod tests {
    use super::server_header;

    #[test]
    fn server_id_is_safe_and_shared_by_header_clones() {
        let id = server_header("edge-001");
        assert_eq!(id, "edge-001");
        let cloned = id.clone();
        assert_eq!(id.as_bytes().as_ptr(), cloned.as_bytes().as_ptr());
        for name in [
            "",
            " ",
            " edge",
            "edge\t",
            "edge\r\nInjected: true",
            "a\0b",
            "a\x7fb",
            "\u{00e9}",
        ] {
            assert_eq!(server_header(name), "unallocated");
        }
    }
}
