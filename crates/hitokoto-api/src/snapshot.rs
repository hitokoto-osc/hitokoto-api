//! No publisher is exposed to handlers. A synchronous read borrows one release.

use std::path::Path;
use std::sync::Arc;

use arc_swap::ArcSwap;

use crate::index::IndexedSentences;
use crate::sentence_bundle::{IntegrityMode, LoadError, SentenceBundle};

#[derive(Clone)]
pub(crate) struct Reader {
    current: Arc<ArcSwap<IndexedSentences>>,
}

impl Reader {
    /// The result cannot borrow the release or hold a temporary guard across await.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&IndexedSentences) -> T) -> T {
        read(&self.current.load())
    }
}

/// Initialize the slot only after a complete, nonempty local release is ready.
pub(crate) async fn load(root: &Path, mode: IntegrityMode) -> Result<Reader, LoadError> {
    let index = SentenceBundle::open(root, mode).await?.into_index().await?;
    tracing::info!(
        total = index.total,
        version = %index.meta.bundle_version,
        protocol = %index.meta.protocol_version,
        integrity = ?index.meta.integrity,
        "loaded local sentence bundle"
    );
    Ok(Reader {
        current: Arc::new(ArcSwap::from_pointee(index)),
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::{IntegrityMode, LoadError};
    use crate::index::{Lengths, Payload};

    fn length(payload: &Payload) -> u32 {
        serde_json::from_slice::<serde_json::Value>(&payload.json).expect("fixture JSON")["length"]
            .as_u64()
            .expect("length") as u32
    }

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
            for (i, expected_length) in [38, 38, 36].into_iter().enumerate() {
                let mut draws = [(3, i), (1, 0)].into_iter();
                let row = bundle
                    .pick(range, &keys, |bound| {
                        let (expected, index) = draws.next().expect("two draws");
                        assert_eq!(bound, expected);
                        index
                    })
                    .expect("three votes");
                assert_eq!(length(row), expected_length);
                assert!(draws.next().is_none());
            }
            let mut rng = StdRng::seed_from_u64(4850);
            let a = (0..12000)
                .filter(|_| {
                    bundle
                        .pick(range, &keys, |n| rng.random_range(0..n))
                        .is_some_and(|row| length(row) == 38)
                })
                .count();
            assert!((7800..8200).contains(&a));
        });
    }
}
