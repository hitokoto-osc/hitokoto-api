//! Map application failures to the v2 wire format at a single boundary.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde_json::json;
use snafu::Snafu;

use super::query::Query;
use super::response;

pub(super) const MAX_BODY: usize = 10 * 1024 * 1024;

#[derive(Debug, Snafu)]
pub(super) enum HttpError {
    #[snafu(display("invalid length range"))]
    Range { query: Box<Query> },
    #[snafu(display("no matching sentence"))]
    NoMatch { query: Box<Query> },
    #[snafu(display("invalid charset"))]
    Charset,
    #[snafu(display("invalid JSON body"))]
    Syntax { body: String, message: String },
    #[snafu(display("payload too large"))]
    PayloadTooLarge,
    #[snafu(display("system sampling failed"))]
    Sampling { source: tokio::task::JoinError },
    #[snafu(display("not found"))]
    NotFound,
    #[snafu(display("method not allowed"))]
    Method,
}

fn bad_query(query: &Query, message: &str) -> Response {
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

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        let (status, body) = match self {
            Self::Range { query } => {
                return bad_query(&query, "`max_length` 不能小于 `min_length`！");
            }
            Self::NoMatch { query } => {
                return bad_query(&query, "很抱歉，没有分类有句子符合长度区间。");
            }
            Self::Method => {
                return (
                    StatusCode::METHOD_NOT_ALLOWED,
                    [(header::ALLOW, "HEAD, GET")],
                    "Method Not Allowed",
                )
                    .into_response();
            }
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                json!({"name": "NotFoundError", "message": "Not Found", "status": 404}),
            ),
            Self::Charset => (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({
                    "name": "TypeError",
                    "message": "ctx.query.charset.toLocaleLowerCase is not a function",
                    "status": 500,
                }),
            ),
            Self::Sampling { .. } => (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"status": 500, "message": "System sampling failed"}),
            ),
            Self::Syntax { body, message } => (
                StatusCode::BAD_REQUEST,
                json!({"status": 400, "body": body, "name": "SyntaxError", "message": message}),
            ),
            Self::PayloadTooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                json!({
                    "status": 413,
                    "name": "PayloadTooLargeError",
                    "type": "entity.too.large",
                    "message": "request entity too large",
                    "limit": MAX_BODY,
                }),
            ),
        };
        (
            status,
            [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
            body.to_string(),
        )
            .into_response()
    }
}
