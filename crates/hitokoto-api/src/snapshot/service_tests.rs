use std::cmp::Ordering;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::routing::get;
use backon::Retryable as _;
use chrono::TimeZone as _;
use chrono_tz::Asia::Shanghai;
use flate2::{Compression, write::GzEncoder};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use super::{Revision, SyncError, SyncService, disk, next};
use crate::config::Sentences;
use crate::sentence_bundle::IntegrityMode;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/test-fixtures/bundle")
        .join(name)
}

fn config(root: &Path, name: &str) -> Sentences {
    Sentences {
        root: root.to_owned(),
        local_dir: fixture(name),
        integrity: IntegrityMode::Auto,
        startup_retries: 1,
        ..Default::default()
    }
}

#[tokio::test]
async fn startup_counts_the_first_call_and_caps_the_backoff() {
    for (attempts, seconds) in [
        (1, vec![]),
        (3, vec![1, 2]),
        (9, vec![1, 2, 4, 8, 16, 32, 32, 32]),
    ] {
        let mut calls = 0;
        let mut waits = Vec::new();
        let result = (|| {
            calls += 1;
            std::future::ready(Err::<(), _>(calls))
        })
        .retry(super::startup_backoff(attempts))
        .notify(|_, delay| waits.push(delay))
        .sleep(|_| std::future::ready(()))
        .await;
        assert_eq!(result, Err(attempts));
        assert_eq!(
            waits,
            seconds
                .into_iter()
                .map(Duration::from_secs)
                .collect::<Vec<_>>()
        );
    }
}

#[tokio::test]
async fn failed_root_sync_defers_retain_one_until_an_unchanged_check_succeeds() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let (_, reader) = SyncService::start(config(root, "v1.0.0")).await.unwrap();
    let previous = reader.read(|i| Revision::from_meta(&i.meta)).unwrap();
    assert!(reader.read(|i| i.meta.synced_at.is_some()));
    let mut settings = config(root, "v1.0.1");
    settings.retain = 1;
    let service = SyncService::new(settings).unwrap();
    let candidate = service
        .update_if_changed(Some(&previous), true)
        .await
        .unwrap()
        .unwrap();
    disk::commit_with(&service.config, candidate, Some(reader.clone()), |_| {
        Err(std::io::ErrorKind::StorageFull.into())
    })
    .await
    .unwrap();
    assert!(reader.read(|i| i.meta.synced_at.is_some()));

    let pointer = fs::read(root.join("current")).unwrap();
    let json: serde_json::Value = serde_json::from_slice(&pointer).unwrap();
    assert_eq!(json["bundle_version"], "1.0.1401");
    assert_eq!(reader.read(|i| i.total), 43);
    let snapshots = root.join("snapshots");
    assert_eq!(fs::read_dir(&snapshots).unwrap().count(), 2);
    service
        .refresh(&reader, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(fs::read(root.join("current")).unwrap(), pointer);
    assert_eq!(fs::read_dir(&snapshots).unwrap().count(), 1);
    assert!(root.join(json["dir"].as_str().unwrap()).is_dir());
}

#[test]
fn schedule_requires_seconds_and_uses_shanghai() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = config(dir.path(), "v1.0.0");
    let service = SyncService::new(settings.clone()).expect("default");
    let start = Shanghai.with_ymd_and_hms(2026, 12, 18, 15, 29, 59).unwrap();
    assert_eq!(
        next(&service.cron, start).expect("scheduled time"),
        start + Duration::from_secs(2)
    );
    drop(service);
    settings.sync_cron = "* * * * *".into();
    assert!(SyncService::new(settings).is_err());
}

#[test]
fn version_precedence_ignores_build_then_compares_timestamps() {
    let rev = |s, t| Revision::new(s, t).expect("version");
    let release = rev("1.0.10+a", 42);
    assert_eq!(release.compare(&rev("1.0.10+b", 42)), Ordering::Equal);
    assert_eq!(release.compare(&rev("1.0.10+b", 43)), Ordering::Less);
    assert_eq!(release.compare(&rev("1.0.10-rc.1", 43)), Ordering::Greater);
    assert_eq!(release.compare(&rev("1.0.9", 43)), Ordering::Greater);
}

#[tokio::test]
async fn rejects_all_bad_bundles_and_cleans_up_failed_mirrors() {
    for name in [
        "invalid-record-path",
        "integrity-mismatch",
        "size-mismatch",
        "truncated",
        "type-mismatch",
        "unsupported-protocol",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let settings = config(dir.path(), &format!("bad/{name}"));
        assert!(SyncService::start(settings).await.is_err(), "{name}");
        assert!(!dir.path().join("current").exists());
        assert!(
            fs::read_dir(dir.path().join("snapshots"))
                .unwrap()
                .next()
                .is_none()
        );
        assert!(!fs::read_dir(dir.path()).unwrap().any(|item| {
            item.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".staging-")
        }));
    }
}

#[tokio::test]
async fn unhealthy_floor_rejects_downgrade_but_allows_same_version_repair() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let latest = config(root, "v1.0.1");
    let older = config(root, "v1.0.0");
    let (service, reader) = SyncService::start(latest.clone()).await.unwrap();
    let current = reader.read(|i| Revision::from_meta(&i.meta)).unwrap();
    assert!(
        service
            .update_if_changed(Some(&current), true)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        SyncService::new(older.clone()),
        Err(SyncError::Lock { .. })
    ));
    drop(service);
    let old_service = SyncService::new(older.clone()).unwrap();
    assert!(
        old_service
            .update_if_changed(Some(&current), true)
            .await
            .unwrap()
            .is_none()
    );
    drop(old_service);
    let file = root.join(format!(
        "snapshots/{}-{}/sentences/a.json",
        current.bundle_version, current.updated_at
    ));
    fs::write(&file, b"broken").unwrap();
    let pointer = fs::read(root.join("current")).unwrap();
    assert!(matches!(
        SyncService::start(older).await,
        Err(SyncError::Downgrade)
    ));
    assert_eq!(fs::read(root.join("current")).unwrap(), pointer);
    let (_, repaired) = SyncService::start(latest).await.unwrap();
    assert_eq!(repaired.read(|i| i.total), 43);
    assert_eq!(
        fs::read(file).unwrap(),
        fs::read(fixture("v1.0.1/sentences/a.json")).unwrap()
    );
}

#[tokio::test]
async fn pruning_protects_current_and_young_staging_directories() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (service, reader) = SyncService::start(config(root, "v1.0.0")).await.unwrap();
    let revision = reader.read(|i| Revision::from_meta(&i.meta)).unwrap();
    let fresh = root.join(".staging-new");
    fs::create_dir(&fresh).unwrap();
    let snapshots = root.join("snapshots");
    fs::create_dir(snapshots.join("1.0.1-12")).unwrap();
    fs::create_dir(snapshots.join("1.0.2-10")).unwrap();
    disk::cleanup(&service.config, revision.clone()).await;
    assert_eq!(fs::read_dir(&snapshots).unwrap().count(), 2);
    assert!(snapshots.join("1.0.2-10").exists());
    assert!(fresh.exists());
    disk::cleanup_at(
        &service.config,
        revision,
        std::time::SystemTime::now() + Duration::from_secs(3601),
    )
    .await;
    assert!(!fresh.exists());
}

/// The child exits from the transaction itself, bypassing all Rust drops.
#[tokio::test]
async fn interrupt_commit() {
    if let Some(path) = std::env::var_os("HITOKOTO_TEST_SNAPSHOT_ROOT") {
        let root = PathBuf::from(path);
        let (service, reader) = SyncService::start(config(&root, "v1.0.1")).await.unwrap();
        service
            .refresh(&reader, &CancellationToken::new())
            .await
            .unwrap();
        panic!("missed crash point");
    }
    for (step, expected) in [("install", 46), ("pointer", 43), ("publish", 43)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        SyncService::start(config(root, "v1.0.0")).await.unwrap();
        let exit = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "snapshot::service::tests::interrupt_commit"])
            .env("HITOKOTO_TEST_CRASH_AT", step)
            .env("HITOKOTO_TEST_SNAPSHOT_ROOT", root)
            .status()
            .unwrap();
        assert_eq!(exit.code(), Some(86), "{step}");
        let (_, reader) = SyncService::start(config(root, "missing")).await.unwrap();
        assert_eq!(reader.read(|i| i.total), expected, "{step}");
        if step == "install" {
            let service = SyncService::new(config(root, "v1.0.1")).unwrap();
            service
                .refresh(&reader, &CancellationToken::new())
                .await
                .unwrap();
            assert_eq!(reader.read(|i| i.total), 43);
        }
    }
}

#[tokio::test]
async fn an_unwritable_pointer_never_publishes_the_installed_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (_, reader) = SyncService::start(config(root, "v1.0.0")).await.unwrap();
    let service = SyncService::new(config(root, "v1.0.1")).unwrap();
    let pointer = root.join("current");
    fs::rename(&pointer, root.join("saved")).unwrap();
    fs::create_dir(&pointer).unwrap();
    assert!(
        service
            .refresh(&reader, &CancellationToken::new())
            .await
            .is_err()
    );
    assert_eq!(reader.read(|i| i.total), 46);
    fs::rename(&pointer, root.join("unwritable")).unwrap();
    fs::rename(root.join("saved"), &pointer).unwrap();
    service
        .refresh(&reader, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(reader.read(|i| i.total), 43);
}

#[tokio::test]
async fn remote_faults_and_inflated_bytes_are_rejected_before_publication() {
    let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
    gzip.write_all(&[b' '; 8192]).unwrap();
    let compressed = gzip.finish().unwrap();
    assert!(compressed.len() < 1024);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new()
        .route(
            "/version.json",
            get(|| async {
                include_bytes!("../../../../packages/test-fixtures/bundle/v1.0.1/version.json")
                    .as_slice()
            }),
        )
        .route(
            "/delay",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(5)).await;
                "slow"
            }),
        )
        .route(
            "/failed",
            get(|| async { StatusCode::INTERNAL_SERVER_ERROR }),
        )
        .route(
            "/categories.json",
            get(move || async move { ([(header::CONTENT_ENCODING, "gzip")], compressed) }),
        );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for (path, code) in [
        ("delay", "timeout"),
        ("missing", "source"),
        ("failed", "source"),
        ("version.json", "file_limit"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = config(dir.path(), "");
        settings.local_dir.clear();
        settings.index_url = format!("{base}{path}");
        settings.files_url.clear();
        settings.max_file_bytes = 1024;
        if path == "delay" {
            settings.timeout_ms = 100;
        }
        let error = SyncService::start(settings)
            .await
            .err()
            .expect("failed sync");
        assert_eq!(error.code(), code, "{path}");
        assert!(!dir.path().join("current").exists());
    }
    server.abort();
}

#[cfg(windows)]
#[tokio::test]
async fn transient_windows_sharing_violation_retries_before_fallback() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    SyncService::start(config(root, "v1.0.1")).await.unwrap();
    let lock = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(root.join("current"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        drop(lock);
    });
    let (_, reader) = SyncService::start(config(root, "missing")).await.unwrap();
    release.join().unwrap();
    assert_eq!(reader.read(|index| index.total), 43);
}

#[tokio::test]
async fn overlapping_ticks_wait_for_the_only_writer_and_cancel_before_commit() {
    use std::sync::Arc;
    use tokio::sync::{Semaphore, mpsc};

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    SyncService::start(config(root, "v1.0.0")).await.unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut settings = config(root, "");
    settings.local_dir.clear();
    settings.index_url = format!("http://{}/", listener.local_addr().unwrap());
    settings.sync_cron = "* * * * * *".into();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let gate = Arc::new(Semaphore::new(0));
    let wait = gate.clone();
    let app = Router::new().route(
        "/",
        get(move || {
            let gate = wait.clone();
            let _ = tx.send(());
            async move {
                gate.acquire().await.unwrap().forget();
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (service, reader) = SyncService::start(settings).await.unwrap();
    let stop = CancellationToken::new();
    let due = service.first_due().unwrap();
    let worker = tokio::spawn(service.run(reader.clone(), stop.clone(), due));
    let timeout = Duration::from_secs(5);
    tokio::time::timeout(timeout, rx.recv())
        .await
        .unwrap()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert!(rx.try_recv().is_err());
    gate.add_permits(1);
    tokio::time::timeout(timeout, rx.recv())
        .await
        .unwrap()
        .unwrap();
    stop.cancel();
    tokio::time::timeout(timeout, worker)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert!(rx.try_recv().is_err());
    assert_eq!(reader.read(|index| index.total), 46);
    server.abort();
}
