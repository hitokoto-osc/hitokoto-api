use std::io;
use std::time::Duration;

use thiserror::Error;
use tokio::net::TcpListener;
use tokio::runtime::Builder;
use tokio::sync::watch;
use tokio::task::{JoinError, JoinSet};
use tokio::{signal, time};

use crate::config::{self, Config, ConfigError};
use crate::http;
use crate::snapshot::{self, LoadError};

/// Configuration, bundle validation or server failure.
#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Configuration(#[from] ConfigError),
    #[error(transparent)]
    Bundle(#[from] LoadError),
    #[error("server I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("server task failed: {0}")]
    Task(#[from] JoinError),
}

/// Read CLI arguments, YAML and dotted environment settings, then serve until shutdown.
///
/// Returns an error if the bundle is unusable, a listener cannot bind, or a server fails.
/// No listener accepts requests until all addresses are bound.
pub fn run() -> Result<(), Error> {
    let config = config::load()?;
    let mut runtime = Builder::new_multi_thread();
    if config.workers != 0 {
        runtime.worker_threads(usize::from(config.workers));
    }
    runtime.enable_all().build()?.block_on(serve(config))
}

async fn serve(config: Config) -> Result<(), Error> {
    let reader = snapshot::load(&config.sentences.local_dir, config.sentences.integrity).await?;
    let mut listeners = Vec::new();
    for host in config.server.addresses()? {
        listeners.push(TcpListener::bind((host, config.server.port)).await?);
    }
    let app = http::router(reader, config.api_name, config.server.compress_body);
    let (shutdown, _) = watch::channel(false);
    let mut servers = JoinSet::new();
    for listener in listeners {
        let app = app.clone();
        let mut receiver = shutdown.subscribe();
        servers.spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = receiver.changed().await;
                })
                .await
        });
    }
    tokio::select! {
        result = shutdown_signal() => result?,
        Some(server) = servers.join_next() => server??,
    }
    shutdown.send_replace(true);
    time::timeout(Duration::from_secs(10), async {
        while let Some(server) = servers.join_next().await {
            server??;
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(io::Error::other)?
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
