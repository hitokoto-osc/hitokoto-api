//! Development-only diagnostics. Reflect a fixed list of harmless headers.
use std::collections::BTreeMap;

use axum::extract::{Request, State};
use axum::http::uri::Authority;
use axum::{Router, routing};
use chrono::Utc;
use serde::Serialize;

use super::error::HttpError;
use super::paths;
use super::response::JsonResponse;
use super::routes::AppState;
use super::status::{Cpu, StatusState, SystemStatus};

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(paths::TEST, routing::get(test))
        .route(paths::CRASH, routing::get(|| async { HttpError::Crash }))
}

#[derive(Serialize)]
#[serde(untagged)]
enum Parameter {
    Single(String),
    Repeated(Vec<String>),
}

#[derive(Serialize)]
#[serde(untagged)]
enum QueryLength {
    Count(usize),
    Empty(&'static str),
}

#[derive(Serialize)]
struct DebugStatus {
    #[serde(flatten)]
    system: SystemStatus,
    cpu: Option<Vec<Cpu>>,
}

#[derive(Serialize)]
struct Diagnostics {
    header: BTreeMap<&'static str, String>,
    host: String,
    server_id: String,
    server_status: DebugStatus,
    hostname: String,
    #[serde(rename = "URL")]
    absolute_url: String,
    url: String,
    origin: String,
    #[serde(rename = "originalUrl")]
    original_url: String,
    #[serde(rename = "queryParams")]
    query_params: BTreeMap<String, Parameter>,
    #[serde(rename = "queryLength")]
    query_length: QueryLength,
    now: String,
}

async fn test(State(state): State<StatusState>, req: Request) -> JsonResponse<Diagnostics> {
    #[cfg(feature = "sentry")]
    let _scope = crate::reporting::enter(crate::reporting::Site::Debug);
    let headers: BTreeMap<_, _> = [
        "host",
        "accept",
        "accept-encoding",
        "user-agent",
        "content-type",
        "x-request-id",
    ]
    .into_iter()
    .filter_map(|key| Some((key, req.headers().get(key)?.to_str().ok()?.to_owned())))
    .collect();
    let host = headers.get("host").cloned().unwrap_or_default();
    let authority = host.parse::<Authority>().ok();
    let hostname = authority.as_ref().map_or("", Authority::host);
    let origin = format!("http://{host}");
    let uri = req.uri();
    let url = uri
        .path_and_query()
        .map_or(paths::SENTENCE, |pq| pq.as_str());
    let mut params: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (k, v) in form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()) {
        params
            .entry(k.into_owned())
            .or_default()
            .push(v.into_owned());
    }
    let query_length = match params.get("c").map(Vec::as_slice) {
        Some([s]) if !s.is_empty() => QueryLength::Count(s.encode_utf16().count()),
        Some(values) if values.len() > 1 => QueryLength::Count(values.len()),
        _ => QueryLength::Empty(""),
    };
    let query_params = params
        .into_iter()
        .map(|(k, mut values)| {
            let param = if values.len() == 1 {
                Parameter::Single(values.remove(0))
            } else {
                Parameter::Repeated(values)
            };
            (k, param)
        })
        .collect();
    let sample = state.sampler.borrow().clone();
    JsonResponse::new(Diagnostics {
        header: headers,
        host,
        server_id: state.server_id().to_owned(),
        server_status: DebugStatus {
            system: sample.status,
            cpu: sample.cpu.clone(),
        },
        hostname: hostname.to_owned(),
        absolute_url: format!("{origin}{url}"),
        url: url.to_owned(),
        origin,
        original_url: url.to_owned(),
        query_params,
        query_length,
        now: Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
    })
}
