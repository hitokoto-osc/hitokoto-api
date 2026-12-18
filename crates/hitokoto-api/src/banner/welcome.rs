use std::io::{self, Write as _};
use std::net::SocketAddr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use chrono_tz::{Asia::Shanghai, Tz};
use rand::RngExt as _;
use serde::Deserialize;
use unicode_width::UnicodeWidthStr as _;

use super::{capabilities, render};
use crate::config::Config;
use crate::index::{DEFAULT_LENGTHS, IndexedSentences, Integrity};
use crate::snapshot::Reader;

pub(crate) struct Welcome {
    pub(super) dev: bool,
    pub(super) elapsed: Duration,
    pub(super) workers: usize,
    pub(super) compressed: bool,
    pub(super) addresses: Vec<SocketAddr>,
    pub(super) api: Option<String>,
    pub(super) bundle: String,
    pub(super) total: usize,
    pub(super) categories: usize,
    pub(super) integrity: Integrity,
    pub(super) updated: String,
    pub(super) last: String,
    pub(super) next: String,
    pub(super) schedule: String,
    pub(super) quote: Option<String>,
}

const CLASSIC: &str = "「我们一路奋战，不是为了改变世界，而是为了不让世界改变我们。」";
const FORMAT: &str = "%Y-%m-%d %H:%M:%S %:z";

fn safe(value: &str) -> bool {
    !value.trim().is_empty()
        && value.len() <= 512
        && !value.chars().any(|c| {
            c.is_control()
                || matches!(c,
                    '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
                    | '\u{2066}'..='\u{206f}' | '\u{feff}'
                )
        })
}

fn time(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&Shanghai).format(FORMAT).to_string())
        .unwrap_or_else(|| "unknown".into())
}

#[derive(Deserialize)]
struct Quote<'a> {
    hitokoto: &'a str,
    from: &'a str,
    r#type: &'a str,
}

fn candidate(index: &IndexedSentences, bytes: &[u8], columns: usize) -> Option<String> {
    if bytes.len() > 4096 {
        return None;
    }
    let row: Quote<'_> = serde_json::from_slice(bytes).ok()?;
    let category = index.meta.category_names.get(row.r#type)?;
    if ![row.hitokoto, row.from, row.r#type, category]
        .into_iter()
        .all(safe)
    {
        return None;
    }
    let line = format!("「{}」  — {}  [{category}]", row.hitokoto, row.from);
    (line.width() <= columns).then_some(line)
}

fn quote(
    index: &IndexedSentences,
    columns: usize,
    mut draw: impl FnMut(usize) -> usize,
) -> Option<String> {
    (0..3)
        .find_map(|_| {
            let row = index.pick(DEFAULT_LENGTHS, &[], &mut draw)?;
            candidate(index, &row.json, columns)
        })
        .or_else(|| (CLASSIC.width() <= columns).then(|| CLASSIC.to_owned()))
}

impl Welcome {
    /// Called only after all listeners have started and the ready event is enabled.
    /// Never keep a publication guard during terminal I/O.
    pub(crate) fn show(
        config: &Config,
        reader: &Reader,
        mut addresses: Vec<SocketAddr>,
        due: DateTime<Tz>,
        elapsed: Duration,
    ) {
        if config.json_logging || addresses.is_empty() {
            return;
        }
        let Some(layout) = capabilities::detect() else {
            return;
        };
        addresses.sort_by_key(|addr| !addr.ip().is_loopback());
        let card = reader.read(|index| {
            let meta = &index.meta;
            Self {
                dev: config.dev,
                elapsed,
                workers: tokio::runtime::Handle::current().metrics().num_workers(),
                compressed: config.server.compress_body,
                addresses,
                api: safe(&config.api_name).then(|| config.api_name.clone()),
                bundle: if safe(&meta.bundle_version) {
                    meta.bundle_version.clone()
                } else {
                    "unknown".into()
                },
                total: index.total,
                categories: meta.categories.len(),
                integrity: meta.integrity,
                updated: time(meta.updated_at),
                last: meta
                    .synced_at
                    .map_or_else(|| "unknown (recovered)".into(), time),
                next: due.format(FORMAT).to_string(),
                schedule: config
                    .sentences
                    .sync_cron
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                quote: if layout.wide && layout.unicode {
                    let mut rng = rand::rng();
                    quote(index, layout.columns, |n| rng.random_range(0..n))
                } else {
                    None
                },
            }
        });
        let frame = render::frame(&card, layout);
        // A broken terminal must never fail startup or trigger a second frame.
        let _ = io::stderr().lock().write_all(frame.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::safe;
    use crate::sentence_bundle::{IntegrityMode, SentenceBundle};
    use unicode_width::UnicodeWidthStr as _;

    #[tokio::test]
    async fn quote_uses_the_loaded_category_and_respects_columns() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/test-fixtures/bundle/v1.0.1");
        let mut index = SentenceBundle::open(&root, IntegrityMode::Required)
            .await
            .unwrap()
            .into_index()
            .await
            .unwrap();
        let row = r#"{"hitokoto":"一起去看星星吧。","type":"a","from":"未来日记"}"#;
        let line = "「一起去看星星吧。」  — 未来日记  [动画]";
        assert_eq!(
            super::candidate(&index, row.as_bytes(), line.width()).as_deref(),
            Some(line)
        );
        assert!(super::candidate(&index, row.as_bytes(), line.width() - 1).is_none());
        index.meta.category_names.clear();
        let mut draws = 0;
        let classic = super::quote(&index, 79, |_| {
            draws += 1;
            0
        });
        assert_eq!(draws, 6);
        assert_eq!(classic.as_deref(), Some(super::CLASSIC));
        assert_eq!(super::quote(&index, 12, |_| 0), None);
    }

    #[test]
    fn rejects_controls_and_bidirectional_overrides() {
        for bad in [
            "\x1b[2J",
            "a\r\n",
            "\u{009b}",
            "x\u{2028}y",
            "\u{2029}",
            "\u{202e}",
            "\u{2068}",
            "  ",
        ] {
            assert!(!safe(bad));
        }
        assert!(safe("一起去看星星吧。"));
        assert!(!safe(&"a".repeat(513)));
        assert_eq!(super::time(1796654644553), "2026-12-07 22:44:04 +08:00");
    }
}
