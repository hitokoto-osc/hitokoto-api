//! Error reporting has no global Sentry client, tracing layer or request scope.
mod event;
mod settings;
mod stack;
mod transport;
mod worker;

use axum::response::Response;
use tokio::task::JoinError;

use self::event::{Kind, Report, Subsystem};
pub(crate) use self::settings::Settings;
pub(crate) use self::stack::Stack;
pub(crate) use self::worker::{Guard, enabled};
use crate::bootstrap::{CREATE_RUNTIME, Error, SERVE_HTTP, WAIT_SHUTDOWN};
use crate::http::Route;
use crate::requests::StatsError;
use crate::snapshot::SyncError;

#[derive(Clone)]
pub(crate) enum Classification {
    Expected,
    Serialization(Stack),
}

pub(crate) fn response(route: Route, response: &mut Response) {
    if let Some(report) = classify(route, response) {
        worker::offer(report);
    }
}

fn classify(route: Route, response: &mut Response) -> Option<Report> {
    let status = response.status();
    if !status.is_server_error() {
        return None;
    }
    let report = match response.extensions_mut().remove::<Classification>() {
        Some(Classification::Expected) => return None,
        Some(Classification::Serialization(stack)) => {
            Report::new(Kind::Serialization(route), stack)
        }
        None => Report::new(Kind::Http(route, status), Stack::capture()),
    };
    Some(report)
}

fn task_panicked(mut err: &(dyn std::error::Error + 'static)) -> bool {
    loop {
        if err
            .downcast_ref::<JoinError>()
            .is_some_and(JoinError::is_panic)
        {
            return true;
        }
        let Some(source) = err.source() else {
            return false;
        };
        err = source;
    }
}

pub(crate) fn stopped(error: &Error) {
    if !enabled() || task_panicked(error) {
        return;
    }
    let (subsystem, reason, stack) = match error {
        Error::Configuration { .. }
        | Error::Logging { .. }
        | Error::Bundle {
            source: SyncError::Schedule | SyncError::Cron { .. } | SyncError::Url,
            ..
        } => return,
        Error::Writer {
            source: StatsError::Storage { stack, .. },
            ..
        } => (Subsystem::Statistics, "write_failed", stack.clone()),
        Error::Writer { source, stack } => (
            Subsystem::Statistics,
            match source {
                StatsError::Capacity { .. } => "capacity",
                _ => "writer_stopped",
            },
            stack.clone(),
        ),
        Error::Statistics { stack, .. } => (Subsystem::Statistics, "open_failed", stack.clone()),
        Error::Bundle { stack, source } => (Subsystem::Bundle, source.code(), stack.clone()),
        Error::Io {
            stack, operation, ..
        } => match *operation {
            CREATE_RUNTIME => (Subsystem::Runtime, "create_failed", stack.clone()),
            WAIT_SHUTDOWN => (Subsystem::Runtime, "signal_failed", stack.clone()),
            SERVE_HTTP => (Subsystem::Listener, "serve_failed", stack.clone()),
            _ => (Subsystem::Listener, "bind_failed", stack.clone()),
        },
        Error::Task { stack, .. } => (Subsystem::Runtime, "task_failed", stack.clone()),
        Error::UnexpectedExit => (Subsystem::Runtime, "unexpected_exit", Stack::capture()),
        Error::DrainTimeout => (Subsystem::Listener, "drain_timeout", Stack::capture()),
    };
    worker::offer(Report::new(Kind::Stopped { subsystem, reason }, stack));
}

#[cfg(test)]
mod tests {
    use super::{Classification, Kind, Route};
    use crate::requests::StatsError;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;

    #[tokio::test]
    async fn joins_preserve_panic_identity_through_wrappers() {
        let source = tokio::spawn(async { panic!("synthetic task") })
            .await
            .unwrap_err();
        assert!(super::task_panicked(&source));
        let wrapped = StatsError::<std::io::Error>::Task { source };
        assert!(super::task_panicked(&wrapped));
        assert!(!super::task_panicked(&std::io::Error::other("panic")));
    }

    #[test]
    fn only_unexpected_server_errors_are_candidates() {
        let route = Route::from_request(&axum::extract::Request::new(axum::body::Body::empty()));
        for code in 400..=499 {
            let mut response = StatusCode::from_u16(code).unwrap().into_response();
            assert!(super::classify(route, &mut response).is_none());
        }
        let mut response = StatusCode::INTERNAL_SERVER_ERROR.into_response();
        response.extensions_mut().insert(Classification::Expected);
        assert!(super::classify(route, &mut response).is_none());
        let mut unknown = StatusCode::BAD_GATEWAY.into_response();
        let report = super::classify(route, &mut unknown).unwrap();
        assert!(matches!(
            report.kind,
            Kind::Http(_, StatusCode::BAD_GATEWAY)
        ));
        let event = report.event(super::settings::Environment::Development);
        assert_eq!(
            event.tags[super::event::STACK_SOURCE],
            super::event::StackSource::Boundary.into_str()
        );
    }
}
