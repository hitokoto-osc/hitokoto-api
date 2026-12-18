use std::sync::Arc;

use axum::Router;
use axum::extract::FromRef;

use tokio::sync::watch;

use super::error::HttpError;
use super::status::{StatusState, SystemSample};
use super::{middleware, ping, sentence, status};
use crate::requests::{Counters, Summary};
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
    reader: Reader,
    api_name: String,
    compress: bool,
    dev: bool,
    counters: Arc<Counters>,
    summary: watch::Receiver<Arc<Summary>>,
    sampler: watch::Receiver<Arc<SystemSample>>,
) -> Router {
    let state = AppState {
        status: StatusState::new(reader, api_name, summary, sampler),
    };
    let app = sentence::router()
        .merge(ping::router())
        .merge(status::router(dev))
        .method_not_allowed_fallback(|| async { HttpError::Method })
        .fallback(|| async { HttpError::NotFound })
        .with_state(state);
    middleware::apply(app, counters, compress)
}
