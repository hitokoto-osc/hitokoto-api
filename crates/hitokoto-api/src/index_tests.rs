use std::collections::HashMap;

use bytes::Bytes;

use super::{
    Category, DEFAULT_LENGTHS, IndexError, IndexedSentences, Integrity, Lengths, Metadata, Payload,
    Record,
};

fn metadata() -> Metadata {
    Metadata {
        bundle_version: "1.0.0".into(),
        protocol_version: "1.0.0".into(),
        updated_at: 0,
        synced_at: None,
        category_names: HashMap::new(),
        integrity: Integrity::None,
        categories: vec![],
    }
}

fn category(items: &[(u32, u32)]) -> Category {
    let rows = items
        .iter()
        .map(|&(length, id)| Record {
            id,
            length,
            payload: Payload {
                json: id.to_string().into(),
                text: Bytes::new(),
            },
        })
        .collect();
    Category::build(rows).expect("small fixture")
}

fn fixture() -> IndexedSentences {
    IndexedSentences::build(
        metadata(),
        vec![
            ("a".into(), category(&[(30, 2), (0, 1), (31, 3)])),
            ("b".into(), category(&[])),
            ("诗".into(), category(&[(23, 4)])),
            ("abc".into(), category(&[(31, 5)])),
        ],
    )
    .expect("nonempty fixture")
}

#[test]
fn trims_offsets_without_losing_the_sentinel() {
    let c = category(&[(1000, 2), (u32::MAX, 0), (1000, 1), (0, 3)]);
    assert_eq!(c.offsets.len(), 1002);
    let rows = c
        .window(Lengths {
            min: 1000,
            max: 1000,
        })
        .expect("two matches");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].json, "1");
    assert_eq!(rows[1].json, "2");
    let short = category(&[(0, 3), (1, 4)]);
    assert_eq!(short.offsets.len(), 3);
    assert_eq!(
        short
            .window(Lengths { min: 1, max: 1000 })
            .expect("one match")[0]
            .json,
        "4"
    );
    assert!(short.window(Lengths { min: 2, max: 1000 }).is_none());
    assert!(category(&[]).offsets.is_empty());
}

#[test]
fn empty_invalid_and_unknown_windows_do_not_draw() {
    assert!(matches!(
        IndexedSentences::build(metadata(), vec![("b".into(), category(&[]))]),
        Err(IndexError::Empty)
    ));
    let index = fixture();
    for (range, keys) in [
        (
            DEFAULT_LENGTHS,
            vec!["b".into(), "abc".into(), "unknown".into()],
        ),
        (Lengths { min: 50, max: 1000 }, vec![]),
        (
            Lengths {
                min: 0,
                max: usize::MAX,
            },
            vec![],
        ),
        (Lengths { min: 31, max: 30 }, vec![]),
    ] {
        assert!(
            index
                .pick(range, &keys, |_| unreachable!("no candidate"))
                .is_none()
        );
    }
}

#[test]
fn each_nonempty_category_gets_one_vote_before_choosing_a_row() {
    let index = fixture();
    assert_eq!(index.total, 5);
    for (i, ids) in [vec!["1", "2"], vec!["4"]].iter().enumerate() {
        for (j, id) in ids.iter().enumerate() {
            let mut draws = [(2, i), (ids.len(), j)].into_iter();
            let hit = index
                .pick(DEFAULT_LENGTHS, &[], |n| {
                    let (expected, draw) = draws.next().expect("two draws");
                    assert_eq!(n, expected);
                    draw
                })
                .expect("cached window");
            assert_eq!(hit.json, *id);
            assert!(draws.next().is_none());
        }
    }
    let hit = index
        .pick(Lengths { min: 31, max: 31 }, &["abc".into()], |_| 0)
        .expect("long key");
    assert_eq!(hit.json, "5");
}

#[test]
fn repeated_keys_keep_their_order_and_weight_across_the_inline_limit() {
    let index = fixture();
    for count in [16, 17, 64] {
        let keys: Vec<_> = (0..count)
            .map(|i| ["a", "诗", "a", "missing", "b"][i % 5].to_owned())
            .collect();
        let mut hits = HashMap::new();
        let votes: Vec<_> = keys
            .iter()
            .filter(|k| matches!(k.as_str(), "a" | "诗"))
            .collect();
        for (i, key) in votes.iter().enumerate() {
            let mut draws = [i, 0].into_iter();
            let row = index
                .pick(DEFAULT_LENGTHS, &keys, |n| {
                    if draws.len() == 2 {
                        assert_eq!(n, votes.len());
                    }
                    draws.next().expect("two draws")
                })
                .expect("valid key");
            assert_eq!(row.json, if key.as_str() == "诗" { "4" } else { "1" });
            *hits.entry(key.as_str()).or_insert(0) += 1;
        }
        assert_eq!(hits["a"], keys.iter().filter(|s| s.as_str() == "a").count());
        let repeated = vec![String::from("诗"); count];
        let mut draws = [count, 1].into_iter();
        assert!(
            index
                .pick(DEFAULT_LENGTHS, &repeated, |n| {
                    assert_eq!(Some(n), draws.next());
                    0
                })
                .is_some()
        );
    }
}
