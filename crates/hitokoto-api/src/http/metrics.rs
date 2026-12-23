//! Bounded dimensions. The request path updates one disjoint bucket;
//! scrape-time prefix sums keep +Inf and count identical even during traffic.
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use axum::extract::{MatchedPath, Request};
use axum::http::StatusCode;

use super::paths;
use crate::requests::Observation;

const TOTAL_SUFFIX: &str = "_total";
pub(crate) const ROUTE_LABEL: &str = "route";
const LIMITS: [u64; 8] = [
    1_000, 3_000, 10_000, 25_000, 50_000, 100_000, 250_000, 1_000_000,
];
const HTTP: &str = "hitokoto_http_requests";
const SITE: &str = "hitokoto_site_requests";
const DURATION: &str = "hitokoto_http_request_duration_seconds";

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Route {
    Sentence,
    Ping,
    Status,
    Debug,
    Unknown,
}

impl Route {
    const ALL: [Self; 5] = [
        Self::Sentence,
        Self::Ping,
        Self::Status,
        Self::Debug,
        Self::Unknown,
    ];

    pub(crate) fn from_request(req: &Request) -> Self {
        match req
            .extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str)
        {
            Some(paths::SENTENCE) => Self::Sentence,
            Some(paths::PING) => Self::Ping,
            Some(paths::STATUS) => Self::Status,
            Some(paths::TEST | paths::CRASH) => Self::Debug,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Sentence => "sentence",
            Self::Ping => "ping",
            Self::Status => "status",
            Self::Debug => "debug",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy)]
enum MetricKind {
    Counter,
    Histogram,
    Gauge,
}

impl MetricKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Counter => "counter",
            Self::Histogram => "histogram",
            Self::Gauge => "gauge",
        }
    }
}

#[derive(Default)]
struct Histogram {
    codes: [AtomicU64; 5],
    buckets: [AtomicU64; LIMITS.len() + 1],
    micros: AtomicU64,
}

#[derive(Default)]
pub(crate) struct Metrics([Histogram; Route::ALL.len()]);

pub(super) struct Gauges {
    pub start: i64,
    pub rss: u64,
    pub updated_ms: i64,
    pub sentences: u64,
    pub now: i64,
}

impl Metrics {
    pub(super) fn record(&self, route: Route, status: StatusCode, elapsed: Duration) {
        let histogram = &self.0[route as usize];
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
        let suffix = if om { "" } else { TOTAL_SUFFIX };
        family(
            &mut out,
            &format!("{HTTP}{suffix}"),
            MetricKind::Counter,
            "Responses by route and status class.",
        );
        for route in Route::ALL {
            let histogram = &self.0[route as usize];
            let route = route.label();
            for (i, n) in histogram.codes.iter().enumerate() {
                writeln!(
                    out,
                    r#"{HTTP}{TOTAL_SUFFIX}{{{ROUTE_LABEL}="{route}",code_class="{}xx"}} {}"#,
                    i + 1,
                    n.load(Relaxed)
                )
                .unwrap();
            }
        }
        family(
            &mut out,
            &format!("{SITE}{suffix}"),
            MetricKind::Counter,
            "Process requests at the latest accounting tick.",
        );
        for (site, value) in &view.process.sites {
            let site = site.as_str();
            writeln!(out, r#"{SITE}{TOTAL_SUFFIX}{{site="{site}"}} {value}"#).unwrap();
        }
        family(
            &mut out,
            DURATION,
            MetricKind::Histogram,
            "Seconds until application response headers.",
        );
        for route in Route::ALL {
            let histogram = &self.0[route as usize];
            let route = route.label();
            let mut total = 0;
            for (i, n) in histogram.buckets.iter().enumerate() {
                total += n.load(Relaxed);
                let le = LIMITS
                    .get(i)
                    .map_or_else(|| "+Inf".to_owned(), |n| format!("{:?}", *n as f64 / 1e6));
                writeln!(
                    out,
                    r#"{DURATION}_bucket{{{ROUTE_LABEL}="{route}",le="{le}"}} {total}"#
                )
                .unwrap();
            }
            writeln!(
                out,
                r#"{DURATION}_sum{{{ROUTE_LABEL}="{route}"}} {}"#,
                histogram.micros.load(Relaxed) as f64 / 1e6
            )
            .unwrap();
            writeln!(
                out,
                r#"{DURATION}_count{{{ROUTE_LABEL}="{route}"}} {total}"#
            )
            .unwrap();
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

fn family(out: &mut String, name: &str, kind: MetricKind, help: &str) {
    let kind = kind.as_str();
    writeln!(out, "# HELP {name} {help}\n# TYPE {name} {kind}").unwrap();
}
fn gauge(out: &mut String, name: &str, help: &str, value: impl std::fmt::Display) {
    family(out, name, MetricKind::Gauge, help);
    writeln!(out, "{name} {value}").unwrap();
}

#[cfg(test)]
mod tests {
    use super::{Duration, LIMITS, Metrics, Relaxed, Route, StatusCode};
    #[test]
    fn boundaries_are_inclusive() {
        let metrics = Metrics::default();
        for n in LIMITS {
            metrics.record(Route::Sentence, StatusCode::OK, Duration::from_micros(n));
            metrics.record(
                Route::Sentence,
                StatusCode::NOT_FOUND,
                Duration::from_micros(n) + Duration::from_nanos(1),
            );
        }
        assert_eq!(
            metrics.0[Route::Sentence as usize]
                .buckets
                .each_ref()
                .map(|v| v.load(Relaxed)),
            [1, 2, 2, 2, 2, 2, 2, 2, 1]
        );
        assert_eq!(
            metrics.0[Route::Sentence as usize]
                .codes
                .each_ref()
                .map(|v| v.load(Relaxed)),
            [0, 8, 0, 8, 0]
        );
    }
}
