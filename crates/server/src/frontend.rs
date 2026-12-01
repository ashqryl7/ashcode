use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../frontend/dist"]
struct FrontendAssets;

pub async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');

    if path.starts_with("api/") {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }

    if !path.is_empty() {
        if let Some(file) = FrontendAssets::get(path) {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            let mut builder = Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref());

            if path == "sw.js" {
                builder = builder
                    .header(
                        header::CACHE_CONTROL,
                        HeaderValue::from_static("no-cache, no-store, must-revalidate"),
                    )
                    .header(header::PRAGMA, HeaderValue::from_static("no-cache"))
                    .header(header::EXPIRES, HeaderValue::from_static("0"));
            } else if path.starts_with("assets/") {
                builder = builder.header(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("public, max-age=31536000, immutable"),
                );
            } else if path == "index.html" || path == "manifest.json" {
                builder = builder.header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            } else if path.starts_with("icons/") || path.contains("favicon") {
                builder = builder.header(
                    header::CACHE_CONTROL,
                    HeaderValue::from_static("no-cache, must-revalidate"),
                );
            }

            return builder.body(Body::from(file.data.into_owned())).unwrap();
        }
    }

    match FrontendAssets::get("index.html") {
        Some(index) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header(header::CACHE_CONTROL, HeaderValue::from_static("no-store"))
            .body(Body::from(index.data.into_owned()))
            .unwrap(),
        None => (
            StatusCode::OK,
            "Frontend not built yet. Run pnpm --filter frontend build.",
        )
            .into_response(),
    }
}
