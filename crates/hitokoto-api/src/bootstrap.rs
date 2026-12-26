use std::future::Future;
use std::io;
use std::time::{Duration, Instant};

use axum::Router;
use snafu::{ResultExt as _, Snafu};
use tokio::net::TcpListener;
use tokio::runtime::Builder;
use tokio::task::{JoinError, JoinSet};
use tokio::{signal, time};
use tokio_util::sync::CancellationToken;

use crate::banner::Welcome;
use crate::config::{self, Config, ConfigError, Redis};
use crate::http::{
    self, Sampler,
    management::{
        Management,
        push::{Push, PushConfig},
    },
};
use crate::logging::{self, LogError};
use crate::requests::{Service, StatsError};
use crate::snapshot::{Reader, SyncError, SyncService};
use crate::storage::{self, Store, StoreError};

pub(crate) const CREATE_RUNTIME: &str = "create runtime";
pub(crate) const SERVE_HTTP: &str = "serve HTTP";
pub(crate) const WAIT_SHUTDOWN: &str = "wait for shutdown";

/// Failure at the composition boundary. Display messages exclude configuration values.
#[derive(Debug, Snafu)]
pub enum Error {
    #[snafu(display("configuration: {source}"))]
    Configuration { source: ConfigError },
    #[snafu(display("logging: {source}"))]
    Logging { source: LogError },
    #[snafu(display("statistics: {source}"))]
    Statistics {
        source: StoreError,
        #[cfg(feature = "sentry")]
        #[snafu(implicit)]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("statistics task: {source}"))]
    Writer {
        source: StatsError<StoreError>,
        #[cfg(feature = "sentry")]
        #[snafu(implicit)]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("bundle: {source}"))]
    Bundle {
        source: SyncError,
        #[cfg(feature = "sentry")]
        #[snafu(implicit)]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("{operation} failed: {source}"))]
    Io {
        operation: &'static str,
        source: io::Error,
        #[cfg(feature = "sentry")]
        #[snafu(implicit)]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("supervised task failed"))]
    Task {
        source: JoinError,
        #[cfg(feature = "sentry")]
        #[snafu(implicit)]
        stack: crate::reporting::Stack,
    },
    #[snafu(display("service stopped before shutdown"))]
    UnexpectedExit,
    #[snafu(display("HTTP shutdown exceeded its deadline"))]
    DrainTimeout,
}

impl Error {
    fn code(&self) -> &'static str {
        match self {
            Self::Configuration { .. } => "config",
            Self::Logging { .. } => "logging",
            Self::Statistics { .. } | Self::Writer { .. } => "statistics",
            Self::Bundle { .. } => "bundle",
            Self::Io { .. } => "io",
            Self::Task { .. } => "listener_task",
            Self::UnexpectedExit => "unexpected_exit",
            Self::DrainTimeout => "drain_timeout",
        }
    }
}

/// Load CLI, dotenv, environment and file settings and start the service.
///
/// Returns the first startup or runtime failure after shutting down the other
/// listeners. No listener accepts requests until all addresses are bound.
pub fn run() -> Result<(), Error> {
    let started = Instant::now();
    let start = chrono::Utc::now().timestamp();
    let env = config::ObservationEnv::capture();
    let push = PushConfig::capture();
    #[cfg(feature = "sentry")]
    let reporting = crate::reporting::Settings::capture();
    #[cfg(not(feature = "sentry"))]
    if !std::env::var("HITOKOTO_SENTRY__ENABLED").is_ok_and(|v| v == "false")
        && std::env::var_os("HITOKOTO_SENTRY__DSN").is_some_and(|dsn| !dsn.is_empty())
    {
        eprintln!("HITOKOTO_SENTRY__DSN ignored, Sentry unavailable in this build");
    }
    let config = config::load().context(ConfigurationSnafu)?;
    if let Some(command) = config.stats_command {
        return storage::maintenance(&config.data_dir, command)
            .context(StatisticsSnafu)
            .inspect_err(|error| eprintln!("{error}"));
    }
    let port = http::management::port(env.enabled.as_deref(), env.port.as_deref())
        .context(ConfigurationSnafu)?;
    let push = push.context(ConfigurationSnafu)?;
    let addresses = config.server.addresses().context(ConfigurationSnafu)?;
    let log_path = config
        .log_path
        .as_deref()
        .expect("configuration resolves a default log path");
    let guard =
        logging::init(log_path, config.dev, config.json_logging, &env).context(LoggingSnafu)?;
    if config.sentences.reload_jitter_ms.is_some_and(|ms| ms > 0) {
        tracing::warn!("sentences.reload_jitter_ms has no effect in a single process");
    }

    if std::env::var_os("HITOKOTO_NO_UPDATE_CHECK").is_some() {
        tracing::debug!("application update checks disabled");
    }
    #[cfg(feature = "sentry")]
    let _reporter = reporting.and_then(|settings| {
        let reporter = crate::reporting::Guard::start(settings);
        if reporter.is_none() {
            tracing::warn!("Sentry unavailable, continuing without reporting");
        }
        reporter
    });
    let mut runtime = Builder::new_multi_thread();
    if config.workers != 0 {
        runtime.worker_threads(usize::from(config.workers));
    }
    let result = runtime
        .enable_all()
        .build()
        .context(IoSnafu {
            operation: CREATE_RUNTIME,
        })
        .and_then(|runtime| {
            runtime.block_on(async {
                let app = App::bind(&config, addresses, port, push, start, &guard).await?;
                app.serve(&config, started).await
            })
        });
    if let Err(error) = &result {
        #[cfg(feature = "sentry")]
        crate::reporting::stopped(error);
        tracing::error!(target: "hitokoto_api::fatal", code = error.code(), %error, "service stopped");
    }
    result
}

struct App {
    listeners: Vec<TcpListener>,
    management: Option<(TcpListener, Management)>,
    push: Option<Push>,
    router: Router,
    sync: SyncService,
    reader: Reader,
    stats: Service<Store>,
    sampler: Sampler,
    redis: Redis,
}

impl App {
    async fn bind(
        config: &Config,
        addresses: Vec<&str>,
        port: Option<u16>,
        push: Option<PushConfig>,
        start: i64,
        _log: &logging::LogGuard,
    ) -> Result<Self, Error> {
        let private = if let Some(port) = port {
            Some(Management::bind(port).await.context(IoSnafu {
                operation: "bind loopback management listener",
            })?)
        } else {
            None
        };
        let (sync, reader) = SyncService::start(config.sentences.clone())
            .await
            .context(BundleSnafu)?;
        let mut listeners = Vec::new();
        for host in addresses {
            let listener = TcpListener::bind((host, config.server.port))
                .await
                .context(IoSnafu {
                    operation: "bind listener",
                })?;
            listeners.push(listener);
        }
        let dir = config.data_dir.clone();
        let requests = config.requests.clone();
        let redis_enabled = !config.redis.host.is_empty();
        let mut stats = tokio::task::spawn_blocking(move || {
            Service::new(Store::open(&dir, redis_enabled)?, requests)
        })
        .await
        .context(TaskSnafu)?
        .context(StatisticsSnafu)?;
        let sampler = Sampler::start(config.dev).await.context(TaskSnafu)?;
        if private.is_some() || push.is_some() {
            stats.enable_observation(&config.requests.hosts);
        }
        let status = http::StatusState::new(
            reader.clone(),
            &config.api_name,
            stats.subscribe(),
            sampler.subscribe(),
        );
        let management = private.map(|listener| (listener, Management::new(status.clone(), start)));
        let push = push.and_then(|config| Push::new(config, status.clone()));
        let router = http::router(
            status,
            config.server.compress_body,
            config.dev,
            http::Traffic {
                counters: stats.counters.clone(),
                metrics: management.as_ref().map(|(_, m)| m.metrics.clone()),
                #[cfg(feature = "otlp")]
                sample_rate: _log.sample_rate(),
            },
        );
        Ok(Self {
            listeners,
            management,
            push,
            router,
            sync,
            reader,
            stats,
            sampler,
            redis: config.redis.clone(),
        })
    }

    async fn serve(self, config: &Config, started: Instant) -> Result<(), Error> {
        let due = self.sync.first_due().context(BundleSnafu)?;
        let reader = self.reader.clone();
        let addresses = self
            .listeners
            .iter()
            .map(TcpListener::local_addr)
            .collect::<io::Result<Vec<_>>>()
            .unwrap_or_default();
        let stop = CancellationToken::new();
        let mut servers = JoinSet::new();
        for listener in self.listeners {
            let router = self.router.clone();
            let cancel = stop.child_token();
            servers.spawn(async move {
                axum::serve(listener, router)
                    .with_graceful_shutdown(cancel.cancelled_owned())
                    .await
            });
        }
        if let Some((listener, management)) = self.management {
            servers.spawn(management.serve(listener, stop.child_token()));
        }
        let mut background = JoinSet::new();
        let cancel = stop.child_token();
        background.spawn(async move {
            self.sync
                .run(self.reader, cancel, due)
                .await
                .context(BundleSnafu)
        });
        let cancel = stop.child_token();
        background.spawn(async move { self.sampler.run(cancel).await.context(TaskSnafu) });
        let stats_stop = CancellationToken::new();
        let cancel = stats_stop.child_token();
        let mut writers = JoinSet::new();
        let pushing = self
            .push
            .map(|push| tokio::spawn(push.run(stop.child_token())));
        writers.spawn(async move {
            let tail = self
                .stats
                .run(cancel, storage::legacy(self.redis), pushing.is_some())
                .await
                .context(WriterSnafu)?;
            if let Some(task) = pushing {
                match (task.await, tail) {
                    (Ok(mut push), Some(summary)) => push.finish(&summary).await,
                    _ => tracing::warn!("final snapshot unavailable"),
                }
            }
            Ok(())
        });
        let elapsed = started.elapsed();
        tracing::info!(listeners = servers.len(), "HTTP ready");
        let signal = async {
            let shutdown = shutdown_signal();
            tokio::pin!(shutdown);
            // Arm SIGINT/SIGTERM before any temporary terminal mode change.
            tokio::select! {
                biased;
                result=&mut shutdown=>return result,
                ()=std::future::ready(())=>{}
            }
            if tracing::enabled!(tracing::Level::INFO) {
                Welcome::show(config, &reader, addresses, due, elapsed);
            }
            shutdown.await
        };
        supervise(
            servers,
            background,
            (writers, stats_stop),
            stop,
            signal,
            Duration::from_secs(10),
        )
        .await
    }
}

fn listener_result(result: Result<io::Result<()>, JoinError>) -> Result<(), Error> {
    result.context(TaskSnafu)?.context(IoSnafu {
        operation: SERVE_HTTP,
    })
}

// The signal and failure paths always converge here, including task panics.
// Only HTTP has a drain deadline. A sync already committing must finish.
async fn supervise(
    mut servers: JoinSet<io::Result<()>>,
    mut background: JoinSet<Result<(), Error>>,
    (mut writers, stats_stop): (JoinSet<Result<(), Error>>, CancellationToken),
    stop: CancellationToken,
    signal: impl Future<Output = io::Result<()>>,
    deadline: Duration,
) -> Result<(), Error> {
    let mut first = tokio::select! {
        result = signal => result.context(IoSnafu { operation: WAIT_SHUTDOWN }).err(),
        Some(result) = background.join_next() => Some(result.context(TaskSnafu)
            .and_then(|result|result).err().unwrap_or(Error::UnexpectedExit)),
        Some(result) = writers.join_next() => Some(result.context(TaskSnafu).and_then(|result|result).err().unwrap_or(Error::UnexpectedExit)),
        Some(result) = servers.join_next() => Some(listener_result(result).err().unwrap_or(Error::UnexpectedExit)),
    };
    stop.cancel();
    let drain = async {
        while let Some(result) = servers.join_next().await {
            if let Err(error) = listener_result(result) {
                first.get_or_insert(error);
            }
        }
    };
    if time::timeout(deadline, drain).await.is_err() {
        first.get_or_insert(Error::DrainTimeout);
        servers.shutdown().await;
    }
    stats_stop.cancel();
    while let Some(result) = writers.join_next().await {
        if let Err(error) = result.context(TaskSnafu).and_then(|result| result) {
            first.get_or_insert(error);
        }
    }
    while let Some(result) = background.join_next().await {
        if let Err(error) = result.context(TaskSnafu).and_then(|result| result) {
            first.get_or_insert(error);
        }
    }
    first.map_or(Ok(()), Err)
}

async fn shutdown_signal() -> io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{self, SignalKind};
        let mut terminate = unix::signal(SignalKind::terminate())?;
        tokio::select! {
            result = signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    signal::ctrl_c().await
}

#[cfg(test)]
mod tests {
    use std::future;
    use std::time::Duration;

    use tokio::sync::oneshot;
    use tokio::task::JoinSet;
    use tokio_util::sync::CancellationToken;

    use super::Error;

    #[tokio::test]
    async fn unexpected_exit_still_drains_peers_and_preserves_first_error() {
        let stop = CancellationToken::new();
        let peer = stop.child_token();
        let (tx, rx) = oneshot::channel();
        let mut tasks = JoinSet::new();
        tasks.spawn(async { Ok(()) });
        tasks.spawn(async move {
            peer.cancelled().await;
            tx.send(()).expect("supervisor still waiting");
            Err(std::io::Error::other("secondary failure"))
        });
        let result = super::supervise(
            tasks,
            JoinSet::new(),
            (JoinSet::new(), CancellationToken::new()),
            stop,
            future::pending(),
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(result, Err(Error::UnexpectedExit)));
        rx.await.expect("peer stopped");
    }

    #[tokio::test]
    async fn signal_aborts_a_listener_that_never_drains() {
        let stop = CancellationToken::new();
        let mut tasks = JoinSet::new();
        tasks.spawn(future::pending());
        let result = super::supervise(
            tasks,
            JoinSet::new(),
            (JoinSet::new(), CancellationToken::new()),
            stop.clone(),
            future::ready(Ok(())),
            Duration::ZERO,
        )
        .await;
        assert!(matches!(result, Err(Error::DrainTimeout)));
        assert!(stop.is_cancelled());
    }

    #[tokio::test]
    async fn panic_is_observed_and_cancels_listeners() {
        let stop = CancellationToken::new();
        let mut tasks = JoinSet::new();
        tasks.spawn(async { panic!("simulated task failure") });
        let result = super::supervise(
            tasks,
            JoinSet::new(),
            (JoinSet::new(), CancellationToken::new()),
            stop.clone(),
            future::pending(),
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(result, Err(Error::Task { .. })));
        assert!(stop.is_cancelled());
    }
}
