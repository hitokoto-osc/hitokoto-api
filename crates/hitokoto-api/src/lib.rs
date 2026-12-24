//! HTTP server backed by recoverable sentence bundle snapshots.
#![forbid(unsafe_code)]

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
