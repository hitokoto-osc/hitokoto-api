use axum::http::StatusCode;
use axum::response::Response;
use axum::{Router, routing};
use chrono::Utc;
use serde_json::json;

use super::query::Query;
use super::response;
use super::routes::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/ping", routing::get(ping))
}

async fn ping(query: Query) -> Response {
    response::object(
        StatusCode::OK,
        json!({
            "status": 200,
            "message": "ok",
            "data": {},
            "ts": Utc::now().timestamp_millis(),
        }),
        &query,
    )
}
