use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use axum::Router;
use axum::extract::FromRef;

use super::error::HttpError;
use super::status::StatusState;
use super::{middleware, ping, sentence, status};
use crate::snapshot::Reader;

#[derive(Clone)]
pub(super) struct AppState {
    status: StatusState,
}

impl FromRef<AppState> for Reader {
    fn from_ref(state: &AppState) -> Self {
        state.status.reader.clone()
    }
}

impl FromRef<AppState> for StatusState {
    fn from_ref(state: &AppState) -> Self {
        state.status.clone()
    }
}

pub(crate) fn router(reader: Reader, api_name: String, compress: bool) -> Router {
    let total = Arc::new(AtomicU64::new(0));
    let state = AppState {
        status: StatusState::new(reader, api_name, Arc::clone(&total)),
    };
    let app = sentence::router()
        .merge(ping::router())
        .merge(status::router())
        .method_not_allowed_fallback(|| async { HttpError::Method })
        .fallback(|| async { HttpError::NotFound })
        .with_state(state);
    middleware::apply(app, total, compress)
}
