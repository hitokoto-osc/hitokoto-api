use axum::Router;
use axum::extract::FromRef;

use super::error::HttpError;
use super::status::StatusState;
use super::{favicon, middleware, ping, sentence, status};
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

pub(crate) fn router(
    status: StatusState,
    compress: bool,
    dev: bool,
    traffic: middleware::Traffic,
) -> Router {
    let server_id = status.server_header.clone();
    let state = AppState { status };
    let app = sentence::router()
        .merge(favicon::router())
        .merge(ping::router())
        .merge(status::router(dev))
        .method_not_allowed_fallback(|| async { HttpError::Method })
        .fallback(|| async { HttpError::NotFound })
        .with_state(state);
    middleware::apply(app, traffic, compress, server_id)
}
