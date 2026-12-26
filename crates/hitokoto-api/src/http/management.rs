//! Private observations. Never layer business counting, CORS or debug routes here.
pub(crate) mod push;

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use chrono::Utc;
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use serde::Serialize;
use snafu::Snafu;
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use super::metrics::{Gauges, Metrics};
use super::response::NoStoreJson;
use super::status::{ServerStatus, StatusState};
use crate::config::ConfigError;
use crate::requests::{Observation, RequestSummary, Summary};

pub(crate) fn port(enabled: Option<&str>, port: Option<&str>) -> Result<Option<u16>, ConfigError> {
    match enabled.unwrap_or("false") {
        "false" | "0" => Ok(None),
        "true" | "1" => port
            .unwrap_or("9108")
            .parse()
            .ok()
            .filter(|n| *n != 0)
            .map(Some)
            .ok_or(ConfigError::Management),
        _ => Err(ConfigError::Management),
    }
}

#[derive(Clone)]
pub(crate) struct Management {
    source: StatusState,
    pub(crate) metrics: Arc<Metrics>,
    start: i64,
}

impl Management {
    pub(crate) fn new(source: StatusState, start: i64) -> Self {
        Self {
            source,
            metrics: Arc::new(Metrics::default()),
            start,
        }
    }
    pub(crate) async fn bind(port: u16) -> std::io::Result<TcpListener> {
        TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await
    }

    pub(crate) async fn serve(
        self,
        listener: TcpListener,
        stop: CancellationToken,
    ) -> std::io::Result<()> {
        let router = Router::new()
            .route("/metrics", get(metrics).head(disallow))
            .route("/snapshot", get(snapshot).head(disallow))
            .method_not_allowed_fallback(disallow)
            .with_state(self);
        let mut tasks = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                Some(_) = tasks.join_next() => {},
                accepted = listener.accept() => {
                    let Ok((socket, _)) = accepted else {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    };
                    if tasks.len() >= 16 {
                        // Reject without spawning more work or waiting on slow readers.
                        let _ = socket.try_write(b"HTTP/1.1 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                        continue;
                    }
                    let service = TowerToHyperService::new(router.clone());
                    tasks.spawn(async move {
                        let conn = hyper::server::conn::http1::Builder::new().keep_alive(false)
                            .serve_connection(TokioIo::new(socket), service);
                        let _ = tokio::time::timeout(Duration::from_secs(3), conn).await;
                    });
                }
            }
        }
        while tasks.join_next().await.is_some() {}
        Ok(())
    }
}

#[derive(Debug, Snafu)]
enum ManagementError {
    #[snafu(display("observation unavailable"))]
    Unavailable,
    #[snafu(display("unsupported metrics format"))]
    NotAcceptable,
    #[snafu(display("method not allowed"))]
    Method,
}

impl IntoResponse for ManagementError {
    fn into_response(self) -> Response {
        match self {
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE.into_response(),
            Self::NotAcceptable => StatusCode::NOT_ACCEPTABLE.into_response(),
            Self::Method => {
                (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "GET")]).into_response()
            }
        }
    }
}

async fn disallow() -> ManagementError {
    ManagementError::Method
}

#[derive(Serialize)]
struct Snapshot {
    #[serde(flatten)]
    observation: Arc<Observation>,
    schema_version: u8,
    server_id: String,
    version: &'static str,
    system_sampled_at_s: i64,
    server_status: ServerStatus,
    requests: RequestSummary,
    pending_import: bool,
}

async fn snapshot(
    State(state): State<Management>,
) -> Result<NoStoreJson<Snapshot>, ManagementError> {
    let source = &state.source;
    let summary = Arc::clone(&source.summary.borrow());
    Snapshot::capture(source, &summary).map(NoStoreJson)
}

impl Snapshot {
    fn capture(source: &StatusState, summary: &Summary) -> Result<Self, ManagementError> {
        let observation = summary
            .observation
            .clone()
            .ok_or(ManagementError::Unavailable)?;
        let sample = Arc::clone(&source.sampler.borrow());
        Ok(Self {
            observation,
            schema_version: 1,
            server_id: source.server_id().to_owned(),
            version: env!("CARGO_PKG_VERSION"),
            system_sampled_at_s: sample.sampled_at_s,
            server_status: source.server_status(&sample),
            requests: summary.render(true),
            pending_import: summary.pending_import,
        })
    }
}

struct MetricsResponse {
    content: &'static str,
    body: String,
}

impl IntoResponse for MetricsResponse {
    fn into_response(self) -> Response {
        (
            [
                (header::CONTENT_TYPE, self.content),
                (header::VARY, "Accept"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            self.body,
        )
            .into_response()
    }
}

async fn metrics(
    State(state): State<Management>,
    headers: HeaderMap,
) -> Result<MetricsResponse, ManagementError> {
    let om = negotiate(&headers).ok_or(ManagementError::NotAcceptable)?;
    let source = state.source;
    let summary = Arc::clone(&source.summary.borrow());
    let view = summary
        .observation
        .as_deref()
        .ok_or(ManagementError::Unavailable)?;
    let rss = source.sampler.borrow().rss;
    let (updated_ms, sentences) = source.reader.read(|b| (b.meta.updated_at, b.total as u64));
    let content = if om {
        "application/openmetrics-text; version=1.0.0; charset=utf-8"
    } else {
        "text/plain; version=0.0.4; charset=utf-8"
    };
    let body = state.metrics.render(
        om,
        view,
        Gauges {
            start: state.start,
            rss,
            updated_ms,
            sentences,
            now: Utc::now().timestamp(),
        },
    );
    Ok(MetricsResponse { content, body })
}

// Prefer an explicit media range over a wildcard, including explicit q=0.
fn negotiate(headers: &HeaderMap) -> Option<bool> {
    if !headers.contains_key(header::ACCEPT) {
        return Some(false);
    }
    let mut scores = [(0, 0u16); 2];
    for line in headers.get_all(header::ACCEPT) {
        for item in line.to_str().ok()?.split(',') {
            let lower = item.to_ascii_lowercase();
            let mut parts = lower.split(';').map(str::trim);
            let mime = parts.next()?;
            let mut q = 1000;
            let mut version = None;
            for part in parts {
                if let Some((name, value)) = part.split_once('=') {
                    let value = value.trim().trim_matches('"');
                    match name.trim() {
                        "version" => version = Some(value),
                        "q" => {
                            q = (value
                                .parse::<f64>()
                                .ok()
                                .filter(|v| (0.0..=1.0).contains(v))
                                .unwrap_or(0.)
                                * 1000.)
                                .round() as u16
                        }
                        _ => {}
                    }
                }
            }
            for (index, (ty, wildcard, v)) in [
                ("text/plain", "text/*", "0.0.4"),
                ("application/openmetrics-text", "application/*", "1.0.0"),
            ]
            .into_iter()
            .enumerate()
            {
                if version.is_some_and(|s| s != v) {
                    continue;
                }
                let specificity = if mime == ty {
                    3
                } else if mime == wildcard {
                    2
                } else if mime == "*/*" {
                    1
                } else {
                    continue;
                };
                scores[index] = scores[index].max((specificity, q));
            }
        }
    }
    let [plain, open] = scores;
    if plain.1.max(open.1) == 0 {
        None
    } else {
        Some((open.1, open.0) > (plain.1, plain.0))
    }
}

#[cfg(test)]
mod tests {
    use super::{HeaderMap, IntoResponse, ManagementError, StatusCode, header, negotiate, port};

    #[test]
    fn errors_keep_the_management_wire_contract() {
        for (error, status) in [
            (ManagementError::NotAcceptable, StatusCode::NOT_ACCEPTABLE),
            (
                ManagementError::Unavailable,
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (ManagementError::Method, StatusCode::METHOD_NOT_ALLOWED),
        ] {
            let response = error.into_response();
            assert_eq!(response.status(), status);
            assert!(!response.headers().contains_key(header::CONTENT_TYPE));
        }
    }

    #[test]
    fn explicit_enable_only() {
        assert_eq!(port(None, Some("42")).unwrap(), None);
        assert_eq!(port(Some("true"), None).unwrap(), Some(9108));
        for bad in ["0", "65536", "", "0.0.0.0:8000"] {
            assert!(port(Some("1"), Some(bad)).is_err());
        }
    }
    #[test]
    fn versions_and_weights() {
        let mut headers = HeaderMap::new();
        assert_eq!(negotiate(&headers), Some(false));
        for (accept, result) in [
            ("*/*", Some(false)),
            (
                "text/plain;q=0.2, application/openmetrics-text;version=1.0.0",
                Some(true),
            ),
            ("application/openmetrics-text;q=0,*/*", Some(false)),
            ("text/plain;version=2", None),
            ("text/plain;q=0,application/openmetrics-text;q=0", None),
        ] {
            headers.insert(header::ACCEPT, accept.parse().unwrap());
            assert_eq!(negotiate(&headers), result);
        }
    }
}
