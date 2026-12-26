use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::Utc;
use snafu::{ResultExt as _, Snafu};
use tokio::sync::watch;
use tokio::task::{self, JoinSet};
use tokio::time::{self, Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::model::{Batch, Checkpoint, Origin, Overflow, SLOTS, StatsStore, Totals};
use super::observation::Confirmation;
use super::window::{History, Summary};
use crate::config::Requests;

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;

#[derive(Debug, Snafu)]
pub enum StatsError<E: std::error::Error + 'static> {
    #[snafu(display("request storage failed: {source}"))]
    Storage {
        source: E,
        #[cfg(feature = "sentry")]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("request writer stopped"))]
    Task { source: task::JoinError },
    #[snafu(display("counter capacity exceeded"))]
    Capacity { source: Overflow },
}

pub(crate) struct Counters {
    hosts: BTreeMap<String, AtomicU64>,
    other: AtomicU64,
}

impl Counters {
    pub(crate) fn counter(&self, host: Option<&str>) -> &AtomicU64 {
        host.and_then(|key| self.hosts.get(key))
            .unwrap_or(&self.other)
    }

    fn drain(&self) -> Totals {
        let mut all = self.other.swap(0, Ordering::Relaxed);
        let hosts = self
            .hosts
            .iter()
            .map(|(name, n)| {
                let count = n.swap(0, Ordering::Relaxed);
                all += count;
                (name.clone(), count)
            })
            .collect();
        Totals { all, hosts }
    }
}

struct Accounting {
    observation: Option<super::Observation>,
    head: Checkpoint,
    history: History,
    dirty: BTreeMap<i64, Totals>,
    changed: bool,
}

impl Accounting {
    fn tick(
        &mut self,
        second: i64,
        counters: &Counters,
        final_flush: bool,
    ) -> Result<(), Overflow> {
        if second <= self.head.last_second {
            if second < self.head.last_second {
                tracing::warn!("wall clock behind last observation, deferring request attribution");
            }
            // While time is reversed never rewrite a committed second. At
            // shutdown retain the cumulative tail without inventing coverage.
            if final_flush {
                let tail = counters.drain();
                self.head.totals.add(&tail)?;
                self.changed |= tail.all > 0;
            }
            return Ok(());
        }
        let delta = counters.drain();
        if final_flush && delta.all == 0 {
            return Ok(());
        }
        self.head.totals.add(&delta)?;
        self.history.observe(second, &delta);
        self.head.last_second = second;
        // Shutdown rounds up a partial second for cumulative accounting.
        // It cannot attest that we actually sampled the next UTC boundary.
        if !final_flush && let Some(view) = &mut self.observation {
            view.observe(&self.head, &delta);
        }
        self.dirty.insert(second, delta);
        while self
            .dirty
            .first_key_value()
            .is_some_and(|(&s, _)| s <= second - SLOTS)
        {
            self.dirty.pop_first();
        }
        self.changed = true;
        Ok(())
    }

    fn summary(&self, now: i64) -> Arc<Summary> {
        let mut result = self.history.summary(
            now.max(self.head.last_second),
            &self.head.totals,
            self.head.origin == Origin::RedisPending,
        );
        result.observation = self.observation.clone().map(Arc::new);
        Arc::new(result)
    }

    fn imported(&mut self, totals: &Totals) -> Result<(), Overflow> {
        self.head.totals.add(totals)?;
        self.head.origin = Origin::Redis;
        self.head.anchors = Default::default();
        if let Some(view) = &mut self.observation {
            view.imported();
        }
        self.changed = true;
        Ok(())
    }

    fn batch(&mut self) -> Result<(Batch, Option<Confirmation>), Overflow> {
        self.changed = false;
        self.head.sequence = self.head.sequence.checked_add(1).ok_or(Overflow)?;
        let confirmation = self
            .observation
            .as_mut()
            .map(|view| view.stage(&mut self.head));
        let batch = Batch {
            head: self.head.clone(),
            buckets: std::mem::take(&mut self.dirty),
        };
        Ok((batch, confirmation))
    }
}

pub(crate) struct Service<S> {
    pub(crate) counters: Arc<Counters>,
    summary: watch::Sender<Arc<Summary>>,
    accounting: Accounting,
    store: S,
    interval: Duration,
}

impl<S: StatsStore> Service<S> {
    /// Called once on the blocking pool, before accepting HTTP requests.
    pub(crate) fn new(mut store: S, config: Requests) -> Result<Self, S::Error> {
        let restored = store.recover()?;
        let now = Utc::now().timestamp();
        let mut history = History::new(&config.hosts);
        for (second, delta) in restored.buckets.range(now - SLOTS + 1..) {
            history.observe(*second, delta);
        }
        let accounting = Accounting {
            observation: None,
            head: restored.head,
            history,
            dirty: BTreeMap::new(),
            changed: false,
        };
        let (summary, _) = watch::channel(accounting.summary(now));
        let counters = Arc::new(Counters {
            hosts: config
                .hosts
                .into_iter()
                .map(|h| (h, AtomicU64::new(0)))
                .collect(),
            other: AtomicU64::new(0),
        });
        Ok(Self {
            counters,
            accounting,
            store,
            summary,
            interval: Duration::from_millis(config.save_interval_ms),
        })
    }

    pub(crate) fn enable_observation(&mut self, hosts: &[String]) {
        self.accounting.observation = Some(super::Observation::new(
            hosts,
            self.accounting.head.anchors.clone(),
        ));
        self.summary
            .send_replace(self.accounting.summary(Utc::now().timestamp()));
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<Arc<Summary>> {
        self.summary.subscribe()
    }

    /// Stop only after draining HTTP. One blocking commit can be outstanding,
    /// while newer seconds coalesce into a single bounded dirty map.
    pub(crate) async fn run(
        self,
        stop: CancellationToken,
        migration: impl Future<Output = Option<Totals>>,
        final_snapshot: bool,
    ) -> Result<Option<Arc<Summary>>, StatsError<S::Error>> {
        let Self {
            counters,
            summary,
            mut accounting,
            store,
            interval,
        } = self;
        let mut idle = Some(store);
        let mut writer = JoinSet::new();
        let mut due = false;
        let mut pending = accounting.head.origin == Origin::RedisPending;
        tokio::pin!(migration);
        let until_boundary =
            Duration::from_millis(1000 - Utc::now().timestamp_subsec_millis() as u64);
        let mut sample = time::interval_at(Instant::now() + until_boundary, Duration::from_secs(1));
        sample.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut save = timer(interval);
        loop {
            tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                result = &mut migration, if pending => {
                    pending = false;
                    if let Some(imported) = result {
                        accounting.imported(&imported).context(CapacitySnafu)?;
                        due = true;
                        summary.send_replace(accounting.summary(Utc::now().timestamp()));
                    } else {
                        tracing::warn!("legacy Redis history pending, retry on next start");
                    }
                }
                _ = sample.tick() => {
                    let second = Utc::now().timestamp();
                    accounting.tick(second,&counters,false).context(CapacitySnafu)?;
                    summary.send_replace(accounting.summary(second));
                }
                Some(result) = writer.join_next() => {
                    let (store, confirmation) = result.context(TaskSnafu)??;
                    idle = Some(store);
                    if let (Some(view), Some(written)) = (&mut accounting.observation, confirmation) {
                        view.confirm(accounting.head.origin, written);
                        summary.send_replace(accounting.summary(Utc::now().timestamp()));
                    }
                },
                _ = save.tick() => due = true,
            }
            if due && let Some(store) = idle.take() {
                due = false;
                if accounting.changed {
                    let (batch, confirmation) = accounting.batch().context(CapacitySnafu)?;
                    let cancel = stop.clone();
                    writer.spawn(async move {
                        persist(store, batch, cancel)
                            .await
                            .map(|store| (store, confirmation))
                    });
                } else {
                    idle = Some(store);
                }
            }
        }
        // An outbound snapshot needs a fresh cursor. Wait for a real tick:
        // rounding a partial second could manufacture an hourly anchor.
        let end = if final_snapshot {
            sample.tick().await;
            Utc::now().timestamp()
        } else {
            (Utc::now().timestamp_millis() + 999) / 1000
        };
        let observed = final_snapshot && end > accounting.head.last_second;
        accounting
            .tick(end, &counters, !observed)
            .context(CapacitySnafu)?;
        if let Some(result) = writer.join_next().await {
            idle = Some(result.context(TaskSnafu)??.0);
        }
        if accounting.changed {
            let store = idle.expect("writer returned after drain");
            let (batch, confirmation) = accounting.batch().context(CapacitySnafu)?;
            persist(store, batch, stop).await?;
            if observed
                && let (Some(view), Some(written)) = (&mut accounting.observation, confirmation)
            {
                view.confirm(accounting.head.origin, written);
                return Ok(Some(accounting.summary(end)));
            }
        }
        Ok(None)
    }
}

fn timer(period: Duration) -> time::Interval {
    let mut timer = time::interval_at(Instant::now() + period, period);
    timer.set_missed_tick_behavior(MissedTickBehavior::Skip);
    timer
}

async fn persist<S: StatsStore>(
    mut store: S,
    mut batch: Batch,
    stop: CancellationToken,
) -> Result<S, StatsError<S::Error>> {
    let mut verifying = false;
    let mut final_attempt = false;
    let mut failure = None;
    loop {
        let result;
        (store, batch, result) = tokio::task::spawn_blocking(move || {
            let result = if verifying {
                store.verify(&batch)
            } else {
                store.commit(&batch).map(|()| true)
            };
            let result = result.map_err(|source| StatsError::Storage {
                source,
                #[cfg(feature = "sentry")]
                stack: crate::reporting::Stack::if_enabled(),
            });
            (store, batch, result)
        })
        .await
        .context(TaskSnafu)?;
        match result {
            Ok(true) => return Ok(store),
            Ok(false) => {
                if final_attempt {
                    return Err(failure.expect("verify follows a failed commit"));
                }
                verifying = false;
                final_attempt = stop.is_cancelled();
                tokio::select! {
                    _ = stop.cancelled() => (),
                    _ = time::sleep(Duration::from_secs(1)) => (),
                }
            }
            Err(source) => {
                tracing::warn!(%source,"statistics write uncertain, checking durable checkpoint");
                if stop.is_cancelled() && verifying {
                    return Err(source);
                }
                if verifying {
                    tokio::select! {
                        _ = stop.cancelled() => (),
                        _ = time::sleep(Duration::from_secs(1)) => (),
                    }
                }
                failure = Some(source);
                verifying = true;
            }
        }
    }
}
