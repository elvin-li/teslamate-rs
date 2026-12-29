//! HTTP security headers, CSRF origin guard, Basic/Bearer auth, and Gzip JSON middleware
//! extracted from `web.rs`.

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures_util::stream;

use crate::actor::AppState;

pub(crate) const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https://tile.openstreetmap.org https://*.tile.openstreetmap.org https://webrd01.is.autonavi.com https://webrd02.is.autonavi.com https://webrd03.is.autonavi.com https://webrd04.is.autonavi.com; font-src 'self' data:; connect-src 'self'; worker-src 'self'; manifest-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self'";

pub(crate) async fn security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    if resp.status() != StatusCode::SWITCHING_PROTOCOLS {
        let headers = resp.headers_mut();
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CONTENT_SECURITY_POLICY),
        );
        headers.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
        headers.insert(
            axum::http::header::HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("camera=(), microphone=(), geolocation=(), payment=()"),
        );
    }
    resp
}

pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    static CT_EQ_KEY: std::sync::LazyLock<ring::hmac::Key> = std::sync::LazyLock::new(|| {
        ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"teslamate-rs-basic-auth")
    });
    let tag = ring::hmac::sign(&CT_EQ_KEY, a);
    ring::hmac::verify(&CT_EQ_KEY, b, tag.as_ref()).is_ok()
}

pub(crate) fn extract_header_authority(raw: &str, default_port: Option<u16>) -> Option<(String, Option<u16>)> {
    let last = raw.rsplit(',').next()?.trim();
    if last.is_empty() {
        return None;
    }
    if last.contains("://") {
        let u = url::Url::parse(last).ok()?;
        let host = u
            .host_str()?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_ascii_lowercase();
        return Some((host, u.port().or(default_port)));
    }
    if let Some(after_bracket) = last.strip_prefix('[') {
        let (ipv6, rest) = after_bracket.split_once(']')?;
        let port = if rest.is_empty() {
            default_port
        } else {
            let p_str = rest.strip_prefix(':')?;
            Some(p_str.trim().parse::<u16>().ok()?)
        };
        return Some((ipv6.to_ascii_lowercase(), port));
    }
    if let Some((host_part, port_part)) = last.rsplit_once(':') {
        if host_part.contains(':') {
            return Some((last.to_ascii_lowercase(), default_port));
        }
        let port = port_part.trim().parse::<u16>().ok()?;
        return Some((host_part.trim().to_ascii_lowercase(), Some(port)));
    }
    Some((last.to_ascii_lowercase(), default_port))
}

fn rightmost_header_value<'a>(
    headers: &'a axum::http::HeaderMap,
    name: &str,
) -> Option<&'a str> {
    headers
        .get_all(name)
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
}

fn forwarded_param(raw: &str, key: &str) -> Option<String> {
    let last = raw.rsplit(',').next()?.trim();
    for part in last.split(';') {
        if let Some((k, v)) = part.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            let v = v.trim().trim_matches('"').trim();
            if !v.is_empty() {
                return Some(v.to_owned());
            }
        }
    }
    None
}

pub(crate) async fn same_origin_csrf_guard(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let is_state_changing = matches!(
        req.method(),
        &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE
    );
    let is_ws = req.uri().path() == "/ws/live";
    if is_state_changing || is_ws {
        let mut sfs_same_origin = false;
        if let Some(sfs_val) = req.headers().get("sec-fetch-site") {
            let Ok(sfs) = sfs_val.to_str() else {
                return (StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header").into_response();
            };
            match sfs.trim().to_ascii_lowercase().as_str() {
                "cross-site" => {
                    return (StatusCode::FORBIDDEN, "Cross-site request blocked").into_response();
                }
                "same-site" => {
                    return (StatusCode::FORBIDDEN, "Cross-origin request blocked").into_response();
                }
                "same-origin" => {
                    if req.headers().get(header::ORIGIN).is_none() {
                        return next.run(req).await;
                    }
                    sfs_same_origin = true;
                }
                "none" => {}
                _ => {
                    return (StatusCode::FORBIDDEN, "Invalid Sec-Fetch-Site header")
                        .into_response();
                }
            }
        }
        if let Some(origin_val) = req.headers().get(header::ORIGIN) {
            let Ok(origin_raw) = origin_val.to_str() else {
                return (StatusCode::FORBIDDEN, "Invalid Origin header").into_response();
            };
            let origin_parsed = url::Url::parse(origin_raw.trim()).ok().and_then(|u| {
                let host = u
                    .host_str()?
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .to_ascii_lowercase();
                let is_https = match u.scheme() {
                    "http" | "ws" => false,
                    "https" | "wss" => true,
                    _ => return None,
                };
                let default_port = if is_https { 443 } else { 80 };
                let port = u.port().or(Some(default_port));
                Some(((host, port), is_https, default_port))
            });
            let Some((origin_auth, origin_https, origin_default_port)) = origin_parsed else {
                return (StatusCode::FORBIDDEN, "Invalid Origin header").into_response();
            };
            let forwarded_hdr = rightmost_header_value(req.headers(), "forwarded");
            // Reverse proxies such as fnOS / FN Connect rewrite Host, strip the
            // public port, or convey the public authority via X-Forwarded-* or
            // RFC 7239 Forwarded. Treat the request as proxied when any of those
            // headers are present so same-origin browser requests still pass.
            let proxy_headers_present = [
                "x-forwarded-host",
                "x-forwarded-port",
                "x-forwarded-proto",
                "x-forwarded-for",
                "forwarded",
                "x-real-ip",
                "x-original-host",
            ]
            .iter()
            .any(|name| req.headers().contains_key(*name));
            let trust_proxy_for_csrf = state.config.trust_proxy_headers
                || state.config.http_unix_socket().is_some()
                || proxy_headers_present;
            let fwd_proto_https = if trust_proxy_for_csrf {
                let xfp = rightmost_header_value(req.headers(), "x-forwarded-proto")
                    .and_then(|s| s.rsplit(',').next());
                let forwarded_proto = forwarded_hdr.and_then(|h| forwarded_param(h, "proto"));
                xfp.or(forwarded_proto.as_deref())
                    .and_then(|p| match p.trim().to_ascii_lowercase().as_str() {
                        "https" | "wss" => Some(true),
                        "http" | "ws" => Some(false),
                        _ => None,
                    })
            } else {
                None
            };
            if let Some(expected_https) = fwd_proto_https
                && origin_https != expected_https
            {
                return (StatusCode::FORBIDDEN, "Cross-scheme request blocked").into_response();
            }
            let expected_default_port = fwd_proto_https
                .map(|h| if h { 443 } else { 80 })
                .unwrap_or(origin_default_port);
            let fwd_port = if trust_proxy_for_csrf {
                rightmost_header_value(req.headers(), "x-forwarded-port")
                    .and_then(|s| s.rsplit(',').next())
                    .and_then(|p| p.trim().parse::<u16>().ok())
            } else {
                None
            };
            let mut authority_candidates: Vec<String> = Vec::new();
            if trust_proxy_for_csrf {
                if let Some(h) = rightmost_header_value(req.headers(), "x-forwarded-host") {
                    authority_candidates.push(h.to_owned());
                }
                if let Some(h) = forwarded_hdr.and_then(|h| forwarded_param(h, "host")) {
                    authority_candidates.push(h);
                }
                if let Some(h) = rightmost_header_value(req.headers(), "x-original-host") {
                    authority_candidates.push(h.to_owned());
                }
            }
            if let Some(h) = rightmost_header_value(req.headers(), header::HOST.as_str()) {
                authority_candidates.push(h.to_owned());
            }
            let mut allowed = false;
            'candidates: for raw in &authority_candidates {
                let Some((cand_host, explicit_port)) = extract_header_authority(raw, None) else {
                    continue;
                };
                if cand_host != origin_auth.0 {
                    continue;
                }
                match explicit_port {
                    Some(port) => {
                        if Some(port) == origin_auth.1 {
                            allowed = true;
                            break 'candidates;
                        }
                    }
                    None => {
                        if let Some(fp) = fwd_port {
                            if Some(fp) == origin_auth.1 {
                                allowed = true;
                                break 'candidates;
                            }
                        } else if sfs_same_origin || proxy_headers_present {
                            // The proxy stripped the public port from Host, or the
                            // browser explicitly marked the request same-origin.
                            allowed = true;
                            break 'candidates;
                        } else if Some(expected_default_port) == origin_auth.1 {
                            allowed = true;
                            break 'candidates;
                        }
                    }
                }
            }
            if !allowed && sfs_same_origin && proxy_headers_present {
                // Some proxies fully rewrite Host without forwarding the original
                // hostname; a browser same-origin Sec-Fetch-Site cannot be forged
                // by a cross-site attacker, so trust it for proxied requests.
                allowed = true;
            }
            if !allowed {
                return (StatusCode::FORBIDDEN, "Cross-origin request blocked").into_response();
            }
        }
    }
    next.run(req).await
}

pub(crate) fn unauthorized_response() -> Response {
    Response::builder()
        .status(StatusCode::UNAUTHORIZED)
        .header(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"TeslaMate-RS\", charset=\"UTF-8\""),
        )
        .body(Body::from("Unauthorized"))
        .unwrap()
}

pub(crate) async fn optional_basic_auth(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_owned();
    let method = req.method().clone();
    if matches!(
        path.as_str(),
        "/health"
            | "/health/ready"
            | "/api/health"
            | "/api/health/ready"
            | "/api/auth/pair/redeem"
            | "/mcp"
            | "/sw.js"
    ) {
        return next.run(req).await;
    }

    // Check Bearer device token first (enforced even if Basic Auth is unset)
    let auth_hdr = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    if let Some(ref raw_hdr) = auth_hdr
        && crate::device_auth::has_bearer_scheme(raw_hdr)
    {
        let Some(bearer) = crate::device_auth::extract_bearer_token(raw_hdr) else {
            return unauthorized_response();
        };
        let prefs = state.feature_prefs.read().await.clone();
        if !prefs.device_tokens_enabled {
            return (StatusCode::FORBIDDEN, "Device tokens disabled").into_response();
        }
        let hash = crate::device_auth::sha256_hex(bearer.as_bytes());
        let verified = if let Some((tid, scope)) = state.verified_tokens.get(&hash) {
            Some((tid, scope))
        } else {
            match tm_db::extensions::verify_device_token_hash(&state.pool, &hash).await {
                Ok(Some((tid, _, scope))) => {
                    state.verified_tokens.insert(hash, tid, scope.clone());
                    Some((tid, scope))
                }
                Ok(None) => None,
                Err(e) => {
                    tracing::warn!(error = %e, "device token verification DB query failed");
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Database temporarily unavailable",
                    )
                        .into_response();
                }
            }
        };
        match verified {
            Some((token_id, scope)) => {
                if !crate::device_auth::is_allowed_for_token(
                    &method,
                    &path,
                    &scope,
                    prefs.mcp_enabled,
                ) {
                    return (StatusCode::FORBIDDEN, "Token scope denied").into_response();
                }
                req.extensions_mut()
                    .insert(crate::device_auth::AuthPrincipal::ReadOnlyToken {
                        token_id,
                        scope,
                    });
                return next.run(req).await;
            }
            None => return unauthorized_response(),
        }
    }

    let Some(expected_pass) = state
        .config
        .auth_password
        .as_deref()
        .filter(|s| !s.is_empty())
    else {
        req.extensions_mut()
            .insert(crate::device_auth::AuthPrincipal::Admin);
        return next.run(req).await;
    };

    let Some(auth_val) = auth_hdr.as_deref() else {
        return unauthorized_response();
    };
    if auth_val.len() < 6 || !auth_val.as_bytes()[..6].eq_ignore_ascii_case(b"basic ") {
        return unauthorized_response();
    }
    let b64 = &auth_val[6..];

    use base64::Engine as _;
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) else {
        return unauthorized_response();
    };
    let Some(colon) = decoded.iter().position(|&b| b == b':') else {
        return unauthorized_response();
    };
    let user = &decoded[..colon];
    let pass = &decoded[colon + 1..];

    let expected_user = if state.config.auth_username.trim().is_empty() {
        "admin"
    } else {
        state.config.auth_username.as_str()
    };
    let user_ok = ct_eq(user, expected_user.as_bytes());
    let pass_ok = ct_eq(pass, expected_pass.as_bytes());
    if user_ok & pass_ok {
        req.extensions_mut()
            .insert(crate::device_auth::AuthPrincipal::Admin);
        next.run(req).await
    } else {
        unauthorized_response()
    }
}

pub(crate) async fn compress_api_json(req: Request, next: Next) -> Response {
    let path = req.uri().path();
    let accepts_gzip = crate::assets::header_accepts_encoding(req.headers(), "gzip");
    let eligible = accepts_gzip
        && path.starts_with("/api/")
        && !path.ends_with("/download")
        && !path.ends_with("/gpx")
        && !path.ends_with(".csv");

    let mut res = next.run(req).await;
    if !eligible
        || res.status() != StatusCode::OK
        || res.headers().contains_key(header::CONTENT_ENCODING)
    {
        return res;
    }

    let is_json = res
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/json"));
    if !is_json {
        return res;
    }

    const MAX_COMPRESS_BYTES: usize = 4 * 1024 * 1024;
    let cl_hint = res
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<usize>().ok());
    if let Some(cl) = cl_hint
        && cl > MAX_COMPRESS_BYTES
    {
        return res;
    }

    let body = std::mem::replace(res.body_mut(), Body::empty());
    let mut body_stream = body.into_data_stream();
    let mut buf = Vec::with_capacity(cl_hint.unwrap_or(0).min(64 * 1024));
    while let Some(chunk_res) = futures_util::StreamExt::next(&mut body_stream).await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(_) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "failed to read response body",
                )
                    .into_response();
            }
        };
        if buf.len().saturating_add(chunk.len()) > MAX_COMPRESS_BYTES {
            // Exceeds compression cap: stream the prefix + current chunk + remainder uncompressed
            // instead of returning HTTP 500 on a valid large JSON response.
            let prefix = Bytes::from(buf);
            let combined = futures_util::StreamExt::chain(
                stream::iter([Ok::<Bytes, axum::Error>(prefix), Ok(chunk)]),
                body_stream,
            );
            *res.body_mut() = Body::from_stream(combined);
            return res;
        }
        buf.extend_from_slice(&chunk);
    }
    buf.shrink_to_fit();
    let raw = Bytes::from(buf);
    if raw.len() < 1024 {
        *res.body_mut() = Body::from(raw);
        return res;
    }
    res.headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    let raw_len = raw.len();
    let (raw, gz_opt) = if raw_len >= 16 * 1024 {
        match tokio::task::spawn_blocking(move || {
            let gz = crate::grafana_store::gzip_bytes_fast(&raw).ok();
            (raw, gz)
        })
        .await
        {
            Ok(pair) => pair,
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, "compression task failed")
                    .into_response();
            }
        }
    } else {
        let gz = crate::grafana_store::gzip_bytes_fast(&raw).ok();
        (raw, gz)
    };
    if raw_len >= 16 * 1024 {
        crate::grafana_store::mark_allocator_dirty();
    }
    if let Some(gz) = gz_opt
        && gz.len() < raw_len
    {
        let headers = res.headers_mut();
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        if let Ok(len_val) = HeaderValue::from_str(&gz.len().to_string()) {
            headers.insert(header::CONTENT_LENGTH, len_val);
        }
        *res.body_mut() = Body::from(gz);
    } else {
        *res.body_mut() = Body::from(raw);
    }
    res
}
