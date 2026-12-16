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

/// Detects Tesla China (`auth.tesla.cn`) vs global (`auth.tesla.com`) from JWT `iss` claim.
pub fn auth_base_for_token(token: &str) -> &'static str {
    if is_cn_jwt(token) {
        "https://auth.tesla.cn"
    } else {
        "https://auth.tesla.com"
    }
}

pub fn owner_base_for_token(token: &str) -> &'static str {
    if is_cn_jwt(token) {
        "https://owner-api.vn.cloud.tesla.cn"
    } else {
        "https://owner-api.teslamotors.com"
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
    let decoded = base64url_decode(payload_b64)?;
    serde_json::from_slice(&decoded).ok()
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

pub async fn refresh_access_token(
    client: &reqwest::Client,
    refresh_token: &str,
    access_token_hint: Option<&str>,
) -> Result<TokenPair> {
    let base = access_token_hint
        .map(auth_base_for_token)
        .unwrap_or("https://auth.tesla.com");
    let url = format!("{base}/oauth2/v3/token");

    let body = serde_json::json!({
        "grant_type": "refresh_token",
        "client_id": "ownerapi",
        "refresh_token": refresh_token,
        "scope": "openid email offline_access"
    });

    let resp = client.post(url).json(&body).send().await?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(ApiError::Unauthorized);
    }
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        return Err(ApiError::OAuth(format!("HTTP {status}: {text}")));
    }

    let parsed: OAuthRefreshResponse = resp.json().await?;
    Ok(TokenPair {
        access_token: parsed.access_token,
        refresh_token: parsed
            .refresh_token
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
    }
}
