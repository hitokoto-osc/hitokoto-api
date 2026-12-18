use std::io;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio::time;
use tokio_util::sync::CancellationToken;

use super::Service;
use crate::config::Requests;
use crate::requests::{Batch, Checkpoint, Origin, Recovery, StatsStore, Totals};

#[derive(Default)]
struct FakeStore {
    pause: Option<oneshot::Receiver<()>>,
    sent: Option<mpsc::UnboundedSender<Batch>>,
    attempts: Vec<(u64, u64)>,
    checks: usize,
    lose_ack: bool,
    full: bool,
}

impl StatsStore for FakeStore {
    type Error = io::Error;

    fn recover(&mut self) -> io::Result<Recovery> {
        Ok(Recovery {
            head: Checkpoint {
                instance_id: "test".into(),
                generation: 1,
                sequence: 0,
                origin: Origin::Local,
                totals: Totals::default(),
                last_second: 0,
            },
            buckets: Default::default(),
        })
    }

    fn commit(&mut self, batch: &Batch) -> io::Result<()> {
        self.attempts
            .push((batch.head.sequence, batch.head.totals.all));
        if let Some(tx) = &self.sent {
            assert!(tx.send(batch.clone()).is_ok());
        }
        if let Some(rx) = self.pause.take() {
            rx.blocking_recv().unwrap();
        }
        if self.lose_ack || (self.full && self.checks == 0) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        Ok(())
    }

    fn verify(&mut self, _: &Batch) -> io::Result<bool> {
        self.checks += 1;
        Ok(self.lose_ack)
    }
}

#[tokio::test]
async fn verify_before_retry_including_shutdown() {
    for lose_ack in [true, false] {
        let store = FakeStore {
            lose_ack,
            full: true,
            ..FakeStore::default()
        };
        let mut service = Service::new(store, Requests::default()).unwrap();
        assert_eq!(service.interval, Duration::from_secs(10));
        service.counters.counter(None).store(3, Ordering::Relaxed);
        service
            .accounting
            .tick(1, &service.counters, false)
            .unwrap();
        let batch = service.accounting.batch().unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        let store = super::persist(service.store, batch, stop).await.unwrap();
        assert_eq!(store.checks, 1);
        assert_eq!(store.attempts, vec![(1, 3); if lose_ack { 1 } else { 2 }]);
    }
}

#[test]
fn rollback_defers_attribution_and_never_rewrites_old_seconds() {
    let mut service = Service::new(FakeStore::default(), Requests::default()).unwrap();
    let counters = &service.counters;
    let accounting = &mut service.accounting;
    accounting.tick(100, counters, false).unwrap();
    counters.counter(None).store(4, Ordering::Relaxed);
    accounting.tick(90, counters, false).unwrap();
    accounting.tick(100, counters, false).unwrap();
    accounting.tick(105, counters, false).unwrap();
    assert_eq!(accounting.dirty[&100].all, 0);
    assert_eq!(accounting.dirty[&105].all, 4);
    assert_eq!(accounting.dirty.len(), 2);
    counters.counter(None).store(2, Ordering::Relaxed);
    accounting.tick(90, counters, true).unwrap();
    assert_eq!(accounting.head.totals.all, 6);
    assert_eq!(accounting.dirty.len(), 2);
}

#[tokio::test]
async fn slow_commit_keeps_sampling_and_coalesces_before_final_flush() {
    let (tx, mut rx) = mpsc::unbounded_channel();
    let (resume, pause) = oneshot::channel();
    let store = FakeStore {
        sent: Some(tx),
        pause: Some(pause),
        ..FakeStore::default()
    };
    let config = Requests {
        save_interval_ms: 20,
        ..Requests::default()
    };
    let service = Service::new(store, config).unwrap();
    let mut summaries = service.subscribe();
    let counters = service.counters.clone();
    counters.counter(None).store(3, Ordering::Relaxed);
    let stop = CancellationToken::new();
    let task = tokio::spawn(service.run(stop.clone(), std::future::pending()));
    time::timeout(Duration::from_secs(10), async {
        let first = rx.recv().await.unwrap();
        assert_eq!(first.head.totals.all, 3);
        for n in [4, 5] {
            counters.counter(None).fetch_add(1, Ordering::Relaxed);
            summaries
                .wait_for(|s| s.render(false)["all"]["total"] == n)
                .await
                .unwrap();
        }
        assert!(rx.try_recv().is_err());
        counters.counter(None).fetch_add(1, Ordering::Relaxed);
        stop.cancel();
        tokio::task::yield_now().await;
        resume.send(()).unwrap();
        task.await.unwrap().unwrap();
        let last = rx.recv().await.unwrap();
        assert_eq!(last.head.sequence, 2);
        assert_eq!(last.head.totals.all, 6);
        assert!(last.buckets.len() >= 2);
        assert!(rx.recv().await.is_none());
    })
    .await
    .unwrap();
}
