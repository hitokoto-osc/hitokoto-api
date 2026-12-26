use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue};
use axum::{Router, routing};
use chrono::{Datelike, Local};
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use tokio::sync::watch;
use tokio::task::JoinError;
use tokio_util::sync::CancellationToken;

use super::debug;
use super::query::Query;
use super::response::JsonResponse;
use super::routes::AppState;
use crate::requests::{RequestSummary, Summary};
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

    pub(super) fn server_status(&self, sample: &SystemSample) -> ServerStatus {
        let hitokoto = self.reader.read(|bundle| Hitokoto {
            category: bundle.meta.categories.clone(),
            total: bundle.total,
            last_updated: bundle.meta.updated_at,
        });
        ServerStatus {
            system: sample.status,
            hitokoto,
        }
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
    let routes = Router::new().route(super::paths::STATUS, routing::get(status));
    if dev {
        routes.merge(debug::router())
    } else {
        routes
    }
}

#[derive(Clone, Copy, Serialize)]
struct Memory {
    total: f64,
    free: f64,
    usage: f64,
}

#[derive(Clone, Copy, Serialize)]
pub(super) struct SystemStatus {
    memory: Memory,
    load: [f64; 3],
}

#[derive(Serialize)]
struct Hitokoto {
    category: Vec<String>,
    total: usize,
    last_updated: i64,
}

#[derive(Serialize)]
pub(super) struct ServerStatus {
    #[serde(flatten)]
    system: SystemStatus,
    hitokoto: Hitokoto,
}

#[derive(Clone, Serialize)]
pub(super) struct Cpu {
    model: String,
    speed: u64,
}

pub(crate) struct SystemSample {
    pub(super) sampled_at_s: i64,
    pub(super) rss: u64,
    pub(super) status: SystemStatus,
    pub(super) cpu: Option<Vec<Cpu>>,
}

pub(crate) struct Sampler {
    tx: watch::Sender<Arc<SystemSample>>,
    dev: bool,
}

impl Sampler {
    pub(crate) async fn start(dev: bool) -> Result<Self, JoinError> {
        let initial = tokio::task::spawn_blocking(move || sample_system(dev)).await?;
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
            let sample = tokio::task::spawn_blocking(move || sample_system(dev)).await?;
            self.tx.send_replace(Arc::new(sample));
        }
    }
}

fn sample_system(dev: bool) -> SystemSample {
    const MIB: f64 = 1024.0 * 1024.0;
    let load = System::load_average().unwrap_or_default();
    let (total_mem, free_mem, rss, cpu) = match System::new() {
        Ok(mut system) => {
            let pid = Pid::from_u32(std::process::id());
            system.refresh_memory();
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                false,
                ProcessRefreshKind::nothing().with_memory(),
            );
            let rss = system.process(pid).map_or(0, |p| p.memory());
            let cpu = dev.then(|| {
                system.refresh_cpu_frequency();
                system
                    .cpus()
                    .iter()
                    .map(|cpu| Cpu {
                        model: cpu.brand().to_owned(),
                        speed: cpu.frequency(),
                    })
                    .collect()
            });
            (system.total_memory(), system.free_memory(), rss, cpu)
        }
        Err(_) => (0, 0, 0, dev.then(Vec::new)),
    };
    let status = SystemStatus {
        memory: Memory {
            total: total_mem as f64 / MIB,
            free: free_mem as f64 / MIB,
            usage: rss as f64 / MIB,
        },
        load: [load.one, load.five, load.fifteen],
    };
    SystemSample {
        status,
        cpu,
        sampled_at_s: chrono::Utc::now().timestamp(),
        rss,
    }
}

#[derive(Serialize)]
struct Feedback {
    #[serde(rename = "Kuertianshi")]
    kuertianshi: &'static str,
    freejishu: &'static str,
    a632079: &'static str,
    ada: &'static str,
}

#[derive(Serialize)]
struct Status {
    name: &'static str,
    version: &'static str,
    message: &'static str,
    website: &'static str,
    server_id: String,
    server_status: ServerStatus,
    requests: RequestSummary,
    feedback: Feedback,
    copyright: String,
    now: String,
    ts: i64,
}

async fn status(
    State(state): State<StatusState>,
    query: Query,
) -> (HeaderMap, JsonResponse<Status>) {
    let sample = Arc::clone(&state.sampler.borrow());
    let summary = Arc::clone(&state.summary.borrow());
    let now = Local::now();
    let body = Status {
        name: "hitokoto",
        version: env!("CARGO_PKG_VERSION"),
        message: "Love us? donate at https://hitokoto.cn/donate",
        website: "https://hitokoto.cn",
        server_id: state.server_id().to_owned(),
        server_status: state.server_status(&sample),
        requests: summary.render(query.coverage),
        feedback: Feedback {
            kuertianshi: "i@loli.online",
            freejishu: "i@freejishu.com",
            a632079: "a632079@qq.com",
            ada: "adaxh@qq.com",
        },
        copyright: format!(
            "MoeCraft © {} All Rights Reserved. Open Source at https://github.com/hitokoto-osc/hitokoto-api .",
            now.year()
        ),
        now: now.to_rfc2822(),
        ts: now.timestamp_millis(),
    };
    let mut headers = HeaderMap::new();
    if summary.pending_import {
        headers.insert("x-hitokoto-history", HeaderValue::from_static("pending"));
    }
    (headers, JsonResponse::new(body).with_query(query))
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
