//! HTTP server backed by recoverable sentence bundle snapshots.
#![forbid(unsafe_code)]

// Capture task parents at submission, never on a worker's first poll.
macro_rules! app_scope {
    ($site:ident, $future:expr) => {{
        #[cfg(feature = "sentry")]
        let future = crate::reporting::scope(crate::reporting::Site::$site, $future);
        #[cfg(not(feature = "sentry"))]
        let future = $future;
        future
    }};
}

macro_rules! app_blocking {
    ($operation:expr) => {{
        #[cfg(feature = "sentry")]
        let operation = crate::reporting::inherit($operation);
        #[cfg(not(feature = "sentry"))]
        let operation = $operation;
        tokio::task::spawn_blocking(operation)
    }};
}

mod banner;
mod bootstrap;
mod config;
mod directory;
mod http;
mod index;
mod logging;
#[cfg(feature = "sentry")]
mod reporting;
mod requests;
mod sentence_bundle;
mod site;
mod snapshot;
mod storage;

pub use bootstrap::{Error, run};
