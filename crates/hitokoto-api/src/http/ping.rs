use axum::{Router, routing};
use chrono::Utc;
use serde::Serialize;

use super::query::Query;
use super::response::JsonResponse;
use super::routes::AppState;

pub(super) fn router() -> Router<AppState> {
    Router::new().route(super::paths::PING, routing::get(ping))
}

#[derive(Serialize)]
struct Empty {}

#[derive(Serialize)]
struct Ping {
    status: u16,
    message: &'static str,
    data: Empty,
    ts: i64,
}

async fn ping(query: Query) -> JsonResponse<Ping> {
    #[cfg(feature = "sentry")]
    let _scope = crate::reporting::enter(crate::reporting::Site::Ping);
    JsonResponse::new(Ping {
        status: 200,
        message: "ok",
        data: Empty {},
        ts: Utc::now().timestamp_millis(),
    })
    .with_query(query)
}
