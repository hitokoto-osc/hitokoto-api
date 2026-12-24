//! Only these finite classifications can become event fields.
use std::borrow::Cow;
use std::time::SystemTime;

use axum::http::StatusCode;
use sentry::protocol::{Event, Exception, Level};
use strum::IntoStaticStr;

use super::settings::Environment;
use super::stack::Stack;
use crate::http::{ROUTE_LABEL, Route};

const PANIC_KIND: &str = "panic";
pub(super) const STACK_SOURCE: &str = "stack_source";

#[derive(Clone, Copy, PartialEq, Eq, IntoStaticStr)]
#[strum(serialize_all = "snake_case", const_into_str)]
pub(super) enum Subsystem {
    Statistics,
    Bundle,
    Runtime,
    Listener,
}

#[derive(IntoStaticStr)]
#[strum(serialize_all = "snake_case", const_into_str)]
pub(super) enum StackSource {
    Origin,
    Boundary,
    Unavailable,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Panic,
    Http(Route, StatusCode),
    Serialization(Route),
    Stopped {
        subsystem: Subsystem,
        reason: &'static str,
    },
}

impl Kind {
    pub(super) fn severe(self) -> bool {
        matches!(self, Self::Panic | Self::Stopped { .. })
    }
}

pub(super) struct Report {
    pub kind: Kind,
    pub stack: Stack,
    pub time: SystemTime,
}

impl Report {
    pub(super) fn new(kind: Kind, stack: Stack) -> Self {
        Self {
            kind,
            stack,
            time: SystemTime::now(),
        }
    }

    pub(super) fn event(&self, environment: Environment) -> Event<'static> {
        let mut event = Event {
            platform: "native".into(),
            release: Some(concat!(env!("CARGO_PKG_NAME"), "@", env!("CARGO_PKG_VERSION")).into()),
            environment: Some(environment.into_str().into()),
            timestamp: self.time,
            level: if self.kind.severe() {
                Level::Fatal
            } else {
                Level::Error
            },
            ..Event::default()
        };
        let mut fingerprint: Vec<Cow<'static, str>> =
            vec![env!("CARGO_PKG_NAME").into(), "v1".into()];
        let (kind, title) = match self.kind {
            Kind::Panic => {
                fingerprint.extend([PANIC_KIND.into(), "{{ default }}".into()]);
                (PANIC_KIND, "Application panic")
            }
            Kind::Stopped { subsystem, reason } => {
                fingerprint.extend([subsystem.into_str().into(), reason.into()]);
                (reason, "Service stopped")
            }
            Kind::Http(route, _) | Kind::Serialization(route) => {
                let (code, status) = match self.kind {
                    Kind::Http(_, status) => ("http_5xx", status),
                    _ => ("serialization", StatusCode::INTERNAL_SERVER_ERROR),
                };
                fingerprint.extend([code.into(), route.into_str().into()]);
                if matches!(self.kind, Kind::Http(..)) {
                    fingerprint.push(status.as_str().to_owned().into());
                }
                event
                    .tags
                    .insert(ROUTE_LABEL.into(), route.into_str().into());
                event.tags.insert("status".into(), status.as_str().into());
                (code, "Unexpected HTTP server error")
            }
        };
        let stacktrace = self.stack.attach(&mut event);
        let source = if stacktrace.is_none() {
            StackSource::Unavailable
        } else if matches!(self.kind, Kind::Panic | Kind::Serialization(_)) {
            StackSource::Origin
        } else {
            StackSource::Boundary
        };
        event.tags.insert("error_kind".into(), kind.into());
        event
            .tags
            .insert(STACK_SOURCE.into(), source.into_str().into());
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
