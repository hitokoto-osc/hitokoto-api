//! Optional, private tracing bridge. Never export general tracing events or
//! accept a parent / sampling decision from an inbound header.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use axum::extract::{MatchedPath, Request};
use axum::http::StatusCode;
use opentelemetry::{KeyValue, trace::TracerProvider as _};
use opentelemetry_otlp::{Protocol, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::{
    Resource,
    error::OTelSdkResult,
    trace::{
        BatchConfigBuilder, BatchSpanProcessor, Sampler, SdkTracerProvider, SpanData, SpanExporter,
    },
};
use tracing::{Span, Subscriber, field::Empty};
use tracing_subscriber::{Layer, filter::filter_fn, registry::LookupSpan};

use super::metrics::Route;

const TARGET: &str = "hitokoto_telemetry";
const NAME: &str = "hitokoto.http.server";
const TIMEOUT: Duration = Duration::from_secs(2);
static SAMPLED: AtomicU64 = AtomicU64::new(0);
static PROCESSED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);

#[derive(Debug)]
struct Exporter(opentelemetry_otlp::SpanExporter);

impl SpanExporter for Exporter {
    async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
        let n = batch.len() as u64;
        let result = self.0.export(batch).await;
        PROCESSED.fetch_add(n, Relaxed);
        if result.is_err() && FAILED.fetch_add(n, Relaxed) == 0 {
            eprintln!("OTLP batch export failed; spans may be lost");
        }
        result
    }
    fn set_resource(&mut self, resource: &Resource) {
        self.0.set_resource(resource)
    }
    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(timeout)
    }
}

pub(crate) struct Traces {
    pub rate: f64,
    provider: SdkTracerProvider,
}

impl Traces {
    // Construct and drop the blocking client outside the application's runtime.
    pub(crate) fn start(rate: f64) -> Option<Self> {
        match Self::build(rate) {
            Ok(traces) => Some(traces),
            Err(_) => {
                eprintln!("cannot initialize loopback OTLP exporter; tracing disabled");
                None
            }
        }
    }
    fn build(rate: f64) -> Result<Self, Box<dyn std::error::Error>> {
        let client = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .build()?;
        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_http()
            .with_http_client(client)
            .with_protocol(Protocol::HttpBinary)
            .with_endpoint("http://127.0.0.1:4318/v1/traces")
            .with_timeout(TIMEOUT)
            .build()?;
        let config = BatchConfigBuilder::default()
            .with_max_queue_size(2048)
            .with_max_export_batch_size(256)
            .with_scheduled_delay(Duration::from_secs(1))
            .build();
        let processor = BatchSpanProcessor::builder(Exporter(exporter))
            .with_batch_config(config)
            .build();
        let resource = Resource::builder_empty()
            .with_service_name("hitokoto-api")
            .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
            .build();
        // Sampling has already happened at the HTTP boundary.
        let provider = SdkTracerProvider::builder()
            .with_resource(resource)
            .with_sampler(Sampler::AlwaysOn)
            .with_span_processor(processor)
            .build();
        Ok(Self { provider, rate })
    }
    pub(crate) fn layer<S: Subscriber + for<'a> LookupSpan<'a>>(&self) -> impl Layer<S> + use<S> {
        tracing_opentelemetry::layer()
            .with_tracer(self.provider.tracer("hitokoto-api"))
            .with_location(false)
            .with_threads(false)
            .with_target(false)
            .with_level(false)
            .with_context_activation(false)
            .with_tracked_inactivity(false)
            .with_filter(filter_fn(|m| {
                m.is_span() && m.target() == TARGET && m.name() == NAME
            }))
    }
}
impl Drop for Traces {
    fn drop(&mut self) {
        if self
            .provider
            .shutdown_with_timeout(Duration::from_secs(3))
            .is_err()
        {
            eprintln!("OTLP shutdown incomplete");
        }
        let lost = SAMPLED
            .load(Relaxed)
            .saturating_sub(PROCESSED.load(Relaxed));
        let failed = FAILED.load(Relaxed);
        if lost != 0 || failed != 0 {
            eprintln!("OTLP unprocessed spans: {lost}, failed spans: {failed}");
        }
    }
}

pub(super) struct Sample(Option<Span>);

pub(super) fn sample(req: &Request, rate: f64) -> Option<Sample> {
    if rate <= 0. || (rate < 1. && rand::random::<f64>() >= rate) {
        return None;
    }
    let method = match req.method().as_str() {
        m @ ("GET" | "POST" | "PUT" | "DELETE" | "PATCH" | "OPTIONS" | "HEAD" | "CONNECT"
        | "TRACE") => m,
        _ => "_OTHER",
    };
    let span = tracing::info_span!(
        target: TARGET, parent: None, NAME,
        otel.kind = "server",
        otel.status_code = Empty,
        http.request.method = method,
        http.route = Empty,
        http.response.status_code = Empty,
        error.type = Empty,
        hitokoto.route = Route::from_request(req).into_str()
    );
    if let Some(path) = req.extensions().get::<MatchedPath>() {
        span.record("http.route", path.as_str());
    }
    SAMPLED.fetch_add(1, Relaxed);
    Some(Sample(Some(span)))
}

impl Sample {
    pub(super) fn complete(mut self, status: StatusCode) {
        if let Some(span) = self.0.take() {
            span.record("http.response.status_code", i64::from(status.as_u16()));
            if status.is_server_error() {
                span.record("otel.status_code", "ERROR");
                span.record("error.type", status.as_str());
            }
        }
    }
}
impl Drop for Sample {
    fn drop(&mut self) {
        if let Some(span) = &self.0 {
            span.record("error.type", "cancelled");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        OTelSdkResult, Request, Sampler, SdkTracerProvider, SpanData, SpanExporter, StatusCode,
        Traces, sample,
    };
    use std::sync::{Arc, Mutex};
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Debug, Clone, Default)]
    struct Sink(Arc<Mutex<Vec<SpanData>>>);

    impl SpanExporter for Sink {
        async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
            self.0.lock().unwrap().extend(batch);
            Ok(())
        }
    }

    #[test]
    fn only_allowlisted_server_spans_are_exported() {
        let sink = Sink::default();
        let traces = Traces {
            rate: 1.,
            provider: SdkTracerProvider::builder()
                .with_simple_exporter(sink.clone())
                .with_sampler(Sampler::AlwaysOn)
                .build(),
        };
        let subscriber = tracing_subscriber::registry().with(traces.layer());
        tracing::subscriber::with_default(subscriber, || {
            let req = Request::builder()
                .method("CUSTOM")
                .uri("/private?untrusted")
                .header("x-request-id", "untrusted")
                .body(axum::body::Body::empty())
                .unwrap();
            let _outer = tracing::info_span!("request", request_id = "untrusted").entered();
            tracing::error!("untrusted");
            assert!(sample(&req, 0.).is_none());
            sample(&req, 1.).unwrap().complete(StatusCode::NOT_FOUND);
            sample(&req, 1.)
                .unwrap()
                .complete(StatusCode::SERVICE_UNAVAILABLE);
            drop(sample(&req, 1.));
        });
        let spans = sink.0.lock().unwrap();
        assert_eq!(spans.len(), 3);
        for s in spans.iter() {
            assert!(s.events.is_empty());
            assert_eq!(s.parent_span_id, opentelemetry::trace::SpanId::INVALID);
            assert!(!format!("{s:?}").contains("untrusted"));
            assert_eq!(s.span_kind, opentelemetry::trace::SpanKind::Server);
            assert!(s.attributes.iter().all(|kv| matches!(
                kv.key.as_str(),
                "http.request.method"
                    | "http.response.status_code"
                    | "hitokoto.route"
                    | "error.type"
            )));
        }
        assert_eq!(spans[0].status, opentelemetry::trace::Status::Unset);
        assert!(matches!(
            spans[1].status,
            opentelemetry::trace::Status::Error { .. }
        ));
        assert!(
            spans[2]
                .attributes
                .iter()
                .any(|kv| kv.value.to_string() == "cancelled")
        );
    }
}
