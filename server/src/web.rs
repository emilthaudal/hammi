//! How the server answers HTTP: the API, the built web app, and the headers on both.

use std::time::Duration;

use axum::extract::Request;
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::Router;
use tower_http::compression::predicate::{NotForContentType, Predicate, SizeAbove};
use tower_http::compression::CompressionLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::{api, Shared};

/// A hung request is answered with a 503, so it can't hold on to a database connection.
const API_TIMEOUT: Duration = Duration::from_secs(30);
/// Responses smaller than this are not worth compressing.
const COMPRESS_ABOVE: u64 = 1024;

pub fn app(state: Shared, static_dir: &str) -> Router {
    let spa = ServeDir::new(static_dir).fallback(ServeFile::new(format!("{static_dir}/index.html")));
    api::router(state)
        .layer(TimeoutLayer::with_status_code(StatusCode::SERVICE_UNAVAILABLE, API_TIMEOUT))
        // Vite puts a content hash in these names. A missing one is a 404, never index.html.
        .nest_service("/assets", ServeDir::new(format!("{static_dir}/assets")))
        .fallback_service(spa)
        .layer(middleware::from_fn(headers))
        .layer(CompressionLayer::new().compress_when(SizeAbove::new(COMPRESS_ABOVE).and(NotForContentType::IMAGES)))
        .layer(TraceLayer::new_for_http())
}

async fn headers(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let api = path.starts_with("/api/");
    let asset = path.starts_with("/assets/");
    let mut res = next.run(req).await;
    let found = res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED;
    let headers = res.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'; object-src 'none'"),
    );
    if !api {
        let cache = if asset && found { "public, max-age=31536000, immutable" } else { "no-cache" };
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    }
    res
}
