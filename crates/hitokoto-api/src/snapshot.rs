//! Only this module owns the ArcSwap slot. No asynchronous work under a guard.

use std::path::Path;
use std::sync::Arc;

use arc_swap::ArcSwap;
use futures_util::StreamExt;
use hitokoto_bundle_parser::{Bundle, OpenOptions, ParseError, source::FsSource};
use serde::Deserialize;
use thiserror::Error;
use tokio::task::{self, JoinError};

use crate::sentence_bundle::{Category, Integrity, Metadata, Row, SentenceBundle};

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum IntegrityMode {
    #[default]
    Required,
    Auto,
}

#[derive(Debug, Error)]
pub enum LoadError {
    #[error("invalid local bundle: {0}")]
    Parse(#[from] ParseError),
    #[error("required integrity expects a SHA-256 digest and size for every file")]
    MissingIntegrity,
    #[error("cannot publish a bundle without sentences")]
    Empty,
    #[error("cannot encode sentence: {0}")]
    Encode(#[from] serde_json::Error),
    #[error("index construction failed: {0}")]
    Build(#[from] JoinError),
}

#[derive(Clone)]
pub(crate) struct Reader {
    current: Arc<ArcSwap<SentenceBundle>>,
}

impl Reader {
    /// Borrow exactly one release for a synchronous read. The result cannot borrow the bundle.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&SentenceBundle) -> T) -> T {
        read(&self.current.load())
    }
}

/// Read a local release in manifest order, draining each stream through its final
/// integrity check. Discard every provisional row on any failure.
pub(crate) async fn load(root: &Path, mode: IntegrityMode) -> Result<Reader, LoadError> {
    let source = Bundle::open(FsSource::new(root), OpenOptions::default()).await?;
    let version = source.version();
    let index = &version.categories;
    let fields = usize::from(index.sha256.is_some())
        + usize::from(index.size.is_some())
        + version
            .sentences
            .iter()
            .map(|r| usize::from(r.sha256.is_some()) + usize::from(r.size.is_some()))
            .sum::<usize>();
    let integrity = if fields == 2 * (version.sentences.len() + 1) {
        Integrity::Sha256
    } else if matches!(mode, IntegrityMode::Required) {
        return Err(LoadError::MissingIntegrity);
    } else if fields == 0 {
        Integrity::None
    } else {
        eprintln!("local bundle has partial integrity metadata");
        Integrity::Partial
    };
    let meta = Metadata {
        protocol_version: version.protocol_version.clone(),
        bundle_version: version.bundle_version.clone(),
        updated_at: version.updated_at,
        integrity,
        categories: source
            .categories()
            .await?
            .into_iter()
            .map(|c| c.key)
            .collect(),
    };
    let mut entries = Vec::with_capacity(version.sentences.len());
    for record in &version.sentences {
        let mut stream = source.sentences(&record.key).await?;
        let mut sentences = Vec::new();
        while let Some(sentence) = stream.next().await {
            sentences.push(sentence?);
        }
        // Await each category before reading the next to bound peak scratch space.
        let category = task::spawn_blocking(move || {
            let mut rows = Vec::with_capacity(sentences.len());
            for sentence in sentences {
                rows.push(Row {
                    id: sentence.id,
                    length: sentence.length,
                    json: serde_json::to_vec(&sentence)?.into(),
                    text: sentence.hitokoto.into(),
                });
            }
            Ok::<_, serde_json::Error>(Category::new(rows))
        })
        .await??;
        entries.push((record.key.clone(), category));
    }
    let bundle = SentenceBundle::new(meta, entries).ok_or(LoadError::Empty)?;
    eprintln!(
        "loaded {} sentences, release {}, protocol {}, integrity {:?}",
        bundle.total,
        bundle.meta.bundle_version,
        bundle.meta.protocol_version,
        bundle.meta.integrity
    );
    Ok(Reader {
        current: Arc::new(ArcSwap::from_pointee(bundle)),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::{IntegrityMode, LoadError};
    use crate::sentence_bundle::Lengths;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/test-fixtures/bundle")
            .join(name)
    }

    #[tokio::test]
    async fn verifies_before_publishing() {
        assert!(matches!(
            super::load(&fixture("v1.0.0"), IntegrityMode::Required).await,
            Err(LoadError::MissingIntegrity)
        ));
        let reader = super::load(&fixture("v1.0.1"), IntegrityMode::Required)
            .await
            .expect("checksummed release");
        assert_eq!(reader.read(|b| b.total), 43);
        assert!(
            super::load(&fixture("bad/integrity-mismatch"), IntegrityMode::Auto)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_read_keeps_its_original_release() {
        let reader = super::load(&fixture("v1.0.0"), IntegrityMode::Auto)
            .await
            .expect("legacy release");
        let next = super::load(&fixture("v1.0.1"), IntegrityMode::Required)
            .await
            .expect("checksummed release");
        let keys = [String::from("l")];
        let range = Lengths { min: 0, max: 1000 };
        reader.read(|old| {
            reader.current.store(next.current.load_full());
            assert_eq!(old.total, 46);
            assert!(old.pick(range, &keys, |_| 0).is_some());
        });
        reader.read(|new| {
            assert_eq!(new.total, 43);
            assert!(
                new.pick(range, &keys, |_| unreachable!("no candidates"))
                    .is_none()
            );
        });
    }

    #[tokio::test]
    async fn repeated_categories_count_twice() {
        let reader = super::load(&fixture("v1.0.0"), IntegrityMode::Auto)
            .await
            .expect("legacy release");
        reader.read(|bundle| {
            assert_eq!(bundle.total, 46);
            let keys = ["a", "b", "a", "c"].map(String::from);
            let range = Lengths { min: 35, max: 40 };
            for (i, length) in [38, 38, 36].into_iter().enumerate() {
                let mut draws = [(3, i), (1, 0)].into_iter();
                let row = bundle
                    .pick(range, &keys, |bound| {
                        let (expected, index) = draws.next().expect("two draws");
                        assert_eq!(bound, expected);
                        index
                    })
                    .expect("three votes");
                assert_eq!(row.length, length);
                assert!(draws.next().is_none());
            }
            let mut rng = StdRng::seed_from_u64(4850);
            let a = (0..12000)
                .filter(|_| {
                    bundle
                        .pick(range, &keys, |n| rng.random_range(0..n))
                        .is_some_and(|row| row.length == 38)
                })
                .count();
            assert!((7800..8200).contains(&a));
        });
    }
}
