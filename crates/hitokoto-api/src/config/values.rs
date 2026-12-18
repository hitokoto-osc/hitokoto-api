//! Environment sources are strings. Convert at the destination field so
//! unrelated settings never lose leading zeroes or change JSON type.
use serde::{Deserialize, Deserializer, de};
use serde_with::{As, DisplayFromStr, PickFirst, Same};

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar<T> {
    Typed(T),
    Text(String),
}

type Integer = PickFirst<(Same, DisplayFromStr)>;
pub(super) type Number = As<Integer>;
pub(super) type OptionalNumber = As<Option<Integer>>;

pub(super) fn boolean<'de, D: Deserializer<'de>>(input: D) -> Result<bool, D::Error> {
    match Scalar::deserialize(input)? {
        Scalar::Typed(flag) => Ok(flag),
        Scalar::Text(text) => match text.to_ascii_lowercase().as_str() {
            "true" | "1" => Ok(true),
            "false" | "0" => Ok(false),
            _ => Err(de::Error::custom("expected true, false, 1 or 0")),
        },
    }
}

/// YAML lists, JSON arrays in environment values and comma-separated names.
/// An explicit [] clears a lower-priority list. Never treat a malformed
/// array as a hostname or silently turn an invalid list into a wildcard.
pub(super) fn hosts<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<String>, D::Error> {
    match Scalar::deserialize(input)? {
        Scalar::Typed(list) => Ok(list),
        Scalar::Text(text) => {
            let text = text.trim();
            if text.starts_with('[') {
                return serde_json::from_str(text)
                    .map_err(|_| de::Error::custom("invalid host array"));
            }
            if text.is_empty() {
                return Ok(Vec::new());
            }
            if text.split(',').any(|host| host.trim().is_empty()) {
                return Err(de::Error::custom("empty host"));
            }
            Ok(text
                .split(',')
                .flat_map(str::split_whitespace)
                .map(str::to_owned)
                .collect())
        }
    }
}
