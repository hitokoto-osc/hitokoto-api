use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use snafu::Snafu;

use super::observation::Anchors;

pub(crate) const SLOTS: i64 = 25 * 3600 + 120;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) struct Totals {
    pub(crate) all: u64,
    #[serde(default)]
    pub(crate) hosts: BTreeMap<String, u64>,
}

impl Totals {
    pub(crate) fn includes(&self, other: &Self) -> bool {
        self.all >= other.all
            && other
                .hosts
                .iter()
                .all(|(host, n)| self.hosts.get(host).copied().unwrap_or_default() >= *n)
    }

    pub(crate) fn add(&mut self, delta: &Self) -> Result<(), Overflow> {
        self.all = self.all.checked_add(delta.all).ok_or(Overflow)?;
        for (host, n) in &delta.hosts {
            let count = self.hosts.entry(host.clone()).or_default();
            *count = count.checked_add(*n).ok_or(Overflow)?;
        }
        Ok(())
    }
}

#[derive(Debug, Snafu)]
#[snafu(display("request counter overflow"))]
pub struct Overflow;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub(crate) enum Origin {
    Local,
    Json,
    RedisPending,
    Redis,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Checkpoint {
    pub(crate) instance_id: String,
    pub(crate) generation: u64,
    pub(crate) sequence: u64,
    pub(crate) origin: Origin,
    #[serde(default, skip_serializing_if = "Anchors::is_empty")]
    pub(crate) anchors: Anchors,
    pub(crate) totals: Totals,
    pub(crate) last_second: i64,
}

pub(crate) struct Recovery {
    pub(crate) head: Checkpoint,
    pub(crate) buckets: BTreeMap<i64, Totals>,
}

/// Absolute cumulative totals and only changed, observed seconds. A host
/// present with value zero was observed, an absent host was not observed.
#[derive(Clone, Serialize)]
pub(crate) struct Batch {
    pub(crate) head: Checkpoint,
    pub(crate) buckets: BTreeMap<i64, Totals>,
}

/// Implementations own an exclusive lease. All methods run off the executor.
/// Recover fences older writers. Commit atomically replaces the checkpoint
/// and changed seconds. Resolve an ambiguous result before any retry.
pub(crate) trait StatsStore: Send + 'static {
    type Error: std::error::Error + Send;
    fn recover(&mut self) -> Result<Recovery, Self::Error>;
    fn commit(&mut self, batch: &Batch) -> Result<(), Self::Error>;
    fn verify(&mut self, batch: &Batch) -> Result<bool, Self::Error>;
}
