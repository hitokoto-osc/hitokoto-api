use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, Method, StatusCode, Version, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::de::IgnoredAny;
use serde_json::json;
use uuid::Uuid;

use super::response;

const MAX_BODY: usize = 10 * 1024 * 1024;
const SECURITY: &[(&str, &str)] = &[
    (
        "content-security-policy",
        "default-src 'self';base-uri 'self';font-src 'self' https: data:;form-action 'self';frame-ancestors 'self';img-src 'self' data:;object-src 'none';script-src 'self';script-src-attr 'none';style-src 'self' https: 'unsafe-inline';upgrade-insecure-requests",
    ),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "cross-origin"),
    ("origin-agent-cluster", "?1"),
    ("referrer-policy", "no-referrer"),
    (
        "strict-transport-security",
        "max-age=31536000; includeSubDomains",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-dns-prefetch-control", "off"),
    ("x-download-options", "noopen"),
    ("x-frame-options", "SAMEORIGIN"),
    ("x-permitted-cross-domain-policies", "none"),
    ("x-xss-protection", "0"),
];

pub(super) fn text_only(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/plain"))
}

pub(super) async fn headers(
    State(total): State<Arc<AtomicU64>>,
    mut req: Request,
    next: Next,
) -> Response {
    let id = req
        .headers()
        .get("x-request-id")
        .filter(|v| !v.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            HeaderValue::from_str(&Uuid::new_v4().to_string()).expect("UUID is ASCII")
        });
    if req.method() == Method::HEAD {
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let mut res = match validate(&mut req).await {
        Some(error) => error,
        None => cors(req, next).await,
    };
    total.fetch_add(1, Ordering::Relaxed);
    let headers = res.headers_mut();
    headers.insert("x-request-id", id);
    for &(name, value) in SECURITY {
        headers.insert(name, HeaderValue::from_static(value));
    }
    res
}

async fn cors(req: Request, next: Next) -> Response {
    let options = req.method() == Method::OPTIONS;
    let preflight = options
        && req
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_METHOD)
            .is_some_and(|v| !v.is_empty());
    let mut res = if preflight {
        let mut res = StatusCode::NO_CONTENT.into_response();
        let headers = res.headers_mut();
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET,HEAD,PUT,POST,DELETE,PATCH"),
        );
        if let Some(value) = req.headers().get(header::ACCESS_CONTROL_REQUEST_HEADERS) {
            headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, value.clone());
        }
        res
    } else {
        next.run(req).await
    };
    let headers = res.headers_mut();
    headers.append(header::VARY, HeaderValue::from_static("Origin"));
    if !options || preflight {
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
    }
    if !options {
        headers.insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("X-Request-Id"),
        );
    }
    res
}

// Koa's body parser runs before CORS and only parses JSON and form submissions.
// The handlers do not consume any fields, so validate without retaining a DOM.
async fn validate(req: &mut Request) -> Option<Response> {
    if !matches!(*req.method(), Method::POST | Method::PUT | Method::PATCH) {
        return None;
    }
    let mime = req
        .headers()
        .get(header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    let json = mime == "application/json" || mime.ends_with("+json");
    if !json && mime != "application/x-www-form-urlencoded" {
        return None;
    }
    let body = std::mem::replace(req.body_mut(), Body::empty());
    let Ok(bytes) = axum::body::to_bytes(body, MAX_BODY).await else {
        return Some(response::error(
            StatusCode::PAYLOAD_TOO_LARGE,
            json!({
                "status": 413,
                "name": "PayloadTooLargeError",
                "type": "entity.too.large",
                "message": "request entity too large",
                "limit": MAX_BODY,
            }),
        ));
    };
    if !json || bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    let message = if !text.trim_start().starts_with(['{', '[']) {
        "invalid JSON, only supports object and array".to_owned()
    } else if let Err(error) = serde_json::from_str::<IgnoredAny>(&text) {
        error.to_string()
    } else {
        return None;
    };
    Some(response::error(
        StatusCode::BAD_REQUEST,
        json!({"status": 400, "body": text, "name": "SyntaxError", "message": message}),
    ))
}
