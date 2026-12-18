use std::future::Future;
use std::io;
use std::time::Duration;

use axum::Router;
use snafu::{ResultExt as _, Snafu};
use tokio::net::TcpListener;
use tokio::runtime::Builder;
use tokio::task::{JoinError, JoinSet};
use tokio::{signal, time};
use tokio_util::sync::CancellationToken;

use crate::config::{self, Config, ConfigError};
use crate::http;
use crate::logging::{self, LogError};
use crate::snapshot::{Reader, SyncError, SyncService};

/// Failure at the composition boundary. Display messages exclude configuration values.
#[derive(Debug, Snafu)]
pub enum Error {
    #[snafu(display("configuration: {source}"))]
    Configuration { source: ConfigError },
    #[snafu(display("logging: {source}"))]
    Logging { source: LogError },
    #[snafu(display("bundle: {source}"))]
    Bundle { source: SyncError },
    #[snafu(display("{operation} failed: {source}"))]
    Io {
        operation: &'static str,
        source: io::Error,
    },
    #[snafu(display("supervised task failed"))]
    Task { source: JoinError },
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
    let config = config::load().context(ConfigurationSnafu)?;
    let addresses = config.server.addresses().context(ConfigurationSnafu)?;
    let log_path = config
        .log_path
        .as_deref()
        .expect("configuration resolves a default log path");
    let _guard = logging::init(log_path, config.dev, config.json_logging).context(LoggingSnafu)?;
    if config.sentences.reload_jitter_ms.is_some_and(|ms| ms > 0) {
        tracing::warn!("sentences.reload_jitter_ms has no effect in a single process");
    }
    let mut runtime = Builder::new_multi_thread();
    if config.workers != 0 {
        runtime.worker_threads(usize::from(config.workers));
    }
    let result = runtime
        .enable_all()
        .build()
        .context(IoSnafu {
            operation: "create runtime",
        })
        .and_then(|runtime| {
            runtime.block_on(async {
                let app = App::bind(&config, addresses).await?;
                app.serve().await
            })
        });
    if let Err(error) = &result {
        tracing::error!(target: "hitokoto_api::fatal", code = error.code(), %error, "service stopped");
    }
    result
}

struct App {
    listeners: Vec<TcpListener>,
    router: Router,
    sync: SyncService,
    reader: Reader,
}

impl App {
    async fn bind(config: &Config, addresses: Vec<&str>) -> Result<Self, Error> {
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
        let router = http::router(
            reader.clone(),
            config.api_name.clone(),
            config.server.compress_body,
        );
        Ok(Self {
            listeners,
            router,
            sync,
            reader,
        })
    }

    async fn serve(self) -> Result<(), Error> {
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
        let mut background = JoinSet::new();
        background.spawn(self.sync.run(self.reader, stop.child_token()));
        tracing::info!(listeners = servers.len(), "HTTP ready");
        supervise(
            servers,
            background,
            stop,
            shutdown_signal(),
            Duration::from_secs(10),
        )
        .await
    }
}

fn listener_result(result: Result<io::Result<()>, JoinError>) -> Result<(), Error> {
    result.context(TaskSnafu)?.context(IoSnafu {
        operation: "serve HTTP",
    })
}

// The signal and failure paths always converge here, including task panics.
// Only HTTP has a drain deadline. A sync already committing must finish.
async fn supervise(
    mut servers: JoinSet<io::Result<()>>,
    mut background: JoinSet<Result<(), SyncError>>,
    stop: CancellationToken,
    signal: impl Future<Output = io::Result<()>>,
    deadline: Duration,
) -> Result<(), Error> {
    let mut first = tokio::select! {
        result = signal => result.context(IoSnafu { operation: "wait for shutdown" }).err(),
        Some(result) = background.join_next() => Some(result.context(TaskSnafu)
            .and_then(|result|result.context(BundleSnafu)).err().unwrap_or(Error::UnexpectedExit)),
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
    while let Some(result) = background.join_next().await {
        if let Err(error) = result
            .context(TaskSnafu)
            .and_then(|result| result.context(BundleSnafu))
        {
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
            stop.clone(),
            future::pending(),
            Duration::from_secs(2),
        )
        .await;
        assert!(matches!(result, Err(Error::Task { .. })));
        assert!(stop.is_cancelled());
    }
}
