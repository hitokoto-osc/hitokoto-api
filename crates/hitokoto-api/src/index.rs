//! Immutable serving index. No parser, filesystem or runtime dependencies.

use std::collections::HashMap;
use std::num::NonZeroU32;

use bytes::Bytes;
use smallvec::SmallVec;
use snafu::{Snafu, ensure};

pub(crate) const MAX_LENGTH: usize = 1000;
pub(crate) const DEFAULT_LENGTHS: Lengths = Lengths { min: 0, max: 30 };
const INLINE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lengths {
    pub(crate) min: usize,
    pub(crate) max: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Integrity {
    Sha256,
    Partial,
    None,
}

pub(crate) struct Metadata {
    pub(crate) bundle_version: String,
    pub(crate) protocol_version: String,
    pub(crate) updated_at: i64,
    /// Local commit time (Unix milliseconds). Never inferred from a recovered snapshot.
    pub(crate) synced_at: Option<i64>,
    pub(crate) category_names: HashMap<String, String>,
    pub(crate) integrity: Integrity,
    /// The status order in categories.json can differ from the query manifest.
    pub(crate) categories: Vec<String>,
}

/// Buffers are independent per row. A slow response need not retain a release.
pub(crate) struct Payload {
    pub(crate) json: Bytes,
    pub(crate) text: Bytes,
}

/// Sort keys are discarded once the offsets have been built.
pub(crate) struct Record {
    pub(crate) id: u32,
    pub(crate) length: u32,
    pub(crate) payload: Payload,
}

#[derive(Debug, Snafu)]
pub enum IndexError {
    #[snafu(display("no sentences in bundle"))]
    Empty,
    #[snafu(display("category or row count exceeds index capacity"))]
    Capacity,
    #[snafu(display("duplicate category in manifest"))]
    Duplicate,
}

pub(crate) struct Category {
    rows: Box<[Payload]>,
    offsets: Box<[u32]>,
}

impl Category {
    /// Order by stored length then ID. Equal keys retain the input order.
    pub(crate) fn build(mut records: Vec<Record>) -> Result<Self, IndexError> {
        ensure!(u32::try_from(records.len()).is_ok(), CapacitySnafu);
        records.sort_by_key(|row| (row.length, row.id));
        // One sentinel beyond the last queryable length, even for u32::MAX.
        let count = records
            .last()
            .map_or(0, |row| (row.length as usize).min(MAX_LENGTH) + 2);
        let mut index = 0;
        let offsets = (0..count)
            .map(|length| {
                while records
                    .get(index)
                    .is_some_and(|row| (row.length as usize) < length)
                {
                    index += 1;
                }
                // Bounded by the checked number of records.
                index as u32
            })
            .collect();
        let rows = records.into_iter().map(|row| row.payload).collect();
        Ok(Self { rows, offsets })
    }

    // Beyond a short table every remaining valid offset denotes the end.
    fn window(&self, range: Lengths) -> Option<&[Payload]> {
        let at = |n: usize| self.offsets.get(n).map_or(self.rows.len(), |&i| i as usize);
        let start = at(range.min);
        let end = at(range.max + 1);
        (start < end).then(|| &self.rows[start..end])
    }
}

#[derive(Clone, Copy)]
struct DefaultWindow {
    category: usize,
    end: usize,
}

pub(crate) struct IndexedSentences {
    pub(crate) meta: Metadata,
    pub(crate) total: usize,
    categories: Box<[Category]>,
    // Storing index plus one keeps each optional position at four bytes.
    by_byte: [Option<NonZeroU32>; 256],
    other: HashMap<String, usize>,
    defaults: Box<[DefaultWindow]>,
}

impl IndexedSentences {
    /// Freeze verified categories in manifest order. Reject duplicate keys and empty releases.
    pub(crate) fn build(
        meta: Metadata,
        entries: Vec<(String, Category)>,
    ) -> Result<Self, IndexError> {
        ensure!(u32::try_from(entries.len()).is_ok(), CapacitySnafu);
        let mut by_byte = [None; 256];
        let mut other = HashMap::new();
        let mut defaults = Vec::new();
        let mut categories = Vec::with_capacity(entries.len());
        let mut total = 0;
        for (i, (key, category)) in entries.into_iter().enumerate() {
            if let [byte] = key.as_bytes() {
                let slot = &mut by_byte[*byte as usize];
                ensure!(slot.is_none(), DuplicateSnafu);
                *slot = NonZeroU32::new((i + 1) as u32);
            } else {
                ensure!(other.insert(key, i).is_none(), DuplicateSnafu);
            }
            if let Some(rows) = category.window(DEFAULT_LENGTHS) {
                defaults.push(DefaultWindow {
                    category: i,
                    end: rows.len(),
                });
            }
            total += category.rows.len();
            categories.push(category);
        }
        ensure!(total > 0, EmptySnafu);
        Ok(Self {
            meta,
            total,
            categories: categories.into(),
            by_byte,
            other,
            defaults: defaults.into(),
        })
    }

    fn lookup(&self, key: &str) -> Option<&Category> {
        let i = match key.as_bytes() {
            [byte] => self.by_byte[*byte as usize]?.get() as usize - 1,
            _ => *self.other.get(key)?,
        };
        self.categories.get(i)
    }

    /// Pick within the inclusive stored length range. An empty key list selects
    /// all categories. Each repeated key adds a vote. Unknown keys and empty
    /// windows add none. Draws take an exclusive bound, first for the category,
    /// then for the sentence. Invalid ranges and no candidates return None.
    pub(crate) fn pick(
        &self,
        range: Lengths,
        keys: &[String],
        mut draw: impl FnMut(usize) -> usize,
    ) -> Option<&Payload> {
        if range.max > MAX_LENGTH || range.min > range.max {
            return None;
        }
        let window = if keys.is_empty() && range == DEFAULT_LENGTHS {
            if self.defaults.is_empty() {
                return None;
            }
            let selected = self.defaults.get(draw(self.defaults.len()))?;
            &self.categories[selected.category].rows[..selected.end]
        } else if let [key] = keys {
            let rows = self.lookup(key)?.window(range)?;
            // Preserve both draws for deterministic callers, even for one vote.
            let _ = draw(1);
            rows
        } else if keys.is_empty() {
            choose(
                self.categories.iter().filter_map(|c| c.window(range)),
                &mut draw,
            )?
        } else {
            choose(
                keys.iter()
                    .filter_map(|key| self.lookup(key)?.window(range)),
                &mut draw,
            )?
        };
        window.get(draw(window.len()))
    }
}

fn choose<'a>(
    mut windows: impl Iterator<Item = &'a [Payload]> + Clone,
    draw: &mut impl FnMut(usize) -> usize,
) -> Option<&'a [Payload]> {
    // filter_map keeps the source length as its upper bound. Long requests
    // trade a second traversal for a fixed bound on temporary memory.
    if windows.size_hint().1.is_some_and(|n| n <= INLINE) {
        let candidates: SmallVec<[_; INLINE]> = windows.collect();
        if candidates.is_empty() {
            return None;
        }
        candidates.get(draw(candidates.len())).copied()
    } else {
        let count = windows.clone().count();
        if count == 0 {
            return None;
        }
        windows.nth(draw(count))
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
