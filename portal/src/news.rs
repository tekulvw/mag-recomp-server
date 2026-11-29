//! Independent, optional empty-news HTTP process. No portal state or outbound transport.
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, ensure};
use axum::Router;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};

const EMPTY_NEWS: &str = "<news format=\"1\"/>";

/// Register one canonical static index path; validate before the caller binds a socket.
pub fn router(index_path: &str) -> Result<Router> {
    let prefix = index_path.strip_suffix("/index.xml");
    ensure!(
        index_path.len() <= 256
            && prefix.is_some_and(|prefix| {
                prefix.is_empty()
                    || prefix.strip_prefix('/').is_some_and(|segments| {
                        segments.split('/').all(|segment| {
                            !segment.is_empty()
                                && segment
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                        })
                    })
            }),
        "invalid news index path: use canonical /prefix/index.xml (maximum 256 ASCII bytes)"
    );
    Ok(Router::new()
        .route(index_path, any(index))
        .route("/healthz", get(|| async { "ok\n" }))
        .with_state(Arc::<str>::from(index_path)))
}

async fn index(State(path): State<Arc<str>>, request: Request) -> Response {
    if request.uri().path() != path.as_ref() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if request.method() != Method::GET {
        return (StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "GET")]).into_response();
    }
    // Refuse advertised bodies without waiting for their bytes. The bounded read
    // below also protects the handler if another transport supplies an unframed body.
    if request.uri().query().is_some()
        || request.headers().contains_key(header::TRANSFER_ENCODING)
        || request
            .headers()
            .get(header::CONTENT_LENGTH)
            .is_some_and(|value| value != "0")
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !matches!(
        tokio::time::timeout(Duration::from_secs(2), to_bytes(request.into_body(), 0)).await,
        Ok(Ok(body)) if body.is_empty()
    ) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    (
        [
            (header::CONTENT_TYPE, "application/xml; charset=utf-8"),
            (header::CONTENT_LENGTH, "18"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        EMPTY_NEWS,
    )
        .into_response()
}
