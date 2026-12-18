//! Immutable, HTTP-independent lookup tables for one complete release.

use std::collections::HashMap;

use bytes::Bytes;

pub(crate) const MAX_LENGTH: usize = 1000;

pub(crate) struct Row {
    pub(crate) id: u32,
    pub(crate) length: u32,
    pub(crate) json: Bytes,
    pub(crate) text: Bytes,
}

pub(crate) struct Category {
    rows: Vec<Row>,
    offsets: Vec<usize>,
}

impl Category {
    pub(crate) fn new(mut rows: Vec<Row>) -> Self {
        rows.sort_by_key(|row| (row.length, row.id));
        let mut index = 0;
        let offsets = (0..=MAX_LENGTH + 1)
            .map(|length| {
                while rows
                    .get(index)
                    .is_some_and(|row| (row.length as usize) < length)
                {
                    index += 1;
                }
                index
            })
            .collect();
        Self { rows, offsets }
    }

    fn window(&self, range: Lengths) -> Option<&[Row]> {
        let start = *self.offsets.get(range.min)?;
        let end = *self.offsets.get(range.max.checked_add(1)?)?;
        self.rows.get(start..end).filter(|rows| !rows.is_empty())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Lengths {
    pub(crate) min: usize,
    pub(crate) max: usize,
}

#[derive(Debug)]
pub(crate) enum Integrity {
    Sha256,
    Partial,
    None,
}

pub(crate) struct Metadata {
    pub(crate) bundle_version: String,
    pub(crate) protocol_version: String,
    pub(crate) updated_at: i64,
    pub(crate) integrity: Integrity,
    pub(crate) categories: Vec<String>,
}

pub(crate) struct SentenceBundle {
    pub(crate) meta: Metadata,
    pub(crate) total: usize,
    categories: Vec<Category>,
    positions: HashMap<String, usize>,
}

impl SentenceBundle {
    /// Build in manifest order. Empty categories are legal, an empty release is not.
    pub(crate) fn new(meta: Metadata, entries: Vec<(String, Category)>) -> Option<Self> {
        let total = entries.iter().map(|(_, c)| c.rows.len()).sum();
        if total == 0 {
            return None;
        }
        let (positions, categories) = entries
            .into_iter()
            .enumerate()
            .map(|(i, (key, c))| ((key, i), c))
            .unzip();
        Some(Self {
            meta,
            total,
            categories,
            positions,
        })
    }

    /// Pick over the inclusive stored length range. Empty keys select all categories.
    /// Each repeated key adds one vote. Unknown keys and empty windows add none.
    /// Returns None without drawing if no row qualifies. Draws take an exclusive bound.
    pub(crate) fn pick(
        &self,
        range: Lengths,
        keys: &[String],
        mut draw: impl FnMut(usize) -> usize,
    ) -> Option<&Row> {
        let windows: Vec<_> = if keys.is_empty() {
            self.categories
                .iter()
                .filter_map(|c| c.window(range))
                .collect()
        } else {
            keys.iter()
                .filter_map(|key| {
                    let index = *self.positions.get(key)?;
                    self.categories[index].window(range)
                })
                .collect()
        };
        if windows.is_empty() {
            return None;
        }
        let rows = windows.get(draw(windows.len()))?;
        rows.get(draw(rows.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Category, Integrity, Lengths, Metadata, Row, SentenceBundle};

    fn metadata() -> Metadata {
        Metadata {
            bundle_version: "1.0.0".into(),
            protocol_version: "1.0.0".into(),
            updated_at: 0,
            integrity: Integrity::None,
            categories: vec![],
        }
    }

    fn category(items: &[(u32, u32)]) -> Category {
        Category::new(
            items
                .iter()
                .map(|&(length, id)| Row {
                    length,
                    id,
                    json: Default::default(),
                    text: Default::default(),
                })
                .collect(),
        )
    }

    #[test]
    fn orders_ties_and_bounds_offsets() {
        let c = category(&[(1000, 2), (u32::MAX, 0), (1000, 1), (0, 3)]);
        assert_eq!(c.offsets.len(), 1002);
        let rows = c
            .window(Lengths {
                min: 1000,
                max: 1000,
            })
            .expect("two matches");
        assert_eq!(rows.iter().map(|row| row.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(
            c.window(Lengths { min: 0, max: 0 }).expect("one match")[0].id,
            3
        );
        assert!(c.window(Lengths { min: 1, max: 999 }).is_none());
        assert!(SentenceBundle::new(metadata(), vec![("a".into(), category(&[]))]).is_none());
    }

    #[test]
    fn chooses_category_before_row() {
        let bundle = SentenceBundle::new(
            metadata(),
            vec![
                ("a".into(), category(&[(1, 1), (2, 2)])),
                ("b".into(), category(&[])),
                ("c".into(), category(&[(1, 3)])),
            ],
        )
        .expect("nonempty");
        for (index, ids) in [vec![1, 2], vec![3]].iter().enumerate() {
            for (position, id) in ids.iter().enumerate() {
                let mut draws = [(2, index), (ids.len(), position)].into_iter();
                let row = bundle
                    .pick(Lengths { min: 1, max: 2 }, &[], |n| {
                        let (bound, i) = draws.next().expect("two draws");
                        assert_eq!(n, bound);
                        i
                    })
                    .expect("nonempty");
                assert_eq!(row.id, *id);
                assert!(draws.next().is_none());
            }
        }
    }
}
