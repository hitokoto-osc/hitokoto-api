use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use encoding_rs::{EncoderResult, GBK};
use serde::Serialize;

use super::query::{Encoding, Query};
use crate::index::Payload;

const JSON: &str = "application/json";
const TEXT: &str = "text/plain";
const JS: &str = "application/javascript";

fn gbk(text: &str) -> Vec<u8> {
    // encoding_rs's replacement API emits HTML numeric references. iconv-lite
    // uses a single ASCII question mark even for a supplementary character.
    let mut encoder = GBK.new_encoder();
    let mut data = Vec::with_capacity(text.len());
    let mut rest = text;
    loop {
        let (result, read) =
            encoder.encode_from_utf8_to_vec_without_replacement(rest, &mut data, true);
        rest = &rest[read..];
        match result {
            EncoderResult::InputEmpty => return data,
            EncoderResult::OutputFull => data.reserve(rest.len() + 16),
            EncoderResult::Unmappable(_) => data.push(b'?'),
        }
    }
}

fn as_text(data: &Bytes) -> &str {
    // Both buffers originate from UTF-8 Strings or serde_json::to_vec.
    str::from_utf8(data).expect("sentence buffers contain UTF-8")
}

fn render(
    status: StatusCode,
    mut mime: &str,
    mut data: Bytes,
    is_object: bool,
    query: &Query,
) -> Response {
    if let Some(callback) = &query.callback {
        let body = as_text(&data);
        let argument = if is_object {
            body.to_owned()
        } else {
            quoted(body)
        };
        data = format!(";{callback}({argument});")
            .replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
            .into();
        mime = "text/javascript";
    }
    let charset = if query.gbk {
        data = gbk(as_text(&data)).into();
        "gbk"
    } else {
        "utf-8"
    };
    (
        status,
        [(header::CONTENT_TYPE, format!("{mime}; charset={charset}"))],
        data,
    )
        .into_response()
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("serializing a string to memory cannot fail")
}

pub(super) struct JsonResponse<T> {
    body: T,
    // Axum calls IntoResponse after the handler's scope has returned.
    #[cfg(feature = "sentry")]
    origin: Option<crate::reporting::Stack>,
    query: Option<Query>,
    status: StatusCode,
}

impl<T> JsonResponse<T> {
    pub(super) fn new(body: T) -> Self {
        Self {
            body,
            #[cfg(feature = "sentry")]
            origin: crate::reporting::enabled().then(crate::reporting::Stack::current),
            query: None,
            status: StatusCode::OK,
        }
    }

    pub(super) fn with_query(mut self, query: Query) -> Self {
        self.query = Some(query);
        self
    }

    pub(super) fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }
}

impl<T: Serialize> IntoResponse for JsonResponse<T> {
    fn into_response(self) -> Response {
        let Ok(data) = serde_json::to_vec(&self.body) else {
            #[cfg(feature = "sentry")]
            if let Some(origin) = self.origin {
                use crate::reporting::{Classification, Site};
                return (
                    axum::Extension(Classification::Serialization(
                        origin.with_site(Site::Serialize),
                    )),
                    StatusCode::INTERNAL_SERVER_ERROR,
                )
                    .into_response();
            }
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        if let Some(query) = self.query {
            render(self.status, JSON, data.into(), true, &query)
        } else {
            (
                self.status,
                [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
                data,
            )
                .into_response()
        }
    }
}

/// The management listener serves only UTF-8 JSON, without JSONP or transcoding.
pub(super) struct NoStoreJson<T>(pub(super) T);

impl<T: Serialize> IntoResponse for NoStoreJson<T> {
    fn into_response(self) -> Response {
        let Ok(data) = serde_json::to_vec(&self.0) else {
            return StatusCode::INTERNAL_SERVER_ERROR.into_response();
        };
        (
            [
                (header::CONTENT_TYPE, JSON),
                (header::CACHE_CONTROL, "no-store"),
            ],
            data,
        )
            .into_response()
    }
}

/// Retain only the selected buffer when leaving the index reader.
pub(super) struct SentenceResponse {
    data: Bytes,
    query: Query,
}

impl SentenceResponse {
    pub(super) fn new(row: &Payload, query: Query) -> Self {
        let data = match query.encoding {
            Encoding::Json => row.json.clone(),
            Encoding::Text | Encoding::JavaScript => row.text.clone(),
        };
        Self { data, query }
    }
}

impl IntoResponse for SentenceResponse {
    fn into_response(self) -> Response {
        let Self { data, query } = self;
        let (mime, data) = match query.encoding {
            Encoding::Json => (JSON, data),
            Encoding::Text => (TEXT, data),
            Encoding::JavaScript => {
                let text = quoted(as_text(&data));
                let select = quoted(&query.select);
                let script = format!(
                    "(function hitokoto(){{var hitokoto={text};\
                     var dom=document.querySelector({select});\
                     Array.isArray(dom)?dom[0].innerText=hitokoto:dom.innerText=hitokoto;}})()"
                );
                (JS, script.into())
            }
        };
        render(StatusCode::OK, mime, data, false, &query)
    }
}

#[cfg(test)]
mod tests {
    use super::{IntoResponse, JsonResponse, NoStoreJson, StatusCode};
    use std::collections::BTreeMap;

    #[test]
    fn serialization_failure_is_a_sanitized_server_error() {
        let unsupported = BTreeMap::from([((1, 2), "private-marker")]);
        for response in [
            JsonResponse::new(&unsupported)
                .with_status(StatusCode::BAD_REQUEST)
                .into_response(),
            NoStoreJson(&unsupported).into_response(),
        ] {
            assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
            assert!(!response.headers().contains_key("content-type"));
        }
    }

    #[test]
    fn gbk_replaces_each_unmappable_scalar_once() {
        assert_eq!(super::gbk("a🐱猫🐱b"), b"a?\xc3\xa8?b");
    }
}
