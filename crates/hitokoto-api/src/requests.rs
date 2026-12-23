//! Request accounting is independent of HTTP and the database engine.
mod model;
mod observation;
pub(crate) use observation::Observation;
mod service;
mod window;
#[cfg(test)]
mod window_tests;

pub(crate) use model::{Batch, Checkpoint, Origin, Recovery, SLOTS, StatsStore, Totals};
pub(crate) use service::{Counters, Service, StatsError};
pub(crate) use window::{RequestSummary, Summary};
