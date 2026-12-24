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

    let cache_ctrl = if asset.immutable {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };

    if let Some(inm) = req_headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok())
        && etag_matches(inm, asset.etag)
    {
        let mut not_mod = Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::CACHE_CONTROL, HeaderValue::from_static(cache_ctrl))
            .header(header::ETAG, HeaderValue::from_static(asset.etag));
        if asset.compressed {
            not_mod = not_mod.header(header::VARY, HeaderValue::from_static("Accept-Encoding"));
        }
        return not_mod.body(Body::empty()).unwrap();
    }

    let accepts_br = header_accepts_encoding(&req_headers, "br");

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
        let data: &'static [u8] = asset.data;
        let raw_res = if data.len() >= 16 * 1024 {
            tokio::task::spawn_blocking(move || {
                let mut raw = Vec::new();
                let mut dec = brotli::Decompressor::new(data, 4096);
                dec.read_to_end(&mut raw).map(|_| raw)
            })
            .await
            .ok()
            .and_then(Result::ok)
        } else {
            let mut raw = Vec::new();
            let mut dec = brotli::Decompressor::new(data, 4096);
            dec.read_to_end(&mut raw).ok().map(|_| raw)
        };
        let Some(raw) = raw_res else {
            return Response::builder()
                .status(StatusCode::INTERNAL_SERVER_ERROR)
                .body(Body::from("Asset decompression error"))
                .unwrap();
        };
        builder
            .header(header::VARY, HeaderValue::from_static("Accept-Encoding"))
            .body(Body::from(raw))
            .unwrap()
    }
}

pub fn header_accepts_encoding(headers: &HeaderMap, target: &str) -> bool {
    let Some(raw) = headers.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    accept_encoding_allows(raw, target)
}

fn accept_encoding_allows(raw: &str, target: &str) -> bool {
    let mut matched_explicit: Option<f32> = None;
    let mut wildcard_q: Option<f32> = None;
    for item in raw.split(',') {
        let mut parts = item.split(';').map(str::trim);
        let Some(coding) = parts.next() else {
            continue;
        };
        let mut q = 1.0_f32;
        for param in parts {
            if let Some(val) = param.strip_prefix("q=").or_else(|| param.strip_prefix("Q="))
                && let Ok(parsed) = val.trim().parse::<f32>()
            {
                q = parsed;
            }
        }
        if coding.eq_ignore_ascii_case(target) {
            matched_explicit = Some(q);
        } else if coding == "*" {
            wildcard_q = Some(q);
        }
    }
    matched_explicit.or(wildcard_q).is_some_and(|q| q > 0.0)
}

fn etag_matches(inm_header: &str, asset_etag: &str) -> bool {
    let trimmed = inm_header.trim();
    if trimmed == "*" {
        return true;
    }
    let norm_asset = asset_etag.strip_prefix("W/").unwrap_or(asset_etag);
    trimmed.split(',').any(|candidate| {
        let c = candidate.trim();
        let norm_c = c.strip_prefix("W/").unwrap_or(c);
        norm_c == norm_asset
    })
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

    #[test]
    fn respects_q_zero_in_accept_encoding_and_weak_etags() {
        assert!(accept_encoding_allows("gzip, deflate, br", "br"));
        assert!(accept_encoding_allows("br;q=0.8, gzip;q=1.0", "br"));
        assert!(!accept_encoding_allows("br;q=0, gzip", "br"));
        assert!(!accept_encoding_allows("br;q=0.000", "br"));
        assert!(accept_encoding_allows("*;q=0.5", "br"));
        assert!(!accept_encoding_allows("br;q=0, *;q=0.5", "br"));
        assert!(etag_matches(r#"W/"abc", "def""#, r#""abc""#));
    }

    #[tokio::test]
    async fn not_modified_304_includes_rfc9110_cache_and_vary_headers() {
        let index = ASSETS
            .iter()
            .find(|a| a.path == "/index.html")
            .expect("/index.html asset");
        let mut headers = HeaderMap::new();
        headers.insert(header::IF_NONE_MATCH, HeaderValue::from_static(index.etag));
        let resp = serve_static(Uri::from_static("/"), headers).await;
        assert_eq!(resp.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(
            resp.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
            Some("no-cache")
        );
        assert_eq!(
            resp.headers().get(header::ETAG).and_then(|v| v.to_str().ok()),
            Some(index.etag)
        );
        if index.compressed {
            assert_eq!(
                resp.headers().get(header::VARY).and_then(|v| v.to_str().ok()),
                Some("Accept-Encoding")
            );
        }

        if let Some(imm) = ASSETS.iter().find(|a| a.immutable) {
            let mut h2 = HeaderMap::new();
            h2.insert(header::IF_NONE_MATCH, HeaderValue::from_static(imm.etag));
            let uri: Uri = imm.path.parse().expect("valid asset uri");
            let r2 = serve_static(uri, h2).await;
            assert_eq!(r2.status(), StatusCode::NOT_MODIFIED);
            assert_eq!(
                r2.headers().get(header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
                Some("public, max-age=31536000, immutable")
            );
        }
    }
}
