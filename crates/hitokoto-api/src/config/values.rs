//! Environment sources are strings. Convert at the destination field so
//! unrelated settings never lose leading zeroes or change JSON type.
use std::str::FromStr;

use serde::{Deserialize, Deserializer, de};

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar<T> {
    Typed(T),
    Text(String),
}

impl<T: FromStr> Scalar<T> {
    fn number<E: de::Error>(self) -> Result<T, E> {
        match self {
            Self::Typed(value) => Ok(value),
            Self::Text(value) => value.parse().map_err(|_| E::custom("invalid integer")),
        }
    }
}

pub(super) fn number<'de, D, T>(input: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + FromStr,
{
    Scalar::deserialize(input)?.number()
}

pub(super) fn optional_number<'de, D, T>(input: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + FromStr,
{
    Option::<Scalar<T>>::deserialize(input)?
        .map(Scalar::number)
        .transpose()
}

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
