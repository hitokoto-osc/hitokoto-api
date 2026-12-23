//! Error reporting has no global Sentry client, tracing layer or request scope.
mod event;
mod settings;
mod stack;
mod transport;
mod worker;

use axum::response::Response;
use tokio::task::JoinError;

use self::event::{Kind, PanicSite, Report};
pub(crate) use self::settings::Settings;
pub(crate) use self::stack::{Failure, Site, Stack, enter, inherit, scope};
pub(crate) use self::worker::{Guard, enabled};
use crate::bootstrap::Error;
use crate::http::Route;
use crate::requests::StatsError;
use crate::snapshot::SyncError;

#[derive(Clone, Copy)]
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
            Report::new(Kind::Serialization(route), stack, true)
        }
        None => Report::new(Kind::Http(route, status), Stack::current(), false),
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
        } => ("statistics", "write_failed", *stack),
        Error::Writer { source, stack } => (
            "statistics",
            match source {
                StatsError::Capacity { .. } => "capacity",
                _ => "writer_stopped",
            },
            stack.stack(),
        ),
        Error::Statistics { stack, .. } => ("statistics", "open_failed", stack.stack()),
        Error::Bundle { stack, source } => ("bundle", source.code(), stack.stack()),
        Error::Io {
            stack, operation, ..
        } => match *operation {
            "create runtime" => ("runtime", "create_failed", stack.stack()),
            "wait for shutdown" => ("runtime", "signal_failed", stack.stack()),
            "serve HTTP" => ("listener", "serve_failed", stack.stack()),
            _ => ("listener", "bind_failed", stack.stack()),
        },
        Error::Task { stack, .. } => ("runtime", "task_failed", stack.stack()),
        Error::UnexpectedExit => ("runtime", "unexpected_exit", Stack::current()),
        Error::DrainTimeout => ("listener", "drain_timeout", Stack::current()),
    };
    worker::offer(Report::new(
        Kind::Stopped { subsystem, reason },
        stack,
        false,
    ));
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
        assert!(!report.origin);
    }
}
