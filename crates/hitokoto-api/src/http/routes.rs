use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::{StatusCode, header};
use axum::middleware as axum_middleware;
use axum::response::{IntoResponse, Response};
use axum::routing;
use chrono::Utc;
use rand::RngExt;
use serde_json::json;
use tower_http::compression::{
    CompressionLayer,
    predicate::{Predicate, SizeAbove},
};

use super::query::Query;
use super::status::Sampler;
use super::{middleware, response, status};
use crate::snapshot::Reader;

#[derive(Clone)]
pub(super) struct AppState {
    pub(super) reader: Reader,
    pub(super) total: Arc<AtomicU64>,
    pub(super) sampler: Arc<Sampler>,
    pub(super) api_name: Arc<str>,
}

pub(crate) fn router(reader: Reader, api_name: String, compress: bool) -> Router {
    let total = Arc::new(AtomicU64::new(0));
    let state = AppState {
        reader,
        total: Arc::clone(&total),
        sampler: Arc::default(),
        api_name: api_name.into(),
    };
    let app = Router::new()
        .route("/", routing::any(sentence))
        .route("/ping", routing::get(ping))
        .route("/status", routing::get(status::status))
        .method_not_allowed_fallback(method_not_allowed)
        .fallback(not_found)
        .with_state(state);
    let app = if compress {
        app.layer(
            CompressionLayer::new().compress_when(SizeAbove::new(2048).and(middleware::text_only)),
        )
    } else {
        app
    };
    app.layer(axum_middleware::from_fn_with_state(
        total,
        middleware::headers,
    ))
}

fn fail(message: &str, query: &Query) -> Response {
    response::object(
        StatusCode::BAD_REQUEST,
        json!({
            "status": 400,
            "message": message,
            "data": [],
            "ts": Utc::now().timestamp_millis(),
        }),
        query,
    )
}

async fn sentence(State(state): State<AppState>, RawQuery(raw): RawQuery) -> Response {
    let query = Query::parse(raw.as_deref().unwrap_or_default());
    if query.lengths.max < query.lengths.min {
        return fail("`max_length` 不能小于 `min_length`！", &query);
    }
    state.reader.read(|bundle| {
        let mut rng = rand::rng();
        match bundle.pick(query.lengths, &query.keys, |n| rng.random_range(0..n)) {
            Some(row) => response::sentence(row, &query),
            None => fail("很抱歉，没有分类有句子符合长度区间。", &query),
        }
    })
}

async fn ping(RawQuery(raw): RawQuery) -> Response {
    let query = Query::parse(raw.as_deref().unwrap_or_default());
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

async fn method_not_allowed() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [(header::ALLOW, "HEAD, GET")],
        "Method Not Allowed",
    )
        .into_response()
}

async fn not_found() -> Response {
    response::error(
        StatusCode::NOT_FOUND,
        json!({"name": "NotFoundError", "message": "Not Found", "status": 404}),
    )
}
