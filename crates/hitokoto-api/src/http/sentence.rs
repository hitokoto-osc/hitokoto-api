use axum::extract::State;
use axum::{Router, routing};
use rand::RngExt;

use super::error::HttpError;
use super::query::Query;
use super::response::SentenceResponse;
use super::routes::AppState;
use crate::snapshot::Reader;

pub(super) fn router() -> Router<AppState> {
    Router::new().route(super::paths::SENTENCE, routing::any(sentence))
}

async fn sentence(
    State(reader): State<Reader>,
    query: Query,
) -> Result<SentenceResponse, HttpError> {
    #[cfg(feature = "sentry")]
    let _scope = crate::reporting::enter(crate::reporting::Site::Sentence);
    if query.lengths.max < query.lengths.min {
        return Err(HttpError::Range {
            query: Box::new(query),
        });
    }
    reader.read(|index| {
        let mut rng = rand::rng();
        let row = index.pick(query.lengths, &query.keys, |n| rng.random_range(0..n));
        match row {
            Some(row) => Ok(SentenceResponse::new(row, query)),
            None => Err(HttpError::NoMatch {
                query: Box::new(query),
            }),
        }
    })
}
