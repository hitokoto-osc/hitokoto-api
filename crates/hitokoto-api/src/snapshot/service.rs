//! Startup recovery and the single owner of scheduled updates.

use std::sync::Arc;
use std::time::Duration;

use backon::{ExponentialBuilder, Retryable as _};
use chrono::{DateTime, Utc};
use chrono_tz::{Asia::Shanghai, Tz};
use croner::Cron;
use croner::parser::{CronParser, Seconds};
use hitokoto_bundle_parser::source::FsSource;
use snafu::{ResultExt as _, ensure};
use tokio::time;
use tokio_util::sync::CancellationToken;

use super::disk::{self, Revision};
use super::error::{CronSnafu, ScheduleSnafu};
use super::mirror::{self, Origin, StagedBundle};
use super::{Reader, SyncError};
use crate::config::Sentences;
use crate::index::IndexedSentences;

pub(crate) struct SyncService {
    config: Sentences,
    origin: Origin,
    cron: Cron,
    _writer: std::fs::File,
}

fn next(cron: &Cron, now: DateTime<Tz>) -> Result<DateTime<Tz>, SyncError> {
    cron.find_next_occurrence(&now, false).context(CronSnafu)
}

fn startup_backoff(attempts: u32) -> ExponentialBuilder {
    // Config validation guarantees at least one attempt. Backon counts
    // additional attempts, whereas startup_retries includes the first.
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(1))
        .with_factor(2.0)
        .with_max_delay(Duration::from_secs(32))
        .with_max_times((attempts - 1) as usize)
}

impl SyncService {
    fn new(config: Sentences) -> Result<Self, SyncError> {
        ensure!(
            config.sync_cron.split_whitespace().count() == 6,
            ScheduleSnafu
        );
        let cron = CronParser::builder()
            .seconds(Seconds::Required)
            .build()
            .parse(&config.sync_cron)
            .context(CronSnafu)?;
        next(&cron, Utc::now().with_timezone(&Shanghai))?;
        let origin = Origin::new(&config)?;
        let writer = disk::lock(&config.root)?;
        Ok(Self {
            _writer: writer,
            config,
            origin,
            cron,
        })
    }

    pub(crate) async fn start(config: Sentences) -> Result<(Self, Reader), SyncError> {
        let service = Self::new(config)?;
        let (local, floor) = disk::recover(&service.config).await?;
        let index = match local {
            Some(index) => {
                disk::cleanup(&service.config, Revision::from_meta(&index.meta)?).await;
                index
            }
            None => {
                let mut attempt = 1u32;
                (|| service.bootstrap(floor.as_ref()))
                    .retry(startup_backoff(service.config.startup_retries))
                    .notify(|error, delay| {
                        tracing::warn!(
                            attempt,
                            code = error.code(),
                            retry_in_secs = delay.as_secs(),
                            "initial sentence sync failed"
                        );
                        attempt += 1;
                    })
                    .await?
            }
        };
        tracing::info!(
            total = index.total,
            version = %index.meta.bundle_version,
            integrity = ?index.meta.integrity,
            "sentence snapshot ready"
        );
        Ok((service, Reader::new(index)))
    }

    async fn bootstrap(
        &self,
        floor: Option<&Revision>,
    ) -> Result<Arc<IndexedSentences>, SyncError> {
        let stage = self
            .update_if_changed(floor, false)
            .await?
            .ok_or(SyncError::Downgrade)?;
        disk::commit(&self.config, stage, None).await
    }

    /// None is a healthy no-op. When no release can be read, the pointer
    /// supplies only a lower bound, so a same-version repair remains possible.
    async fn update_if_changed(
        &self,
        floor: Option<&Revision>,
        healthy: bool,
    ) -> Result<Option<StagedBundle>, SyncError> {
        match &self.origin {
            Origin::Local(path) => {
                mirror::stage(
                    &FsSource::new(path),
                    Some(path),
                    &self.config,
                    floor,
                    healthy,
                )
                .await
            }
            Origin::Remote(source) => {
                mirror::stage(source, None, &self.config, floor, healthy).await
            }
        }
    }

    async fn refresh(&self, reader: &Reader, stop: &CancellationToken) -> Result<(), SyncError> {
        let current = reader.read(|index| Revision::from_meta(&index.meta))?;
        let candidate = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            result = self.update_if_changed(Some(&current), true) => result?,
        };
        if let Some(stage) = candidate {
            let index = disk::commit(&self.config, stage, Some(reader.clone())).await?;
            tracing::info!(
                old = %current.bundle_version,
                new = %index.meta.bundle_version,
                total = index.total,
                "published sentence snapshot"
            );
        } else {
            // Retry deferred directory sync and retention even on an unchanged release.
            disk::cleanup(&self.config, current).await;
        }
        Ok(())
    }

    pub(crate) fn first_due(&self) -> Result<DateTime<Tz>, SyncError> {
        next(&self.cron, Utc::now().with_timezone(&Shanghai))
    }

    /// Only one update runs at a time. Compute one wakeup before starting it:
    /// all ticks missed during a slow update cause a single immediate recheck.
    pub(crate) async fn run(
        self,
        reader: Reader,
        stop: CancellationToken,
        mut due: DateTime<Tz>,
    ) -> Result<(), SyncError> {
        let now = || Utc::now().with_timezone(&Shanghai);
        loop {
            let delay = (due - now()).to_std().unwrap_or_default();
            tokio::select! {
                biased;
                _ = stop.cancelled() => return Ok(()),
                _ = time::sleep(delay) => {}
            }
            due = next(&self.cron, now())?;
            let start = time::Instant::now();
            if let Err(e) = self.refresh(&reader, &stop).await {
                if matches!(e, SyncError::Task { .. }) {
                    return Err(e);
                }
                tracing::warn!(
                    code = e.code(),
                    error = %e,
                    elapsed_ms = start.elapsed().as_millis() as u64,
                    "sync failed, keeping current release"
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
