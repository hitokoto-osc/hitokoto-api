//! Own the non-blocking writer until all server tasks and the runtime have stopped.

use std::io::{self, IsTerminal};
use std::path::Path;

use rolling_file::{BasicRollingFileAppender, RollingConditionBasic};
use snafu::{ResultExt as _, Snafu};
use tracing_appender::non_blocking::{ErrorCounter, NonBlockingBuilder, WorkerGuard};
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::{Layer as _, SubscriberExt as _};
use tracing_subscriber::util::{SubscriberInitExt as _, TryInitError};
use tracing_subscriber::{EnvFilter, fmt};

use crate::directory;

#[derive(Debug, Snafu)]
pub enum LogError {
    #[snafu(display("cannot open the rotating error log"))]
    Open { source: io::Error },
    #[snafu(display("cannot install tracing subscriber"))]
    Subscriber { source: TryInitError },
}

pub(crate) struct LogGuard {
    #[cfg(feature = "otlp")]
    traces: Option<crate::http::telemetry::Traces>,
    dropped: ErrorCounter,
    _worker: WorkerGuard,
}

#[cfg(feature = "otlp")]
impl LogGuard {
    pub(crate) fn sample_rate(&self) -> f64 {
        self.traces.as_ref().map_or(0., |t| t.rate)
    }
}
impl Drop for LogGuard {
    fn drop(&mut self) {
        let dropped = self.dropped.dropped_lines();
        if dropped != 0 {
            eprintln!("dropped {dropped} lines from the error log queue");
        }
    }
}

fn writer(path: &Path, max_bytes: u64) -> io::Result<BasicRollingFileAppender> {
    if let Some(dir) = path.parent() {
        directory::create_all(dir)?;
    }
    BasicRollingFileAppender::new(path, RollingConditionBasic::new().max_size(max_bytes), 9)
}

/// Install once after configuration. Early failures still go to stderr.
pub(crate) fn init(
    path: &Path,
    dev: bool,
    json: bool,
    env: &crate::config::ObservationEnv,
) -> Result<LogGuard, LogError> {
    let file = writer(path, 5 * 1024 * 1024).context(OpenSnafu)?;
    let (sink, worker) = NonBlockingBuilder::default()
        .buffered_lines_limit(4096)
        .lossy(true)
        .finish(file);
    let dropped = sink.error_counter();
    let file_layer = fmt::layer()
        .json()
        .with_ansi(false)
        .with_writer(sink)
        .with_filter(LevelFilter::ERROR);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::new(if dev {
            "warn,hitokoto_api=debug"
        } else {
            "warn,hitokoto_api=info"
        })
    });
    // Keep fatal diagnostics synchronous even with a quiet RUST_LOG.
    let filter = filter.add_directive(
        "hitokoto_api::fatal=error"
            .parse()
            .expect("static directive"),
    );
    let registry = tracing_subscriber::registry().with(file_layer);
    #[cfg(not(feature = "otlp"))]
    if env.sample_rate().is_some() {
        eprintln!("OTLP tracing unavailable in this build; enable the otlp feature");
    }
    #[cfg(feature = "otlp")]
    let traces = env
        .sample_rate()
        .and_then(crate::http::telemetry::Traces::start);
    #[cfg(feature = "otlp")]
    let registry = registry.with(traces.as_ref().map(|t| t.layer()));
    let console = fmt::layer().with_writer(io::stderr);
    if json {
        registry
            .with(console.json().with_ansi(false).with_filter(filter))
            .try_init()
    } else {
        registry
            .with(
                console
                    .compact()
                    .with_ansi(io::stderr().is_terminal())
                    .with_filter(filter),
            )
            .try_init()
    }
    .context(SubscriberSnafu)?;
    Ok(LogGuard {
        #[cfg(feature = "otlp")]
        traces,
        dropped,
        _worker: worker,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    #[test]
    fn rotation_keeps_the_current_file_and_nine_backups() {
        let dir = tempfile::tempdir().expect("test directory");
        let path = dir.path().join("error.log");
        let mut log = super::writer(&path, 10).expect("writer");
        for _ in 0..22 {
            writeln!(log, "test message").expect("log record");
        }
        drop(log);
        assert!(path.exists());
        assert_eq!(dir.path().read_dir().expect("logs").count(), 10);
    }
}
