use std::collections::HashMap;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;

use super::error::HttpError;
use crate::index::{DEFAULT_LENGTHS, Lengths, MAX_LENGTH};

#[derive(Clone, Copy, Debug)]
pub(super) enum Encoding {
    Json,
    Text,
    JavaScript,
}

#[derive(Debug)]
pub(super) struct Query {
    pub(super) keys: Vec<String>,
    pub(super) lengths: Lengths,
    pub(super) encoding: Encoding,
    pub(super) select: String,
    pub(super) callback: Option<String>,
    pub(super) gbk: bool,
    pub(super) coverage: bool,
    pub(super) invalid_charset: bool,
}

// parseInt stops at the first non-digit (including the comma introduced
// by repeated parameters). Values over the HTTP cap only need a sentinel.
fn length(value: &str) -> usize {
    let text = value.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let text = text.strip_prefix('+').unwrap_or(text);
    let (text, base) = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (text, 10),
    };
    text.chars()
        .map_while(|c| c.to_digit(base))
        .fold(0, |n, d| {
            (n * base as usize + d as usize).min(MAX_LENGTH + 1)
        })
}

fn falsy(text: &str) -> bool {
    matches!(text, "" | "0" | "false" | "null" | "undefined")
}

impl Query {
    pub(super) fn parse(raw: &str) -> Self {
        let mut values: HashMap<String, Vec<String>> = HashMap::new();
        for (key, value) in form_urlencoded::parse(raw.as_bytes()) {
            values
                .entry(key.into_owned())
                .or_default()
                .push(value.into_owned());
        }
        let first = |key: &str| {
            values
                .get(key)
                .and_then(|v| v.first())
                .map_or("", String::as_str)
        };
        let min = length(first("min_length"));
        let max = length(first("max_length"));
        let max = if max > min && max <= MAX_LENGTH {
            max
        } else {
            DEFAULT_LENGTHS.max
        };
        let encoding = match values.get("encode").map(Vec::as_slice) {
            Some([s]) if s == "text" => Encoding::Text,
            Some([s]) if s == "js" => Encoding::JavaScript,
            _ => Encoding::Json,
        };
        let select = values
            .get("select")
            .filter(|v| !matches!(v.as_slice(), [s] if s == "null" || s == "undefined"))
            .map_or_else(|| ".hitokoto".to_owned(), |v| v.join(","));
        let callback = values
            .get("callback")
            .filter(|v| v.len() > 1 || !falsy(&v[0]))
            .map(|v| v.join(","));
        let charset = first("charset");
        let invalid_charset = values.get("charset").is_some_and(|v| v.len() > 1)
            || (!falsy(charset) && (charset == "true" || charset.parse::<i64>().is_ok()));
        let gbk = charset.eq_ignore_ascii_case("gbk");
        let coverage = first("coverage") == "1";
        let mut keys = values.remove("c").unwrap_or_default();
        if matches!(keys.as_slice(), [s] if falsy(s)) {
            keys.clear();
        }
        Self {
            keys,
            lengths: Lengths { min, max },
            encoding,
            select,
            callback,
            gbk,
            coverage,
            invalid_charset,
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Query {
    type Rejection = HttpError;
    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let query = Self::parse(parts.uri.query().unwrap_or_default());
        if query.invalid_charset {
            return Err(HttpError::Charset);
        }
        Ok(query)
    }
}

#[cfg(test)]
mod tests {
    use super::Query;

    #[test]
    fn applies_fallback_before_validating_range() {
        for (params, min, max) in [
            ("min_length=30&max_length=30", 30, 30),
            ("min_length=50&max_length=10", 50, 30),
            ("min_length=-1&max_length=1000", 0, 1000),
            ("min_length=%20%2B0x10px&max_length=1001", 16, 30),
            ("min_length=99999999999999999999", 1001, 30),
            ("min_length=12abc&min_length=97", 12, 30),
        ] {
            let lengths = Query::parse(params).lengths;
            assert_eq!((lengths.min, lengths.max), (min, max));
        }
    }
}
