//! Only the worker touches the SDK and blocking HTTP client.
use std::cell::Cell;
use std::panic;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use super::event::{Kind, Report};
use super::settings::Settings;
use super::stack::Stack;
use super::transport::Reporter;

const START_TIMEOUT: Duration = Duration::from_secs(2);
// Leave 50 ms of the two-second shutdown budget for scheduling and teardown.
const CLOSE_BUDGET: Duration = Duration::from_millis(1_950);
const NORMAL: usize = 128;
const RESERVED: usize = 8;
static INGRESS: OnceLock<Ingress> = OnceLock::new();
thread_local! {
    static SUPPRESS: Cell<bool> = const {Cell::new(false)};
}

#[derive(Default)]
pub(super) struct Control {
    active: AtomicBool,
    deadline: OnceLock<Instant>,
    sampled: AtomicU64,
    full: AtomicU64,
    limited: AtomicU64,
    failed: AtomicU64,
    expired: AtomicU64,
}

impl Control {
    pub(super) fn remaining(&self) -> Duration {
        self.deadline.get().map_or(CLOSE_BUDGET, |d| {
            d.saturating_duration_since(Instant::now())
        })
    }
    pub(super) fn sampled(&self) {
        self.sampled.fetch_add(1, Ordering::Relaxed);
    }
    pub(super) fn limited(&self) {
        self.limited.fetch_add(1, Ordering::Relaxed);
    }
    pub(super) fn failed(&self) {
        self.failed.fetch_add(1, Ordering::Relaxed);
    }
    pub(super) fn expired(&self) {
        self.expired.fetch_add(1, Ordering::Relaxed);
    }

    fn summary(&self) {
        let counts = [
            &self.sampled,
            &self.full,
            &self.limited,
            &self.failed,
            &self.expired,
        ]
        .map(|v| v.swap(0, Ordering::Relaxed));
        if counts != [0; 5] {
            let [sampled, full, limited, failed, expired] = counts;
            tracing::warn!(
                sampled,
                full,
                limited,
                failed,
                expired,
                "Sentry reports dropped"
            );
        }
    }
}

struct Ingress {
    normal: SyncSender<Report>,
    severe: SyncSender<Report>,
    control: Arc<Control>,
    worker: Thread,
}

struct Inbox {
    normal: Receiver<Report>,
    severe: Receiver<Report>,
}

impl Inbox {
    fn next(&self) -> Option<Report> {
        self.severe
            .try_recv()
            .or_else(|_| self.normal.try_recv())
            .ok()
    }

    fn run(self, reporter: Reporter, control: &Control) {
        let mut summary = Instant::now();
        loop {
            if summary.elapsed() >= Duration::from_secs(60) {
                control.summary();
                summary = Instant::now();
            }
            let closing = control.deadline.get().is_some();
            if closing && control.remaining().is_zero() {
                while self.next().is_some() {
                    control.expired();
                }
                break;
            }
            if let Some(report) = self.next() {
                reporter.capture(report);
            } else if closing {
                break;
            } else {
                thread::park_timeout(Duration::from_secs(1));
            }
        }
        reporter.finish();
        control.summary();
    }
}

impl Ingress {
    fn offer(&self, report: Report) {
        if !self.control.active.load(Ordering::Acquire) {
            return;
        }
        let queue = if report.kind.severe() {
            &self.severe
        } else {
            &self.normal
        };
        if queue.try_send(report).is_ok() {
            self.worker.unpark();
        } else {
            self.control.full.fetch_add(1, Ordering::Relaxed);
        }
    }
}

pub(crate) fn enabled() -> bool {
    INGRESS
        .get()
        .is_some_and(|i| i.control.active.load(Ordering::Acquire))
}

pub(super) fn offer(report: Report) {
    if let Some(ingress) = INGRESS.get() {
        ingress.offer(report)
    }
}

fn install_hook() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if enabled()
            && SUPPRESS
                .try_with(|flag| !flag.replace(true))
                .unwrap_or(false)
        {
            let mut stack = Stack::current();
            let (site, origin) = stack.panic(info.location());
            offer(Report::new(Kind::Panic(site), stack, origin));
            let _ = SUPPRESS.try_with(|flag| flag.set(false));
        }
        previous(info);
    }));
}

pub(crate) struct Guard {
    control: Arc<Control>,
    worker: Thread,
    done: Receiver<()>,
}

impl Guard {
    pub(crate) fn start(settings: Settings) -> Option<Self> {
        let (normal, normal_rx) = mpsc::sync_channel(NORMAL);
        let (severe, severe_rx) = mpsc::sync_channel(RESERVED);
        let inbox = Inbox {
            normal: normal_rx,
            severe: severe_rx,
        };
        let (ready_tx, ready) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let control = Arc::new(Control::default());
        let state = Arc::clone(&control);
        let handle = thread::Builder::new()
            .name("error-reporter".into())
            .spawn(move || {
                SUPPRESS.with(|flag| flag.set(true));
                let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
                    let Some(reporter) = Reporter::new(settings, state.clone()) else {
                        return;
                    };
                    if ready_tx.send(()).is_ok() {
                        inbox.run(reporter, &state);
                    }
                }));
                state.active.store(false, Ordering::Release);
                if result.is_err() {
                    tracing::warn!("Sentry worker stopped");
                }
                let _ = finished.send(());
            })
            .ok()?;
        let worker = handle.thread().clone();
        let guard = Self {
            control: control.clone(),
            worker: worker.clone(),
            done,
        };
        ready.recv_timeout(START_TIMEOUT).ok()?;
        INGRESS
            .set(Ingress {
                normal,
                severe,
                control: control.clone(),
                worker,
            })
            .ok()?;
        install_hook();
        control.active.store(true, Ordering::Release);
        Some(guard)
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let deadline = Instant::now() + CLOSE_BUDGET;
        self.control.active.store(false, Ordering::Release);
        let _ = self.control.deadline.set(deadline);
        self.worker.unpark();
        // Never join here. Even HTTP client teardown can exceed its own timeout.
        if self.done.recv_timeout(self.control.remaining()).is_err() {
            tracing::warn!("Sentry shutdown deadline reached, abandoning outstanding reports");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Control, Guard, Inbox, Ingress, NORMAL, RESERVED};
    use crate::reporting::event::{Kind, PanicSite, Report};
    use crate::reporting::stack::Stack;
    use std::sync::{Arc, atomic::Ordering, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn full_queues_never_consume_severe_reservations_or_block_shutdown() {
        let control = Arc::new(Control::default());
        control.active.store(true, Ordering::Release);
        let (normal, normal_rx) = mpsc::sync_channel(NORMAL);
        let (severe, severe_rx) = mpsc::sync_channel(RESERVED);
        let inbox = Inbox {
            normal: normal_rx,
            severe: severe_rx,
        };
        let ingress = Ingress {
            normal,
            severe,
            control: control.clone(),
            worker: thread::current(),
        };
        let route = crate::http::Route::from_request(&axum::extract::Request::new(
            axum::body::Body::empty(),
        ));
        for _ in 0..=NORMAL {
            ingress.offer(Report::new(
                Kind::Serialization(route),
                Stack::default(),
                true,
            ));
        }
        for _ in 0..=RESERVED {
            ingress.offer(Report::new(
                Kind::Panic(PanicSite::Unknown),
                Stack::default(),
                false,
            ));
        }
        assert_eq!(control.full.load(Ordering::Relaxed), 2);
        for _ in 0..RESERVED {
            assert!(inbox.next().unwrap().kind.severe());
        }
        for _ in 0..NORMAL {
            assert!(!inbox.next().unwrap().kind.severe());
        }
        assert!(inbox.next().is_none());
        let (_stalled, done) = mpsc::channel();
        let guard = Guard {
            control: control.clone(),
            worker: thread::current(),
            done,
        };
        let start = Instant::now();
        drop(guard);
        // Leave scheduling tolerance for a loaded CI worker.
        assert!(start.elapsed() < Duration::from_millis(2300));
        assert!(control.remaining().is_zero());
        assert!(!control.active.load(Ordering::Acquire));
    }
}
