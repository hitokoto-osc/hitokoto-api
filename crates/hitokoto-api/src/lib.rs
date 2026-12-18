//! HTTP server backed by recoverable sentence bundle snapshots.
#![forbid(unsafe_code)]

mod bootstrap;
mod config;
mod http;
mod index;
mod logging;
mod sentence_bundle;
mod snapshot;

pub use bootstrap::{Error, run};
