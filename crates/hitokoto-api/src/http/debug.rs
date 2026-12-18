//! Development-only diagnostics. Reflect a fixed list of harmless headers.
use std::collections::BTreeMap;

use axum::extract::{Request, State};
use axum::http::uri::Authority;
use axum::response::IntoResponse;
use axum::{Router, routing};
use chrono::Utc;
use serde_json::json;

use super::error::HttpError;
use super::routes::AppState;
use super::status::StatusState;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/test", routing::get(test))
        .route("/crash", routing::get(|| async { HttpError::Crash }))
}

async fn test(State(state): State<StatusState>, req: Request) -> impl IntoResponse {
    let headers: BTreeMap<_, _> = [
        "host",
        "accept",
        "accept-encoding",
        "user-agent",
        "content-type",
        "x-request-id",
    ]
    .into_iter()
    .filter_map(|key| Some((key, req.headers().get(key)?.to_str().ok()?)))
    .collect();
    let host = headers.get("host").copied().unwrap_or_default();
    let authority = host.parse::<Authority>().ok();
    let hostname = authority.as_ref().map_or("", Authority::host);
    let origin = format!("http://{host}");
    let uri = req.uri();
    let url = uri.path_and_query().map_or("/", |pq| pq.as_str());
    let mut params: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (k, v) in form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes()) {
        params
            .entry(k.into_owned())
            .or_default()
            .push(v.into_owned());
    }
    let length = match params.get("c").map(Vec::as_slice) {
        Some([s]) if !s.is_empty() => json!(s.encode_utf16().count()),
        Some(values) if values.len() > 1 => json!(values.len()),
        _ => json!(""),
    };
    let query: BTreeMap<_, _> = params
        .into_iter()
        .map(|(k, v)| {
            let value = if let [s] = v.as_slice() {
                json!(s)
            } else {
                json!(v)
            };
            (k, value)
        })
        .collect();
    let sample = state.sampler.borrow();
    let mut system = sample.status.clone();
    system["cpu"] = sample.cpu.clone();
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "application/json; charset=utf-8",
        )],
        json!({
            "header":headers, "host":host,"server_id":state.api_name.as_ref(),
            "server_status":system,"hostname":hostname,"URL":format!("{origin}{url}"),
            "url":url,"origin":origin,"originalUrl":url,"queryParams":query,"queryLength":length,
            "now":Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
        })
        .to_string(),
    )
}
