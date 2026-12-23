use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::error::{ApiError, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenPair {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_in: Option<u64>,
}

#[derive(Deserialize)]
struct OAuthRefreshResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
}

fn is_cn_token(token: &str) -> bool {
    is_cn_jwt(token) || token.starts_with("CN_") || token.starts_with("cn-")
}

/// Detects Tesla China (`auth.tesla.cn`) vs global (`auth.tesla.com`) from JWT `iss` claim or CN token prefix.
pub fn auth_base_for_token(token: &str) -> &'static str {
    if is_cn_token(token) {
        "https://auth.tesla.cn"
    } else {
        "https://auth.tesla.com"
    }
}

pub fn owner_base_for_token(token: &str) -> &'static str {
    if is_cn_token(token) {
        "https://owner-api.vn.cloud.tesla.cn"
    } else {
        "https://owner-api.teslamotors.com"
    }
}

pub fn stream_url_for_token(token: &str) -> &'static str {
    if is_cn_token(token) {
        "wss://streaming.vn.cloud.tesla.cn/streaming/"
    } else {
        "wss://streaming.vn.teslamotors.com/streaming/"
    }
}

pub fn token_region(access_token: &str, refresh_token: &str) -> &'static str {
    if is_cn_token(access_token) || is_cn_token(refresh_token) {
        "cn"
    } else {
        "global"
    }
}

pub fn jwt_expiry_unix(jwt: &str) -> Option<i64> {
    let claims = decode_jwt_claims(jwt)?;
    claims.get("exp")?.as_i64()
}

pub fn is_cn_jwt(jwt: &str) -> bool {
    let Some(claims) = decode_jwt_claims(jwt) else {
        return false;
    };
    claims
        .get("iss")
        .and_then(|v| v.as_str())
        .is_some_and(|iss| iss.contains("tesla.cn"))
}

fn decode_jwt_claims(jwt: &str) -> Option<serde_json::Value> {
    let payload_b64 = jwt.split('.').nth(1)?;
    let decoded = URL_SAFE_NO_PAD.decode(payload_b64.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&decoded).ok()
}

pub fn classify_refresh_error(status: u16, body: &str) -> ApiError {
    if matches!(status, 400 | 401 | 403)
        && (body.contains("invalid_grant") || body.contains("login_required"))
    {
        ApiError::Unauthorized
    } else {
        ApiError::OAuth(format!("HTTP {status}: {body}"))
    }
}

pub async fn refresh_access_token_with_region(
    client: &reqwest::Client,
    refresh_token: &str,
    access_token_hint: Option<&str>,
    region_hint: Option<&str>,
) -> Result<TokenPair> {
    let is_cn = access_token_hint.is_some_and(is_cn_token)
        || is_cn_token(refresh_token)
        || region_hint == Some("cn");
    let base = if is_cn {
        "https://auth.tesla.cn"
    } else {
        "https://auth.tesla.com"
    };
    let url = format!("{base}/oauth2/v3/token");

    let body = serde_json::json!({
        "grant_type": "refresh_token",
        "client_id": "ownerapi",
        "refresh_token": refresh_token,
        "scope": "openid email offline_access"
    });

    let resp = client
        .post(url)
        .header(reqwest::header::USER_AGENT, concat!("TeslaMate-RS/", env!("CARGO_PKG_VERSION")))
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(classify_refresh_error(status.as_u16(), &text));
    }

    let parsed: OAuthRefreshResponse = resp.json().await?;
    Ok(TokenPair {
        access_token: parsed.access_token,
        refresh_token: parsed
            .refresh_token
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| refresh_token.to_owned()),
        expires_in: parsed.expires_in,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cn_and_exp_from_jwt() {
        // {"iss":"https://auth.tesla.cn/oauth2/v3","exp":1900000000}
        let payload = "eyJpc3MiOiJodHRwczovL2F1dGgudGVzbGEuY24vb2F1dGgyL3YzIiwiZXhwIjoxOTAwMDAwMDAwfQ";
        let jwt = format!("hdr.{payload}.sig");
        assert!(is_cn_jwt(&jwt));
        assert_eq!(jwt_expiry_unix(&jwt), Some(1_900_000_000));
        assert_eq!(auth_base_for_token(&jwt), "https://auth.tesla.cn");
        assert_eq!(
            owner_base_for_token(&jwt),
            "https://owner-api.vn.cloud.tesla.cn"
        );
        assert_eq!(
            stream_url_for_token(&jwt),
            "wss://streaming.vn.cloud.tesla.cn/streaming/"
        );
        assert_eq!(token_region("", "CN_abc123"), "cn");
        assert_eq!(token_region("", "cn-abc123"), "cn");
        assert_eq!(token_region("", "NA_abc123"), "global");
        assert_eq!(
            stream_url_for_token("hdr.eyJpc3MiOiJodHRwczovL2F1dGgudGVzbGEuY29tIn0.sig"),
            "wss://streaming.vn.teslamotors.com/streaming/"
        );
        assert!(matches!(
            classify_refresh_error(400, r#"{"error":"invalid_grant"}"#),
            ApiError::Unauthorized
        ));
        assert!(matches!(
            classify_refresh_error(401, r#"{"error":"login_required"}"#),
            ApiError::Unauthorized
        ));
        assert!(matches!(
            classify_refresh_error(403, "cloudflare waf block"),
            ApiError::OAuth(_)
        ));
    }
}
