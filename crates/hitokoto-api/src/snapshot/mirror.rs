//! Keep one client per source. The manifest fixes both the version and the
//! paths used for every record, even when the upstream changes mid-download.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt as _;
use hitokoto_bundle_parser::source::{HttpOptions, HttpSource, Location, Source};
use hitokoto_bundle_parser::{Bundle, OpenOptions};
use hitokoto_bundle_schema::v1::VersionData;
use reqwest::Url;
use snafu::{ResultExt as _, ensure};
use tempfile::TempDir;
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt as _;
use tokio::time;

use super::SyncError;
use super::disk::Revision;
use super::error::{BundleSnafu, IdentitySnafu, IoSnafu, JsonSnafu, SourceSnafu, TooLargeSnafu};
use crate::config::Sentences;
use crate::index::IndexedSentences;
use crate::sentence_bundle::{self, SentenceBundle};

pub(super) struct StagedBundle {
    pub(super) directory: TempDir,
    pub(super) index: Arc<IndexedSentences>,
    pub(super) manifest: VersionData,
}

pub(super) enum Origin {
    Local(PathBuf),
    Remote(HttpSource),
}

impl Origin {
    pub(super) fn new(config: &Sentences) -> Result<Self, SyncError> {
        if !config.local_dir.as_os_str().is_empty() {
            return Ok(Self::Local(config.local_dir.clone()));
        }
        let index = Url::parse(&config.index_url).map_err(|_| SyncError::Url)?;
        let base = (!config.files_url.is_empty()).then(|| config.files_url.clone());
        let source =
            HttpSource::try_new(index, base, HttpOptions::default()).context(SourceSnafu {
                stage: "client initialization",
            })?;
        Ok(Self::Remote(source))
    }
}

pub(super) async fn stage<S: Source + Clone>(
    source: &S,
    local: Option<&Path>,
    config: &Sentences,
    floor: Option<&Revision>,
    healthy: bool,
) -> Result<Option<StagedBundle>, SyncError> {
    let deadline = Duration::from_millis(config.timeout_ms.into());
    if let Some(root) = local {
        sentence_bundle::check_file(root, "version.json")
            .await
            .context(BundleSnafu)?;
    }
    let bundle = time::timeout(
        deadline,
        Bundle::open(source.clone(), OpenOptions::default()),
    )
    .await
    .map_err(|_| SyncError::Timeout)?
    .context(SourceSnafu { stage: "manifest" })?;
    let version = bundle.version();
    let revision = Revision::new(&version.bundle_version, version.updated_at)?;
    if let Some(floor) = floor {
        match revision.compare(floor) {
            Ordering::Less if !healthy => return Err(SyncError::Downgrade),
            Ordering::Less => {
                tracing::warn!(offered = %revision.bundle_version, "ignored older sentence release");
                return Ok(None);
            }
            Ordering::Equal if healthy => return Ok(None),
            _ => {}
        }
    }
    sentence_bundle::integrity(version, config.integrity).context(BundleSnafu)?;
    let paths = sentence_bundle::paths(version).context(BundleSnafu)?;
    let directory = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&config.root)
        .context(IoSnafu {
            operation: "create staging directory",
        })?;
    let bytes = serde_json::to_vec(version).context(JsonSnafu)?;
    let io = IoSnafu {
        operation: "write staged manifest",
    };
    let mut file = File::create_new(directory.path().join("version.json"))
        .await
        .context(io)?;
    file.write_all(&bytes).await.context(io)?;
    file.flush().await.context(io)?;
    file.sync_all().await.context(io)?;
    drop(file);
    for path in paths {
        if let Some(root) = local {
            sentence_bundle::check_file(root, path.as_relative())
                .await
                .context(BundleSnafu)?;
        }
        let target = directory.path().join(path.as_relative());
        let location = Location::Record {
            path,
            bundle_version: &version.bundle_version,
        };
        time::timeout(
            deadline,
            copy(source, location, &target, config.max_file_bytes),
        )
        .await
        .map_err(|_| SyncError::Timeout)??;
    }
    // Trust only the local re-read, including every stream's final digest.
    let index = SentenceBundle::open(directory.path(), config.integrity)
        .await
        .context(BundleSnafu)?
        .into_index()
        .await
        .context(BundleSnafu)?;
    ensure!(
        index.meta.bundle_version == version.bundle_version
            && index.meta.updated_at == version.updated_at,
        IdentitySnafu
    );
    Ok(Some(StagedBundle {
        directory,
        index: Arc::new(index),
        manifest: version.clone(),
    }))
}

async fn copy<S: Source>(
    source: &S,
    location: Location<'_>,
    target: &Path,
    limit: u64,
) -> Result<(), SyncError> {
    let mut body = source
        .open(location, 16 * 1024)
        .await
        .context(SourceSnafu {
            stage: "open record",
        })?;
    let io = IoSnafu {
        operation: "mirror record",
    };
    let parent = target.parent().ok_or(SyncError::Identity)?;
    fs::create_dir_all(parent).await.context(io)?;
    let mut output = File::create_new(target).await.context(io)?;
    let mut remaining = limit;
    while let Some(chunk) = body.next().await {
        let bytes = chunk.context(SourceSnafu {
            stage: "read record",
        })?;
        ensure!(bytes.len() as u64 <= remaining, TooLargeSnafu);
        remaining -= bytes.len() as u64;
        output.write_all(&bytes).await.context(io)?;
    }
    output.flush().await.context(io)?;
    output.sync_all().await.context(io)?;
    Ok(())
}
