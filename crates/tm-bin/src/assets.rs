use std::io::Read;

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::Response;

include!(concat!(env!("OUT_DIR"), "/embedded_assets.rs"));

pub async fn serve_static(uri: Uri, req_headers: HeaderMap) -> Response {
    let req_path = uri.path();
    let target = if req_path == "/" || req_path.is_empty() {
        "/index.html"
    } else {
        req_path
    };

    let asset = ASSETS
        .iter()
        .find(|a| a.path == target)
        // SPA fallback for client routes (never for /assets/* or /api/*)
        .or_else(|| {
            if !target.starts_with("/assets/") && !target.starts_with("/api/") {
                ASSETS.iter().find(|a| a.path == "/index.html")
            } else {
                None
            }
        });

    let Some(asset) = asset else {
        return Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("Not Found"))
            .unwrap();
    };

    if let Some(inm) = req_headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok())
        && inm == asset.etag
    {
        return Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, HeaderValue::from_static(asset.etag))
            .body(Body::empty())
            .unwrap();
    }

    let accepts_br = req_headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|enc| enc.split(',').any(|p| p.trim().starts_with("br")));

    let cache_ctrl = if asset.immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-store, must-revalidate"
    };

    let builder = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, HeaderValue::from_static(asset.content_type))
        .header(header::CACHE_CONTROL, HeaderValue::from_static(cache_ctrl))
        .header(header::ETAG, HeaderValue::from_static(asset.etag));

    if !asset.compressed {
        builder.body(Body::from(asset.data)).unwrap()
    } else if accepts_br {
        builder
            .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
            .header(header::CONTENT_ENCODING, HeaderValue::from_static("br"))
            .body(Body::from(asset.data))
            .unwrap()
    } else {
        let mut raw = Vec::new();
        let mut dec = brotli::Decompressor::new(asset.data, 4096);
        let _ = dec.read_to_end(&mut raw);
        builder
            .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
            .body(Body::from(raw))
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_brotli_assets_stay_within_budget() {
        let total = std::hint::black_box(TOTAL_BROTLI_BYTES);
        assert!(total > 1024, "expected built web/dist assets, got {total} bytes");
        assert!(
            total <= 1024 * 1024,
            "Brotli assets exceeded 1 MB safety cap: {total} bytes"
        );
        assert!(ASSETS.iter().any(|a| a.path == "/index.html"));
    }
}
