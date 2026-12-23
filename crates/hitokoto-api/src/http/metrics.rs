//! Bounded dimensions. The request path updates one disjoint bucket;
//! scrape-time prefix sums keep +Inf and count identical even during traffic.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use axum::extract::{MatchedPath, Request};
use axum::http::StatusCode;

use crate::requests::Observation;

const ROUTES: [&str; 5] = ["sentence", "ping", "status", "debug", "unknown"];
const LIMITS: [u64; 8] = [
    1_000, 3_000, 10_000, 25_000, 50_000, 100_000, 250_000, 1_000_000,
];
const HTTP: &str = "hitokoto_http_requests";
const SITE: &str = "hitokoto_site_requests";
const DURATION: &str = "hitokoto_http_request_duration_seconds";

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) struct Route(usize);

impl Route {
    pub(crate) fn from_request(req: &Request) -> Self {
        Self(
            match req
                .extensions()
                .get::<MatchedPath>()
                .map(MatchedPath::as_str)
            {
                Some("/") => 0,
                Some("/ping") => 1,
                Some("/status") => 2,
                Some("/test" | "/crash") => 3,
                _ => 4,
            },
        )
    }
    #[cfg(any(feature = "otlp", feature = "sentry"))]
    pub(crate) fn label(self) -> &'static str {
        ROUTES[self.0]
    }
}

#[derive(Default)]
struct Histogram {
    codes: [AtomicU64; 5],
    buckets: [AtomicU64; LIMITS.len() + 1],
    micros: AtomicU64,
}

#[derive(Default)]
pub(crate) struct Metrics([Histogram; ROUTES.len()]);

pub(super) struct Gauges {
    pub start: i64,
    pub rss: u64,
    pub updated_ms: i64,
    pub sentences: u64,
    pub now: i64,
}

impl Metrics {
    pub(super) fn record(&self, route: Route, status: StatusCode, elapsed: Duration) {
        let histogram = &self.0[route.0];
        let class = usize::from(status.as_u16() / 100).clamp(1, 5) - 1;
        let bucket = LIMITS.partition_point(|&n| elapsed > Duration::from_micros(n));
        histogram.codes[class].fetch_add(1, Relaxed);
        histogram.buckets[bucket].fetch_add(1, Relaxed);
        histogram
            .micros
            .fetch_add(elapsed.as_micros() as u64, Relaxed);
    }

    pub(super) fn render(&self, om: bool, view: &Observation, g: Gauges) -> String {
        let mut out = String::with_capacity(10000);
        let suffix = if om { "" } else { "_total" };
        family(
            &mut out,
            &format!("{HTTP}{suffix}"),
            "counter",
            "Responses by route and status class.",
        );
        for (route, histogram) in ROUTES.iter().zip(&self.0) {
            for (i, n) in histogram.codes.iter().enumerate() {
                writeln!(
                    out,
                    r#"{HTTP}_total{{route="{route}",code_class="{}xx"}} {}"#,
                    i + 1,
                    n.load(Relaxed)
                )
                .unwrap();
            }
        }
        family(
            &mut out,
            &format!("{SITE}{suffix}"),
            "counter",
            "Process requests at the latest accounting tick.",
        );
        for (site, value) in &view.process.sites {
            writeln!(out, r#"{SITE}_total{{site="{site}"}} {value}"#).unwrap();
        }
        family(
            &mut out,
            DURATION,
            "histogram",
            "Seconds until application response headers.",
        );
        for (route, histogram) in ROUTES.iter().zip(&self.0) {
            let mut total = 0;
            for (i, n) in histogram.buckets.iter().enumerate() {
                total += n.load(Relaxed);
                let le = LIMITS
                    .get(i)
                    .map_or_else(|| "+Inf".to_owned(), |n| format!("{:?}", *n as f64 / 1e6));
                writeln!(
                    out,
                    r#"{DURATION}_bucket{{route="{route}",le="{le}"}} {total}"#
                )
                .unwrap();
            }
            writeln!(
                out,
                r#"{DURATION}_sum{{route="{route}"}} {}"#,
                histogram.micros.load(Relaxed) as f64 / 1e6
            )
            .unwrap();
            writeln!(out, r#"{DURATION}_count{{route="{route}"}} {total}"#).unwrap();
        }
        gauge(
            &mut out,
            "process_start_time_seconds",
            "Process startup timestamp.",
            g.start,
        );
        gauge(
            &mut out,
            "process_resident_memory_bytes",
            "Process resident memory.",
            g.rss,
        );
        gauge(
            &mut out,
            "hitokoto_bundle_updated_timestamp_seconds",
            "Sentence bundle timestamp.",
            g.updated_ms as f64 / 1000.,
        );
        gauge(
            &mut out,
            "hitokoto_bundle_sentences",
            "Sentences in the active bundle.",
            g.sentences,
        );
        if let Some(receipt) = view
            .durable
            .filter(|r| r.last_second > 0 && r.last_second <= g.now)
        {
            gauge(
                &mut out,
                "hitokoto_requests_checkpoint_age_seconds",
                "Age of the confirmed accounting checkpoint.",
                g.now - receipt.last_second,
            );
        }
        if om {
            out.push_str("# EOF\n");
        }
        out
    }
}

fn family(out: &mut String, name: &str, kind: &str, help: &str) {
    writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}").unwrap();
}
fn gauge(out: &mut String, name: &str, help: &str, value: impl std::fmt::Display) {
    family(out, name, "gauge", help);
    writeln!(out, "{name} {value}").unwrap();
}

#[cfg(test)]
mod tests {
    use super::{Duration, LIMITS, Metrics, Relaxed, Route, StatusCode};
    #[test]
    fn boundaries_are_inclusive() {
        let metrics = Metrics::default();
        for n in LIMITS {
            metrics.record(Route(0), StatusCode::OK, Duration::from_micros(n));
            metrics.record(
                Route(0),
                StatusCode::NOT_FOUND,
                Duration::from_micros(n) + Duration::from_nanos(1),
            );
        }
        assert_eq!(
            metrics.0[0].buckets.each_ref().map(|v| v.load(Relaxed)),
            [1, 2, 2, 2, 2, 2, 2, 2, 1]
        );
        assert_eq!(
            metrics.0[0].codes.each_ref().map(|v| v.load(Relaxed)),
            [0, 8, 0, 8, 0]
        );
    }
}
