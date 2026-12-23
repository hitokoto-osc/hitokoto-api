//! The private client is used synchronously by one exporter thread. No Hub,
//! request Scope, SDK defaults, proxy, redirects or secondary delivery queue.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::blocking::Client as HttpClient;
use reqwest::header::{CONTENT_TYPE, HeaderValue, RETRY_AFTER};
use reqwest::{StatusCode, Url, redirect, retry};
use sentry::protocol::{EnvelopeItem, Event};
use sentry::transports::{RateLimiter, RateLimitingCategory};
use sentry::{
    Client, ClientOptions, Envelope, MaxRequestBodySize, TracesSamplingStrategy, Transport,
};

use super::event::{Kind, Report};
use super::settings::{Environment, Settings};
use super::worker::Control;

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;

const MINUTE: Duration = Duration::from_secs(60);
const HTTP_LIMIT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Limits {
    recent: VecDeque<(Instant, Kind)>,
    server: RateLimiter,
}

impl Limits {
    fn admit(&mut self, kind: Kind, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|(then, _)| now.duration_since(*then) >= MINUTE)
        {
            self.recent.pop_front();
        }
        if !self.server.is_enabled(RateLimitingCategory::Error) || self.recent.len() >= 60 {
            return false;
        }
        if !kind.severe()
            && (self.recent.iter().filter(|(_, k)| !k.severe()).count() >= 52
                || self.recent.iter().filter(|(_, k)| *k == kind).count() >= 5)
        {
            return false;
        }
        self.recent.push_back((now, kind));
        true
    }

    fn update(&mut self, status: StatusCode, headers: &reqwest::header::HeaderMap) {
        if headers.contains_key("x-sentry-rate-limits") {
            for value in headers
                .get_all("x-sentry-rate-limits")
                .iter()
                .filter_map(|v| v.to_str().ok())
            {
                self.server.update_from_sentry_header(value);
            }
        } else if let Some(value) = headers.get(RETRY_AFTER).and_then(|h| h.to_str().ok()) {
            self.server.update_from_retry_after(value);
        } else if status == StatusCode::TOO_MANY_REQUESTS {
            self.server.update_from_429();
        }
    }
}

struct Destination {
    endpoint: Url,
    auth: HeaderValue,
    http: HttpClient,
}

impl Destination {
    fn send(&self, body: Vec<u8>, timeout: Duration, limits: &mut Limits) -> bool {
        let result = self
            .http
            .post(self.endpoint.clone())
            .timeout(timeout)
            .header("x-sentry-auth", self.auth.clone())
            .header(CONTENT_TYPE, "application/x-sentry-envelope")
            .body(body)
            .send();
        let Ok(response) = result else { return false };
        limits.update(response.status(), response.headers());
        response.status().is_success()
    }
}

struct ErrorsOnly {
    destination: Destination,
    control: Arc<Control>,
    limits: Mutex<Limits>,
    // Only a locally constructed event can be approved, once per capture.
    approved: Mutex<Option<(Kind, Event<'static>)>>,
}

impl ErrorsOnly {
    fn before_send(&self, mut processed: Event<'static>) -> Option<Event<'static>> {
        processed.sdk = None;
        let pending = self.approved.lock().ok()?;
        let (_, expected) = pending.as_ref()?;
        (processed == *expected).then(|| expected.clone())
    }

    fn encode(&self, envelope: Envelope) -> Option<(Kind, Vec<u8>)> {
        let mut events = envelope.into_items().filter_map(|item| match item {
            EnvelopeItem::Event(event) => Some(event),
            _ => None,
        });
        let received = events.next()?;
        let (kind, expected) = self.approved.lock().ok()?.take()?;
        if events.next().is_some() || *received != expected {
            return None;
        }
        // Never forward SDK headers or a client report appended after before_send.
        let approved = serde_json::to_vec(&expected).ok()?;
        let mut bytes = Vec::new();
        Envelope::from(expected).to_writer(&mut bytes).ok()?;
        let mut lines = bytes.split(|b| *b == b'\n');
        if lines.nth(2)? != approved || !lines.next()?.is_empty() || lines.next().is_some() {
            return None;
        }
        Some((kind, bytes))
    }
}

impl Transport for ErrorsOnly {
    fn send_envelope(&self, envelope: Envelope) {
        let Some((kind, body)) = self.encode(envelope) else {
            return;
        };
        let Ok(mut limits) = self.limits.lock() else {
            return;
        };
        if !limits.admit(kind, Instant::now()) {
            self.control.limited();
            return;
        }
        let timeout = self.control.remaining().min(HTTP_LIMIT);
        if timeout.is_zero() {
            self.control.expired();
        } else if !self.destination.send(body, timeout, &mut limits) {
            self.control.failed();
        }
    }
}

pub(super) struct Reporter {
    client: Client,
    transport: Arc<ErrorsOnly>,
    environment: Environment,
}

impl Reporter {
    pub(super) fn new(settings: Settings, control: Arc<Control>) -> Option<Self> {
        let http = HttpClient::builder()
            .https_only(true)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(HTTP_LIMIT)
            .build()
            .ok()?;
        let endpoint = settings.project.endpoint();
        Self::connect(settings, control, http, endpoint)
    }

    fn connect(
        settings: Settings,
        control: Arc<Control>,
        http: HttpClient,
        endpoint: Url,
    ) -> Option<Self> {
        let dsn = settings.project.into_dsn();
        let mut auth = HeaderValue::from_str(&dsn.to_auth(None).to_string()).ok()?;
        auth.set_sensitive(true);
        let transport = Arc::new(ErrorsOnly {
            destination: Destination {
                endpoint,
                auth,
                http,
            },
            control,
            limits: Mutex::default(),
            approved: Mutex::default(),
        });
        let filter = transport.clone();
        let mut options = ClientOptions::default()
            .send_default_pii(false)
            .attach_stacktrace(false)
            .max_request_body_size(MaxRequestBodySize::None)
            .max_breadcrumbs(0)
            .default_integrations(false)
            .debug(false)
            .sample_rate(settings.rate.get())
            .before_send(move |event| filter.before_send(event))
            .transport(transport.clone());
        options.dsn = Some(dsn);
        options.auto_session_tracking = false;
        options.traces_sampling_strategy = TracesSamplingStrategy::Disabled;
        let client = Client::with_options(options);
        Some(Self {
            client,
            transport,
            environment: settings.environment,
        })
    }

    pub(super) fn capture(&self, report: Report) {
        let event = report.event(self.environment);
        let Ok(mut pending) = self.transport.approved.lock() else {
            return;
        };
        *pending = Some((report.kind, event.clone()));
        drop(pending);
        if self.client.capture_event(event, None).is_nil() {
            self.transport.control.sampled();
        }
        if let Ok(mut pending) = self.transport.approved.lock() {
            *pending = None;
        }
    }

    pub(super) fn finish(self) {
        let control = &self.transport.control;
        self.client.flush(Some(control.remaining()));
        self.client.close(Some(control.remaining()));
    }
}
