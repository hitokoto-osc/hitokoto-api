//! Map application failures to the v2 wire format at a single boundary.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use serde::Serialize;
use snafu::Snafu;

use super::query::Query;
use super::response::JsonResponse;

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
    #[snafu(display("development crash test"))]
    Crash,
    #[snafu(display("not found"))]
    NotFound,
    #[snafu(display("method not allowed"))]
    Method,
}

#[derive(Serialize)]
struct BadQuery {
    status: u16,
    message: &'static str,
    data: [(); 0],
    ts: i64,
}

fn bad_query(query: Query, message: &'static str) -> Response {
    JsonResponse::new(BadQuery {
        status: 400,
        message,
        data: [],
        ts: Utc::now().timestamp_millis(),
    })
    .with_query(query)
    .with_status(StatusCode::BAD_REQUEST)
    .into_response()
}

#[derive(Serialize)]
#[serde(untagged)]
enum ErrorBody {
    Named {
        name: &'static str,
        message: &'static str,
        status: u16,
    },
    Syntax {
        status: u16,
        body: String,
        name: &'static str,
        message: String,
    },
    TooLarge {
        status: u16,
        name: &'static str,
        #[serde(rename = "type")]
        kind: &'static str,
        message: &'static str,
        limit: usize,
    },
}

impl IntoResponse for HttpError {
    fn into_response(self) -> Response {
        #[cfg(feature = "sentry")]
        let expected = matches!(self, Self::Charset | Self::Crash);
        let (status, body) = match self {
            Self::Range { query } => {
                return bad_query(*query, "`max_length` 不能小于 `min_length`！");
            }
            Self::NoMatch { query } => {
                return bad_query(*query, "很抱歉，没有分类有句子符合长度区间。");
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
                ErrorBody::Named {
                    name: "NotFoundError",
                    message: "Not Found",
                    status: 404,
                },
            ),
            Self::Charset => (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorBody::Named {
                    name: "TypeError",
                    message: "ctx.query.charset.toLocaleLowerCase is not a function",
                    status: 500,
                },
            ),
            Self::Crash => (
                StatusCode::INTERNAL_SERVER_ERROR,
                ErrorBody::Named {
                    name: "Error",
                    message: "崩溃测试",
                    status: 500,
                },
            ),
            Self::Syntax { body, message } => (
                StatusCode::BAD_REQUEST,
                ErrorBody::Syntax {
                    status: 400,
                    body,
                    name: "SyntaxError",
                    message,
                },
            ),
            Self::PayloadTooLarge => (
                StatusCode::PAYLOAD_TOO_LARGE,
                ErrorBody::TooLarge {
                    status: 413,
                    name: "PayloadTooLargeError",
                    kind: "entity.too.large",
                    message: "request entity too large",
                    limit: MAX_BODY,
                },
            ),
        };
        let response = JsonResponse::new(body).with_status(status).into_response();
        #[cfg(feature = "sentry")]
        if expected && crate::reporting::enabled() {
            let mut response = response;
            response
                .extensions_mut()
                .insert(crate::reporting::Classification::Expected);
            return response;
        }
        response
    }
}
