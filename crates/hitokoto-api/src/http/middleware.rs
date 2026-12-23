//! Tower layers in request order, with v2 compatibility at the boundaries.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use axum::body::{self, Body};
use axum::extract::{MatchedPath, Request, State};
use axum::http::{
    Extensions, HeaderMap, HeaderName, HeaderValue, Method, StatusCode, Version, header,
};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Router, middleware};
use serde::de::IgnoredAny;
use tower::{Layer as _, ServiceBuilder, ServiceExt as _};
use tower_helmet::{HelmetLayer, header as helmet};
use tower_http::body::Limited;
use tower_http::compression::{
    CompressionLayer,
    predicate::{Predicate, SizeAbove},
};
use tower_http::cors::{AllowHeaders, Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;
use tracing::Span;

use super::error::{HttpError, MAX_BODY};
use super::metrics::{Metrics, Route};
use crate::requests::Counters;
#[derive(Clone)]
pub(crate) struct Traffic {
    pub counters: Arc<Counters>,
    pub metrics: Option<Arc<Metrics>>,
    #[cfg(feature = "otlp")]
    pub sample_rate: f64,
}

// Preserve Koa's directive order and exact includeSubDomains capitalization.
const CSP: HeaderValue = HeaderValue::from_static(concat!(
    "default-src 'self';base-uri 'self';font-src 'self' https: data:;",
    "form-action 'self';frame-ancestors 'self';img-src 'self' data:;",
    "object-src 'none';script-src 'self';script-src-attr 'none';",
    "style-src 'self' https: 'unsafe-inline';upgrade-insecure-requests"
));
const HSTS: HeaderValue = HeaderValue::from_static("max-age=31536000; includeSubDomains");

fn security() -> HelmetLayer {
    let mut layer = HelmetLayer::blank();
    layer
        .enable(helmet::CrossOriginOpenerPolicy::SameOrigin)
        .enable(helmet::CrossOriginResourcePolicy::CrossOrigin)
        .enable(helmet::OriginAgentCluster)
        .enable(helmet::ReferrerPolicy::default())
        .enable(helmet::XContentTypeOptions)
        .enable(helmet::XDnsPrefetchControl(false))
        .enable(helmet::XDownloadOptions)
        .enable(helmet::XFrameOptions::SameOrigin)
        .enable(helmet::XPermittedCrossDomainPolicies::None)
        .enable(helmet::XXSSProtection);
    layer
}

pub(super) fn apply(
    app: Router,
    traffic: Traffic,
    compress: bool,
    server_id: HeaderValue,
) -> Router {
    let app = if compress {
        app.layer(CompressionLayer::new().compress_when(SizeAbove::new(2048).and(text_only)))
    } else {
        app
    };
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::PUT,
            Method::POST,
            Method::DELETE,
            Method::PATCH,
        ])
        .allow_headers(AllowHeaders::mirror_request())
        .vary([header::ORIGIN]);
    let trace = TraceLayer::new_for_http()
        .make_span_with(request_span)
        .on_request(())
        .on_response(record_response)
        .on_failure(());
    let layers = ServiceBuilder::new()
        .layer(middleware::from_fn_with_state(traffic, count))
        .layer(SetRequestIdLayer::x_request_id(MakeRequestUuid))
        .layer(trace)
        .layer(PropagateRequestIdLayer::x_request_id())
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("x-server-id"),
            server_id,
        ))
        .layer(security())
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            CSP,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::STRICT_TRANSPORT_SECURITY,
            HSTS,
        ))
        .layer(middleware::from_fn(validate))
        .layer(middleware::from_fn_with_state(cors, cross_origin));
    app.layer(layers)
}

fn request_span(req: &Request) -> Span {
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map_or("unmatched", MatchedPath::as_str);
    let id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("non-ascii");
    tracing::info_span!("request", request_id = id, method = %req.method(), route)
}

fn record_response(res: &Response, latency: Duration, span: &Span) {
    let status = res.status().as_u16();
    let elapsed_us = latency.as_micros() as u64;
    if res.status().is_server_error() {
        tracing::error!(parent: span, status, elapsed_us, "request failed");
    } else {
        tracing::info!(parent: span, status, elapsed_us, "request completed");
    }
}

fn text_only(_: StatusCode, _: Version, headers: &HeaderMap, _: &Extensions) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/plain"))
}

async fn count(State(traffic): State<Traffic>, req: Request, next: Next) -> Response {
    #[cfg(feature = "sentry")]
    if crate::reporting::enabled() {
        let route = Route::from_request(&req);
        return app_scope!(Count, async {
            let mut response = dispatch(traffic, req, next).await;
            crate::reporting::response(route, &mut response);
            response
        })
        .await;
    }
    dispatch(traffic, req, next).await
}

async fn dispatch(traffic: Traffic, mut req: Request, next: Next) -> Response {
    let timing = traffic
        .metrics
        .as_ref()
        .map(|m| (m, Instant::now(), Route::from_request(&req)));
    #[cfg(feature = "otlp")]
    let trace = super::telemetry::sample(&req, traffic.sample_rate);
    // SetRequestIdLayer only fills absent IDs, and HEAD is never compressed.
    if req
        .headers()
        .get("x-request-id")
        .is_some_and(HeaderValue::is_empty)
    {
        req.headers_mut().remove("x-request-id");
    }
    if req.method() == Method::HEAD {
        req.headers_mut().remove(header::ACCEPT_ENCODING);
    }
    let counter = traffic.counters.counter(
        req.headers()
            .get(header::HOST)
            .and_then(|v| v.to_str().ok()),
    );
    let res = next.run(req).await;
    counter.fetch_add(1, Ordering::Relaxed);
    if let Some((metrics, start, route)) = timing {
        metrics.record(route, res.status(), start.elapsed());
    }
    #[cfg(feature = "otlp")]
    if let Some(trace) = trace {
        trace.complete(res.status());
    }
    res
}

async fn cross_origin(State(layer): State<CorsLayer>, req: Request, next: Next) -> Response {
    let options = req.method() == Method::OPTIONS;
    // CorsLayer would intercept every OPTIONS, including ordinary router.all requests.
    if options
        && req
            .headers()
            .get(header::ACCESS_CONTROL_REQUEST_METHOD)
            .is_none_or(HeaderValue::is_empty)
    {
        let mut res = next.run(req).await;
        res.headers_mut()
            .append(header::VARY, HeaderValue::from_static("Origin"));
        return res;
    }
    let Ok(mut res) = layer.layer(next).oneshot(req).await;
    if options {
        *res.status_mut() = StatusCode::NO_CONTENT;
        res.headers_mut().remove(header::CONTENT_LENGTH);
    } else {
        // ExposeHeaders accepts HeaderName, which lowercases the v2 spelling.
        res.headers_mut().insert(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            HeaderValue::from_static("X-Request-Id, X-Server-Id"),
        );
    }
    res
}

fn parsed_body(req: &Request) -> Option<bool> {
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
    match mime.as_str() {
        "application/x-www-form-urlencoded" => Some(false),
        "application/json" => Some(true),
        _ if mime.ends_with("+json") => Some(true),
        _ => None,
    }
}

async fn validate(req: Request, next: Next) -> Response {
    let Some(json) = parsed_body(&req) else {
        return next.run(req).await;
    };
    // The Tower limit rejects Content-Length up front and caps streamed data.
    // Drain only the parsed types, before CORS, even on routes ignoring the body.
    let parser = tower::service_fn(move |request: Request<Limited<Body>>| {
        let next = next.clone();
        async move {
            let (parts, body) = request.into_parts();
            let res = match body::to_bytes(Body::new(body), MAX_BODY).await {
                Err(_) => HttpError::PayloadTooLarge.into_response(),
                Ok(bytes) => match json.then(|| json_error(&bytes)).flatten() {
                    Some(error) => error.into_response(),
                    None => next.run(Request::from_parts(parts, Body::empty())).await,
                },
            };
            Ok::<_, std::convert::Infallible>(res)
        }
    });
    let Ok(res) = RequestBodyLimitLayer::new(MAX_BODY)
        .layer(parser)
        .oneshot(req)
        .await;
    if res.status() == StatusCode::PAYLOAD_TOO_LARGE {
        HttpError::PayloadTooLarge.into_response()
    } else {
        res.map(Body::new)
    }
}

fn json_error(bytes: &[u8]) -> Option<HttpError> {
    if bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(bytes);
    let message = if !text.trim_start().starts_with(['{', '[']) {
        "invalid JSON, only supports object and array".to_owned()
    } else {
        serde_json::from_str::<IgnoredAny>(&text).err()?.to_string()
    };
    Some(HttpError::Syntax {
        body: text.into_owned(),
        message,
    })
}
