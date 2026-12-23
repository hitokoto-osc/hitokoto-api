use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::{Router, routing};

use super::routes::AppState;

// Original public/favicon.ico served by adapter/plugins.js in v1.8.0.
const ICON: &[u8] = include_bytes!("../../assets/favicon.ico");

pub(super) fn router() -> Router<AppState> {
    Router::new().route(
        "/favicon.ico",
        routing::get(|| async {
            #[cfg(feature = "sentry")]
            let _scope = crate::reporting::enter(crate::reporting::Site::Favicon);
            Favicon
        }),
    )
}

struct Favicon;

impl IntoResponse for Favicon {
    fn into_response(self) -> Response {
        (
            [
                (header::CONTENT_TYPE, "image/x-icon"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            ICON,
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use axum::body;
    use axum::response::IntoResponse;

    use super::{Favicon, ICON};

    #[tokio::test]
    async fn serves_the_embedded_icon_verbatim() {
        let response = Favicon.into_response();
        let bytes = body::to_bytes(response.into_body(), ICON.len())
            .await
            .unwrap();
        assert_eq!(bytes, ICON);
        assert_eq!(&bytes[..6], &[0, 0, 1, 0, 1, 0]);
    }
}
