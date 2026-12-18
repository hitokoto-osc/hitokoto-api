use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use encoding_rs::{EncoderResult, GBK};
use serde_json::{Value, json};

use super::query::{Encoding, Query};
use crate::sentence_bundle::Row;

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
    if query.invalid_charset {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            json!({
                "name": "TypeError",
                "message": "ctx.query.charset.toLocaleLowerCase is not a function",
                "status": 500,
            }),
        );
    }
    if let Some(callback) = &query.callback {
        let body = as_text(&data);
        let argument = if is_object {
            body.to_owned()
        } else {
            json!(body).to_string()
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

pub(super) fn error(status: StatusCode, body: Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        body.to_string(),
    )
        .into_response()
}

pub(super) fn object(status: StatusCode, body: Value, query: &Query) -> Response {
    render(status, JSON, body.to_string().into(), true, query)
}

pub(super) fn sentence(row: &Row, query: &Query) -> Response {
    let (mime, data) = match query.encoding {
        Encoding::Json => (JSON, row.json.clone()),
        Encoding::Text => (TEXT, row.text.clone()),
        Encoding::JavaScript => {
            let text = json!(as_text(&row.text));
            let select = json!(query.select);
            let script = format!(
                "(function hitokoto(){{var hitokoto={text};\
                 var dom=document.querySelector({select});\
                 Array.isArray(dom)?dom[0].innerText=hitokoto:dom.innerText=hitokoto;}})()"
            );
            (JS, script.into())
        }
    };
    render(StatusCode::OK, mime, data, false, query)
}

#[cfg(test)]
mod tests {
    #[test]
    fn gbk_replaces_each_unmappable_scalar_once() {
        assert_eq!(super::gbk("a🐱猫🐱b"), b"a?\xc3\xa8?b");
    }
}
