//! No publisher is exposed to handlers. A synchronous read borrows one release.

use std::sync::Arc;

use arc_swap::ArcSwap;

use crate::index::IndexedSentences;

#[derive(Clone)]
pub(crate) struct Reader {
    pub(super) current: Arc<ArcSwap<IndexedSentences>>,
}

impl Reader {
    pub(super) fn new(index: Arc<IndexedSentences>) -> Self {
        Self {
            current: Arc::new(ArcSwap::new(index)),
        }
    }

    /// The result cannot borrow the release or hold a temporary guard across await.
    pub(crate) fn read<T>(&self, read: impl FnOnce(&IndexedSentences) -> T) -> T {
        read(&self.current.load())
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use rand::{RngExt, SeedableRng, rngs::StdRng};

    use super::Reader;
    use crate::index::{Lengths, Payload};
    use crate::sentence_bundle::{IntegrityMode, LoadError, SentenceBundle};

    async fn load(root: &Path, mode: IntegrityMode) -> Result<Reader, LoadError> {
        let index = SentenceBundle::open(root, mode).await?.into_index().await?;
        Ok(Reader::new(Arc::new(index)))
    }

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
            load(&fixture("v1.0.0"), IntegrityMode::Required).await,
            Err(LoadError::MissingIntegrity)
        ));
        let reader = load(&fixture("v1.0.1"), IntegrityMode::Required)
            .await
            .expect("checksummed release");
        assert_eq!(reader.read(|b| b.total), 43);
        assert!(
            load(&fixture("bad/integrity-mismatch"), IntegrityMode::Auto)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn a_read_keeps_its_original_release() {
        let reader = load(&fixture("v1.0.0"), IntegrityMode::Auto)
            .await
            .expect("legacy release");
        let next = load(&fixture("v1.0.1"), IntegrityMode::Required)
            .await
            .expect("checksummed release");
        let keys = [String::from("l")];
        let range = Lengths { min: 0, max: 1000 };
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let peer = barrier.clone();
        let original = reader.clone();
        let old_keys = keys.clone();
        let thread = std::thread::spawn(move || {
            original.read(|old| {
                peer.wait();
                peer.wait();
                assert_eq!(old.total, 46);
                assert!(old.pick(range, &old_keys, |_| 0).is_some());
            })
        });
        barrier.wait();
        reader.current.store(next.current.load_full());
        barrier.wait();
        thread.join().expect("old reader");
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
        let reader = load(&fixture("v1.0.0"), IntegrityMode::Auto)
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
