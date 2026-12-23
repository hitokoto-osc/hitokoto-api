//! Only these finite classifications can become event fields.
use std::borrow::Cow;
use std::time::SystemTime;

use axum::http::StatusCode;
use sentry::protocol::{Event, Exception, Level};

use super::settings::Environment;
use super::stack::Stack;
use crate::http::{ROUTE_LABEL, Route};

const PANIC_KIND: &str = "panic";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum PanicSite {
    Sentence,
    Middleware,
    Statistics,
    Bundle,
    Bootstrap,
    Unknown,
}

impl PanicSite {
    fn code(self) -> &'static str {
        match self {
            Self::Sentence => "sentence",
            Self::Middleware => "middleware",
            Self::Statistics => "statistics",
            Self::Bundle => "bundle",
            Self::Bootstrap => "bootstrap",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Panic(PanicSite),
    Http(Route, StatusCode),
    Serialization(Route),
    Stopped {
        subsystem: &'static str,
        reason: &'static str,
    },
}

impl Kind {
    pub(super) fn severe(self) -> bool {
        matches!(self, Self::Panic(_) | Self::Stopped { .. })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Report {
    pub kind: Kind,
    pub stack: Stack,
    pub origin: bool,
    pub time: SystemTime,
}

impl Report {
    pub(super) fn new(kind: Kind, stack: Stack, origin: bool) -> Self {
        Self {
            kind,
            stack,
            origin,
            time: SystemTime::now(),
        }
    }

    pub(super) fn event(self, environment: Environment) -> Event<'static> {
        let mut event = Event {
            platform: "native".into(),
            release: Some(concat!("hitokoto-api@", env!("CARGO_PKG_VERSION")).into()),
            environment: Some(environment.name().into()),
            timestamp: self.time,
            level: if self.kind.severe() {
                Level::Fatal
            } else {
                Level::Error
            },
            ..Event::default()
        };
        let mut fingerprint: Vec<Cow<'static, str>> = vec!["hitokoto-api".into(), "v1".into()];
        let (kind, title) = match self.kind {
            Kind::Panic(site) => {
                fingerprint.extend([PANIC_KIND.into(), site.code().into()]);
                (PANIC_KIND, "Application panic")
            }
            Kind::Stopped { subsystem, reason } => {
                fingerprint.extend([subsystem.into(), reason.into()]);
                (reason, "Service stopped")
            }
            Kind::Http(route, _) | Kind::Serialization(route) => {
                let (code, status) = match self.kind {
                    Kind::Http(_, status) => ("http_5xx", status),
                    _ => ("serialization", StatusCode::INTERNAL_SERVER_ERROR),
                };
                fingerprint.extend([code.into(), route.label().into()]);
                if matches!(self.kind, Kind::Http(..)) {
                    fingerprint.push(status.as_str().to_owned().into());
                }
                event.tags.insert(ROUTE_LABEL.into(), route.label().into());
                event.tags.insert("status".into(), status.as_str().into());
                (code, "Unexpected HTTP server error")
            }
        };
        let stacktrace = self.stack.encode();
        let source = if stacktrace.is_none() {
            "unavailable"
        } else if self.origin {
            "origin"
        } else {
            "boundary"
        };
        event.tags.insert("error_kind".into(), kind.into());
        event.tags.insert("stack_source".into(), source.into());
        event.fingerprint = Cow::Owned(fingerprint);
        event.exception.values.push(Exception {
            ty: kind.into(),
            value: Some(title.into()),
            stacktrace,
            ..Exception::default()
        });
        event
    }
}
