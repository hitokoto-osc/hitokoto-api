//! v2-compatible directory layout and atomic pointer replacement.
//! One process owns the data root. Never derive a filesystem path from an
//! unverified pointer string, and never prune on a failed scan or commit.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use backon::{BlockingRetryable as _, Retryable as _};
use chrono::{SecondsFormat, Utc};
use semver::Version;
use serde::{Deserialize, Serialize};
use snafu::{ResultExt as _, ensure};
use tempfile::NamedTempFile;

use super::error::{BundleSnafu, IdentitySnafu, IoSnafu, JsonSnafu, TaskSnafu, VersionSnafu};
use super::mirror::StagedBundle;
use super::{Reader, SyncError};
use crate::config::Sentences;
use crate::directory;
use crate::index::{IndexedSentences, Integrity, Metadata};
use crate::sentence_bundle::{self, SentenceBundle};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(super) struct Revision {
    pub(super) bundle_version: Version,
    pub(super) updated_at: i64,
}

impl Revision {
    pub(super) fn new(version: &str, updated_at: i64) -> Result<Self, SyncError> {
        let bundle_version = Version::parse(version).context(VersionSnafu)?;
        Ok(Self {
            bundle_version,
            updated_at,
        })
    }

    pub(super) fn from_meta(meta: &Metadata) -> Result<Self, SyncError> {
        Self::new(&meta.bundle_version, meta.updated_at)
    }

    pub(super) fn compare(&self, other: &Self) -> Ordering {
        self.bundle_version
            .cmp_precedence(&other.bundle_version)
            .then_with(|| self.updated_at.cmp(&other.updated_at))
    }

    fn dir(&self) -> String {
        format!("snapshots/{}-{}", self.bundle_version, self.updated_at)
    }
}

#[derive(Deserialize, Serialize)]
struct Pointer {
    dir: String,
    #[serde(flatten)]
    revision: Revision,
    protocol_version: Option<String>,
    integrity: Option<Integrity>,
    committed_at: Option<String>,
}

impl Pointer {
    fn new(meta: &Metadata) -> Result<Self, SyncError> {
        let revision = Revision::from_meta(meta)?;
        Ok(Self {
            dir: revision.dir(),
            revision,
            protocol_version: Some(meta.protocol_version.clone()),
            integrity: Some(meta.integrity),
            committed_at: Some(Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)),
        })
    }

    fn matches(&self, meta: &Metadata) -> bool {
        self.protocol_version
            .as_ref()
            .is_none_or(|v| v == &meta.protocol_version)
            && self.integrity.is_none_or(|i| i == meta.integrity)
    }
}

pub(super) fn lock(root: &Path) -> Result<File, SyncError> {
    let io = IoSnafu {
        operation: "open snapshot lock",
    };
    directory::create_all(root).context(io)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".writer.lock"))
        .context(io)?;
    lock.try_lock().context(super::error::LockSnafu)?;
    Ok(lock)
}

fn pointer(root: &Path) -> io::Result<Option<Pointer>> {
    let path = root.join("current");
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Ok(meta) if !meta.is_file() || meta.len() > 65536 => return Ok(None),
        Err(error) => return Err(error),
        _ => {}
    }
    let bytes = retry(|| fs::read(&path))?;
    Ok(serde_json::from_slice::<Pointer>(&bytes)
        .ok()
        .filter(|p| p.dir == p.revision.dir()))
}

fn revisions(root: &Path) -> io::Result<Vec<Revision>> {
    let mut entries = Vec::new();
    for item in fs::read_dir(root.join("snapshots"))? {
        let item = item?;
        if !item.file_type()?.is_dir() {
            continue;
        }
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some((version, time)) = name.rsplit_once('-') else {
            continue;
        };
        if let (Ok(bundle_version), Ok(updated_at)) = (Version::parse(version), time.parse::<i64>())
        {
            let revision = Revision {
                bundle_version,
                updated_at,
            };
            if revision.dir() == format!("snapshots/{name}") {
                entries.push(revision);
            }
        }
    }
    entries.sort_by(|a, b| b.compare(a));
    Ok(entries)
}

fn transient(error: &io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
}

fn sharing_delays() -> impl backon::Backoff {
    [20, 40, 80, 160, 320]
        .into_iter()
        .map(Duration::from_millis)
}

// Only called on the blocking pool. Preserve the original error after bounded retries.
fn retry<T>(operation: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    operation.retry(sharing_delays()).when(transient).call()
}

fn replace(root: &Path, pointer: &Pointer) -> Result<(), SyncError> {
    let data = serde_json::to_vec(pointer).context(JsonSnafu)?;
    write_pointer(root, |file| file.write_all(&data))
}

fn write_pointer(
    root: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> Result<(), SyncError> {
    let io = IoSnafu {
        operation: "replace current",
    };
    // A unique temporary in the same directory also tolerates a stale current.tmp.
    let mut file = NamedTempFile::new_in(root).context(io)?;
    write(file.as_file_mut()).context(io)?;
    file.as_file().sync_all().context(io)?;
    let path = file.into_temp_path();
    retry(|| fs::rename(&path, root.join("current"))).context(io)?;
    Ok(())
}

async fn read(config: &Sentences, revision: &Revision) -> Result<Arc<IndexedSentences>, SyncError> {
    (|| read_once(config, revision))
        .retry(sharing_delays())
        .when(|error| error.io_error().is_some_and(transient))
        .await
}

async fn read_once(
    config: &Sentences,
    revision: &Revision,
) -> Result<Arc<IndexedSentences>, SyncError> {
    let dir = config.root.join(revision.dir());
    let meta = tokio::fs::symlink_metadata(&dir).await.context(IoSnafu {
        operation: "inspect snapshot",
    })?;
    ensure!(meta.is_dir(), IdentitySnafu);
    let bundle = SentenceBundle::open(&dir, config.integrity)
        .await
        .context(BundleSnafu)?;
    let index = bundle.into_index().await.context(BundleSnafu)?;
    ensure!(
        Revision::from_meta(&index.meta)? == *revision,
        IdentitySnafu
    );
    Ok(Arc::new(index))
}

/// A valid pointer wins even over a newer installed but uncommitted directory.
/// If all copies fail, retain the last known revision as the remote floor.
pub(super) async fn recover(
    config: &Sentences,
) -> Result<(Option<Arc<IndexedSentences>>, Option<Revision>), SyncError> {
    let root = config.root.clone();
    let pointer = tokio::task::spawn_blocking(move || {
        let dir = root.join("snapshots");
        retry(|| directory::create_all(&dir))?;
        if !fs::symlink_metadata(&dir)?.is_dir() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        pointer(&root)
    })
    .await
    .context(TaskSnafu)?
    .context(IoSnafu {
        operation: "open snapshot store",
    })?;
    let mut broken = None;
    if let Some(p) = &pointer {
        match read(config, &p.revision).await {
            Ok(index) if p.matches(&index.meta) => return Ok((Some(index), None)),
            Ok(_) => tracing::warn!("current metadata mismatch"),
            Err(e) => {
                tracing::warn!(code = e.code(), "current snapshot is unusable");
                broken = Some(&p.revision);
            }
        }
    }
    let root = config.root.clone();
    let entries = tokio::task::spawn_blocking(move || revisions(&root))
        .await
        .context(TaskSnafu)?
        .context(IoSnafu {
            operation: "scan snapshots",
        })?;
    for revision in entries {
        if Some(&revision) == broken {
            continue;
        }
        match read(config, &revision).await {
            Ok(index) => {
                let root = config.root.clone();
                let repaired = Pointer::new(&index.meta)?;
                tokio::task::spawn_blocking(move || replace(&root, &repaired))
                    .await
                    .context(TaskSnafu)??;
                tracing::warn!(version = %revision.bundle_version, "repaired current from local snapshot");
                return Ok((Some(index), None));
            }
            Err(e) => tracing::warn!(code = e.code(), "ignored invalid snapshot"),
        }
    }
    Ok((None, pointer.map(|p| p.revision)))
}

fn identical(dir: &Path, stage: &StagedBundle) -> Result<bool, SyncError> {
    let io = IoSnafu {
        operation: "compare existing release",
    };
    let bytes = fs::read(dir.join("version.json")).context(io)?;
    if serde_json::from_slice(&bytes).ok().as_ref() != Some(&stage.manifest) {
        return Ok(false);
    }
    let mut a = [0u8; 16384];
    let mut b = [0u8; 16384];
    for path in sentence_bundle::paths(&stage.manifest).context(BundleSnafu)? {
        let mut old = File::open(dir.join(path.as_relative())).context(io)?;
        let mut new = File::open(stage.directory.path().join(path.as_relative())).context(io)?;
        if old.metadata().context(io)?.len() != new.metadata().context(io)?.len() {
            return Ok(false);
        }
        loop {
            let n = old.read(&mut a).context(io)?;
            if n == 0 {
                break;
            }
            new.read_exact(&mut b[..n]).context(io)?;
            if a[..n] != b[..n] {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

enum Install {
    Fresh,
    Reuse,
    Repair,
}

/// Record paths have already been validated as relative to the staging root.
/// Reverse component order visits each child before its parent, once even if
/// several records share a directory. The empty relative path is the root.
fn sync_staging<'a>(
    root: &Path,
    files: impl Iterator<Item = &'a Path>,
    mut sync: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let mut dirs = BTreeSet::new();
    for file in files {
        for dir in file.ancestors().skip(1) {
            if !dirs.insert(dir) {
                break;
            }
        }
    }
    for dir in dirs.into_iter().rev() {
        sync(&root.join(dir))?;
    }
    Ok(())
}

/// Once installation starts the supervisor must await the entire commit.
pub(super) async fn commit(
    config: &Sentences,
    stage: StagedBundle,
    reader: Option<Reader>,
) -> Result<Arc<IndexedSentences>, SyncError> {
    commit_with(config, stage, reader, directory::sync).await
}

pub(super) async fn commit_with(
    config: &Sentences,
    stage: StagedBundle,
    reader: Option<Reader>,
    sync_root: fn(&Path) -> io::Result<()>,
) -> Result<Arc<IndexedSentences>, SyncError> {
    let pointer = Pointer::new(&stage.index.meta)?;
    let root = config.root.clone();
    let retain = config.retain;
    let target = root.join(&pointer.dir);
    let action = match tokio::fs::symlink_metadata(&target).await {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Install::Fresh,
        Err(source) => {
            return Err(SyncError::Io {
                operation: "inspect destination",
                source,
            });
        }
        Ok(meta) => {
            ensure!(meta.is_dir(), IdentitySnafu);
            match read(config, &pointer.revision).await {
                Ok(_) => Install::Reuse,
                Err(e)
                    if e.io_error()
                        .is_some_and(|io| io.kind() != io::ErrorKind::NotFound)
                        || matches!(
                            e,
                            SyncError::Bundle {
                                source: sentence_bundle::LoadError::Task { .. }
                            }
                        ) =>
                {
                    return Err(e);
                }
                Err(_) => Install::Repair,
            }
        }
    };
    tokio::task::spawn_blocking(move || {
        let io = IoSnafu {
            operation: "install snapshot",
        };
        match action {
            Install::Reuse => ensure!(identical(&target, &stage)?, super::error::ConflictSnafu),
            Install::Fresh | Install::Repair => {
                if matches!(action, Install::Repair) {
                    let quarantine = tempfile::Builder::new()
                        .prefix(".staging-broken-")
                        .tempdir_in(&root)
                        .context(io)?;
                    retry(|| fs::rename(&target, quarantine.path().join("broken"))).context(io)?;
                }
                let paths = sentence_bundle::paths(&stage.manifest).context(BundleSnafu)?;
                sync_staging(
                    stage.directory.path(),
                    paths.iter().map(|path| Path::new(path.as_relative())),
                    directory::sync,
                )
                .context(io)?;
                retry(|| fs::rename(stage.directory.path(), &target)).context(io)?;
            }
        }
        directory::sync(&root.join("snapshots")).context(io)?;
        #[cfg(test)]
        crash_at("install");
        replace(&root, &pointer)?;
        #[cfg(test)]
        crash_at("pointer");
        // Stamp only a committed generation. The recovery path leaves this unknown.
        let mut index = stage.index;
        index.meta.synced_at = Some(chrono::Utc::now().timestamp_millis());
        let index: Arc<IndexedSentences> = Arc::from(index);
        if let Some(reader) = reader {
            reader.current.store(Arc::clone(&index));
        }
        #[cfg(test)]
        crash_at("publish");
        finish(
            &root,
            &pointer.revision,
            retain,
            SystemTime::now(),
            sync_root,
        );
        Ok(index)
    })
    .await
    .context(TaskSnafu)?
}

pub(super) async fn cleanup(config: &Sentences, current: Revision) {
    cleanup_at(config, current, SystemTime::now()).await;
}

pub(super) async fn cleanup_at(config: &Sentences, current: Revision, now: SystemTime) {
    let root = config.root.clone();
    let retain = config.retain;
    if tokio::task::spawn_blocking(move || finish(&root, &current, retain, now, directory::sync))
        .await
        .is_err()
    {
        tracing::warn!("snapshot cleanup task failed");
    }
}

/// The new pointer is already visible. Never roll it back or remove its
/// predecessor until the directory entry is durable, including on recovery
/// and on subsequent checks that find no newer release.
fn finish(
    root: &Path,
    current: &Revision,
    retain: usize,
    now: SystemTime,
    sync_root: impl FnOnce(&Path) -> io::Result<()>,
) {
    if let Err(error) = sync_root(root) {
        tracing::warn!(kind = ?error.kind(), "snapshot directory sync failed, deferring cleanup");
        return;
    }
    if let Err(error) = prune(root, current, retain, now) {
        tracing::warn!(kind = ?error.kind(), "snapshot cleanup failed, will retry after next check");
    }
}

fn prune(root: &Path, current: &Revision, retain: usize, now: SystemTime) -> io::Result<()> {
    for item in fs::read_dir(root)? {
        let item = item?;
        if item.file_name().to_string_lossy().starts_with(".staging-")
            && item.file_type()?.is_dir()
            && now
                .duration_since(item.metadata()?.modified()?)
                .is_ok_and(|age| age >= Duration::from_secs(3600))
        {
            retry(|| fs::remove_dir_all(item.path()))?;
        }
    }
    for revision in revisions(root)?
        .into_iter()
        .filter(|r| r != current)
        .skip(retain - 1)
    {
        retry(|| fs::remove_dir_all(root.join(revision.dir())))?;
    }
    Ok(())
}

#[cfg(test)]
fn crash_at(step: &str) {
    if std::env::var("HITOKOTO_TEST_CRASH_AT").as_deref() == Ok(step) {
        std::process::exit(86);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{self, Write as _};
    use std::path::Path;
    use std::time::Duration;

    use backon::{BlockingRetryable as _, Retryable as _};

    #[tokio::test]
    async fn sharing_delays_are_exact_and_bounded_for_both_sleepers() {
        let expected = [20, 40, 80, 160, 320].map(Duration::from_millis);
        let mut waits = Vec::new();
        let mut calls = 0;
        let result = (|| {
            calls += 1;
            Err::<(), _>(calls)
        })
        .retry(super::sharing_delays())
        .notify(|_, delay| waits.push(delay))
        .sleep(|_| {})
        .call();
        assert_eq!(result, Err(6));
        assert_eq!(waits, expected);
        waits.clear();
        let result = (|| async { Err::<(), _>("busy") })
            .retry(super::sharing_delays())
            .notify(|_, delay| waits.push(delay))
            .sleep(|_| std::future::ready(()))
            .await;
        assert_eq!(result, Err("busy"));
        assert_eq!(waits, expected);
        for code in [5, 32, 33, 145] {
            assert_eq!(
                super::transient(&io::Error::from_raw_os_error(code)),
                cfg!(windows)
            );
        }
        let mut calls = 0;
        let error = super::retry(|| {
            calls += 1;
            Err::<(), _>(io::Error::from_raw_os_error(2))
        })
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(2));
        assert_eq!(calls, 1);
    }

    #[test]
    fn nested_staging_directories_sync_once_from_leaves_to_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let files = ["a/b/c/one", "a/b/c/two", "a/d/three", "categories.json"].map(Path::new);
        for file in files {
            fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        }
        let mut visited = Vec::new();
        super::sync_staging(root, files.into_iter(), |dir| {
            visited.push(dir.to_path_buf());
            crate::directory::sync(dir)
        })
        .unwrap();
        assert_eq!(
            visited,
            ["a/d", "a/b/c", "a/b", "a", ""].map(|dir| root.join(dir))
        );
        let error = super::sync_staging(root, files.into_iter(), |dir| {
            assert_ne!(dir, root);
            if dir == root.join("a/b") {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(())
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn disk_full_after_partial_pointer_write_keeps_previous_commit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("current");
        fs::write(&path, b"old").unwrap();
        let error = super::write_pointer(dir.path(), |file| {
            file.write_all(b"partial")?;
            Err(io::ErrorKind::StorageFull.into())
        })
        .unwrap_err();
        assert_eq!(error.io_error().unwrap().kind(), io::ErrorKind::StorageFull);
        assert_eq!(fs::read(path).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
