use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tm_db::extensions::{get_or_init_vapid, list_push_subs, mark_push_sub_result};
use url::Url;

use crate::actor::AppState;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PushPayload {
    pub title: String,
    pub body: String,
    pub url: String,
    pub tag: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct PushDeliveryResult {
    pub sub_id: i32,
    pub ok: bool,
    pub status: Option<u16>,
    pub error: Option<String>,
}

struct ExactLen(usize);

impl KeyType for ExactLen {
    fn len(&self) -> usize {
        self.0
    }
}

fn hkdf_expand_vec(prk: &ring::hkdf::Prk, info: &[u8], out_len: usize) -> Result<Vec<u8>, String> {
    let info_slices = [info];
    let okm = prk
        .expand(&info_slices, ExactLen(out_len))
        .map_err(|_| "hkdf expand failed".to_owned())?;
    let mut out = vec![0u8; out_len];
    okm.fill(&mut out).map_err(|_| "hkdf fill failed".to_owned())?;
    Ok(out)
}

fn is_disallowed_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        // Shared Address Space / CGNAT 100.64.0.0/10 (Tailscale/Carrier NAT)
        || (o[0] == 100 && (o[1] & 0xC0) == 64)
        // IETF Protocol Assignments 192.0.0.0/24 & Benchmarking 198.18.0.0/15
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xFE) == 18)
        // Reserved class E 240.0.0.0/4
        || (o[0] & 0xF0) == 240
}

fn is_disallowed_ipv6(v6: Ipv6Addr) -> bool {
    if let Some(mapped_v4) = v6.to_ipv4_mapped() {
        return is_disallowed_ipv4(mapped_v4);
    }
    let seg0 = v6.segments()[0];
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        // Unique Local fc00::/7
        || (seg0 & 0xfe00) == 0xfc00
        // Link-Local Unicast fe80::/10
        || (seg0 & 0xffc0) == 0xfe80
        // Documentation 2001:db8::/32
        || (seg0 == 0x2001 && v6.segments()[1] == 0x0db8)
}

pub fn is_disallowed_push_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_ipv4(v4),
        IpAddr::V6(v6) => is_disallowed_ipv6(v6),
    }
}

/// Validates a Web Push endpoint URL to enforce HTTPS and block private/loopback/CGNAT/mapped-v6 SSRF targets.
pub fn validate_push_endpoint(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|e| format!("invalid endpoint URL: {e}"))?;
    if url.scheme() != "https" {
        return Err("push endpoint must use https://".to_owned());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("push endpoint must not contain credentials".to_owned());
    }
    let Some(host) = url.host_str() else {
        return Err("push endpoint missing host".to_owned());
    };
    let hl = host.trim_end_matches('.').to_ascii_lowercase();
    if hl.is_empty()
        || hl == "localhost"
        || hl.ends_with(".localhost")
        || hl.ends_with(".local")
        || hl.ends_with(".internal")
        || hl.ends_with(".lan")
        || hl.ends_with(".home.arpa")
    {
        return Err("push endpoint host not allowed".to_owned());
    }
    if let Ok(ip) = hl.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>()
        && is_disallowed_push_ip(ip)
    {
        return Err("push endpoint IP not allowed".to_owned());
    }
    Ok(url)
}

/// Resolves DNS for `url`, verifies every returned IP is a global public unicast IP,
/// and returns a redirect-disabled `reqwest::Client` pinned to the validated `SocketAddr`
/// to prevent DNS-rebinding and HTTP 302 redirect SSRF attacks.
async fn build_pinned_push_client(url: &Url) -> Result<reqwest::Client, String> {
    let host = url
        .host_str()
        .ok_or_else(|| "push endpoint missing host".to_owned())?;
    let port = url.port_or_known_default().unwrap_or(443);
    let clean_host = host.trim_start_matches('[').trim_end_matches(']');

    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(10));

    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        if is_disallowed_push_ip(ip) {
            return Err("push endpoint IP not allowed".to_owned());
        }
    } else {
        let addrs: Vec<SocketAddr> = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((clean_host, port)),
        )
        .await
        .map_err(|_| "push endpoint DNS lookup timed out".to_owned())?
        .map_err(|e| format!("push endpoint DNS lookup failed: {e}"))?
        .collect();

        if addrs.is_empty() {
            return Err("push endpoint DNS returned no addresses".to_owned());
        }
        for sa in &addrs {
            if is_disallowed_push_ip(sa.ip()) {
                return Err("push endpoint resolved to disallowed private/non-global IP".to_owned());
            }
        }
        builder = builder.resolve_to_addrs(clean_host, &addrs);
    }

    builder
        .build()
        .map_err(|e| format!("failed to build push HTTP client: {e}"))
}

/// Generates a P-256 VAPID keypair (`(pkcs8_der, uncompressed_public_key_b64url)`).
pub fn generate_vapid_keypair() -> Result<(Vec<u8>, String), String> {
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
        .map_err(|_| "vapid keygen failed".to_owned())?;
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng)
        .map_err(|_| "vapid key parse failed".to_owned())?;
    let pub_b64 = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    Ok((pkcs8.as_ref().to_vec(), pub_b64))
}

/// Builds an RFC 8292 `vapid t=<jwt>, k=<pub_b64url>` Authorization header value.
pub fn build_vapid_auth_header(
    pkcs8_der: &[u8],
    public_key_b64: &str,
    endpoint: &Url,
    subject: &str,
    now_unix: i64,
) -> Result<String, String> {
    let aud = match endpoint.port() {
        Some(p) => format!("{}://{}:{}", endpoint.scheme(), endpoint.host_str().unwrap_or(""), p),
        None => format!("{}://{}", endpoint.scheme(), endpoint.host_str().unwrap_or("")),
    };
    let header_b64 = URL_SAFE_NO_PAD.encode(r#"{"typ":"JWT","alg":"ES256"}"#);
    let claims = json!({
        "aud": aud,
        "exp": now_unix + 12 * 3600,
        "sub": subject,
    });
    let claims_b64 = URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
    let signing_input = format!("{header_b64}.{claims_b64}");

    let rng = SystemRandom::new();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8_der, &rng)
        .map_err(|_| "invalid stored VAPID PKCS#8 key".to_owned())?;
    let sig = pair
        .sign(&rng, signing_input.as_bytes())
        .map_err(|_| "VAPID JWT signing failed".to_owned())?;
    let sig_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());
    Ok(format!("vapid t={signing_input}.{sig_b64}, k={public_key_b64}"))
}

/// Encrypts `plaintext` per RFC 8291 (`aes128gcm` Content-Encoding) using the subscriber's
/// uncompressed 65-byte P-256 public key (`ua_public`) and 16-byte `auth_secret`.
pub fn encrypt_aes128gcm(
    ua_public: &[u8],
    auth_secret: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if ua_public.len() != 65 || ua_public[0] != 0x04 {
        return Err("subscriber p256dh key must be a 65-byte uncompressed P-256 point".to_owned());
    }
    if auth_secret.len() != 16 {
        return Err("subscriber auth secret must be 16 bytes".to_owned());
    }
    if plaintext.len() > 3800 {
        return Err("push payload exceeds RFC 8291 single-record limit".to_owned());
    }

    let rng = SystemRandom::new();
    let mut salt_bytes = [0u8; 16];
    rng.fill(&mut salt_bytes)
        .map_err(|_| "rng salt failed".to_owned())?;

    let as_priv = EphemeralPrivateKey::generate(&ECDH_P256, &rng)
        .map_err(|_| "ephemeral ECDH keygen failed".to_owned())?;
    let as_pub = as_priv
        .compute_public_key()
        .map_err(|_| "ephemeral public key compute failed".to_owned())?;
    let as_pub_bytes = as_pub.as_ref();

    let peer_pub = UnparsedPublicKey::new(&ECDH_P256, ua_public);
    let ecdh_secret: Vec<u8> = agree_ephemeral(as_priv, &peer_pub, |shared| shared.to_vec())
        .map_err(|_| "ECDH key agreement failed (invalid subscriber p256dh key)".to_owned())?;

    // Step 1: PRK_key = HKDF-Extract(salt = auth_secret, IKM = ecdh_secret)
    let prk_key = Salt::new(HKDF_SHA256, auth_secret).extract(&ecdh_secret);
    // key_info = "WebPush: info\0" || ua_public (65B) || as_public (65B)
    let mut key_info = Vec::with_capacity(14 + 65 + 65);
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(ua_public);
    key_info.extend_from_slice(as_pub_bytes);
    let ikm = hkdf_expand_vec(&prk_key, &key_info, 32)?;

    // Step 2: PRK = HKDF-Extract(salt = salt_bytes, IKM = ikm)
    let prk = Salt::new(HKDF_SHA256, &salt_bytes).extract(&ikm);
    let cek_bytes = hkdf_expand_vec(&prk, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce_bytes = hkdf_expand_vec(&prk, b"Content-Encoding: nonce\0", 12)?;

    let mut nonce_arr = [0u8; 12];
    nonce_arr.copy_from_slice(&nonce_bytes);

    // Record plaintext + 0x02 final-record delimiter
    let mut record = Vec::with_capacity(plaintext.len() + 1 + 16);
    record.extend_from_slice(plaintext);
    record.push(0x02);

    let unbound = UnboundKey::new(&AES_128_GCM, &cek_bytes)
        .map_err(|_| "AES-128-GCM key init failed".to_owned())?;
    let sealing = LessSafeKey::new(unbound);
    sealing
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce_arr), Aad::empty(), &mut record)
        .map_err(|_| "AES-128-GCM seal failed".to_owned())?;

    // Header: salt (16B) || rs (4B BE = 4096) || idlen (1B = 65) || keyid (65B as_public) || ciphertext
    let mut body = Vec::with_capacity(16 + 4 + 1 + 65 + record.len());
    body.extend_from_slice(&salt_bytes);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(as_pub_bytes.len() as u8);
    body.extend_from_slice(as_pub_bytes);
    body.extend_from_slice(&record);
    Ok(body)
}

/// Ensures a VAPID keypair exists in `private.tm_web_push_vapid` and returns its base64url public key.
pub async fn ensure_vapid_public_key(state: &AppState) -> Result<String, String> {
    let (_, pub_b64, _) = get_or_init_vapid(&state.pool, || {
        generate_vapid_keypair().map_err(tm_db::DbError::Config)
    })
    .await
    .map_err(|e| format!("vapid DB init failed: {e}"))?;
    Ok(pub_b64)
}

/// Dispatches an encrypted Web Push notification to all active subscriptions matching `car_id`
/// (or all active subscriptions if `car_id` is `None`).
pub async fn send_push_to_all(
    state: &AppState,
    car_id: Option<i16>,
    payload: &PushPayload,
    include_disabled_gate: bool,
) -> Vec<PushDeliveryResult> {
    if !include_disabled_gate && !state.feature_prefs.read().await.web_push_enabled {
        return Vec::new();
    }
    let Ok((pkcs8_der, pub_b64, subject)) = get_or_init_vapid(&state.pool, || {
        generate_vapid_keypair().map_err(tm_db::DbError::Config)
    })
    .await
    else {
        return Vec::new();
    };

    let Ok(subs) = list_push_subs(&state.pool).await else {
        return Vec::new();
    };
    let Ok(json_bytes) = serde_json::to_vec(payload) else {
        return Vec::new();
    };
    let pkcs8_arc = std::sync::Arc::new(pkcs8_der);
    let pub_b64_arc = std::sync::Arc::new(pub_b64);
    let subject_arc = std::sync::Arc::new(subject);
    let json_arc = std::sync::Arc::new(json_bytes);
    let now_unix = Utc::now().timestamp();
    let mut results = Vec::new();

    for sub in subs {
        if !sub.enabled {
            continue;
        }
        if let (Some(target_cid), Some(sub_cid)) = (car_id, sub.car_id)
            && target_cid != sub_cid
        {
            continue;
        }

        let url = match validate_push_endpoint(&sub.endpoint) {
            Ok(u) => u,
            Err(e) => {
                let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&e), false).await;
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(e),
                });
                continue;
            }
        };

        let push_client = match build_pinned_push_client(&url).await {
            Ok(c) => c,
            Err(e) => {
                let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&e), false).await;
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(e),
                });
                continue;
            }
        };

        let ua_pub = match URL_SAFE_NO_PAD.decode(sub.p256dh.trim()) {
            Ok(b) => b,
            Err(e) => {
                let msg = format!("bad p256dh: {e}");
                let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&msg), false).await;
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(msg),
                });
                continue;
            }
        };
        let auth = match URL_SAFE_NO_PAD.decode(sub.auth.trim()) {
            Ok(b) => b,
            Err(e) => {
                let msg = format!("bad auth: {e}");
                let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&msg), false).await;
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(msg),
                });
                continue;
            }
        };

        let pkcs8_c = std::sync::Arc::clone(&pkcs8_arc);
        let pub_b64_c = std::sync::Arc::clone(&pub_b64_arc);
        let subject_c = std::sync::Arc::clone(&subject_arc);
        let json_c = std::sync::Arc::clone(&json_arc);
        let url_c = url.clone();
        let crypto_res = tokio::task::spawn_blocking(move || -> Result<(Vec<u8>, String), (bool, String)> {
            let body = encrypt_aes128gcm(&ua_pub, &auth, &json_c).map_err(|e| (true, e))?;
            let auth_hdr = build_vapid_auth_header(&pkcs8_c, &pub_b64_c, &url_c, &subject_c, now_unix)
                .map_err(|e| (false, e))?;
            Ok((body, auth_hdr))
        })
        .await;

        let (body, auth_hdr) = match crypto_res {
            Ok(Ok(pair)) => pair,
            Ok(Err((mark_sub, e))) => {
                if mark_sub {
                    let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&e), false).await;
                }
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(e),
                });
                continue;
            }
            Err(e) => {
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(format!("push crypto task failed: {e}")),
                });
                continue;
            }
        };

        let resp = push_client
            .post(url)
            .header("Authorization", auth_hdr)
            .header("Content-Encoding", "aes128gcm")
            .header("Content-Type", "application/octet-stream")
            .header("TTL", "86400")
            .body(body)
            .send()
            .await;

        match resp {
            Ok(r) => {
                let status = r.status().as_u16();
                if r.status().is_success() {
                    let _ = mark_push_sub_result(&state.pool, sub.id, true, None, false).await;
                    results.push(PushDeliveryResult {
                        sub_id: sub.id,
                        ok: true,
                        status: Some(status),
                        error: None,
                    });
                } else {
                    let gone = status == 404 || status == 410;
                    let msg = format!("HTTP {status}");
                    let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&msg), gone).await;
                    results.push(PushDeliveryResult {
                        sub_id: sub.id,
                        ok: false,
                        status: Some(status),
                        error: Some(msg),
                    });
                }
            }
            Err(e) => {
                let msg = e.to_string();
                let _ = mark_push_sub_result(&state.pool, sub.id, false, Some(&msg), false).await;
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(msg),
                });
            }
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::ECDSA_P256_SHA256_FIXED;

    #[test]
    fn vapid_jwt_signature_verifies() {
        let (pkcs8, pub_b64) = generate_vapid_keypair().unwrap();
        let url = Url::parse("https://fcm.googleapis.com/fcm/send/abc").unwrap();
        let hdr = build_vapid_auth_header(&pkcs8, &pub_b64, &url, "mailto:test@example.com", 1_700_000_000).unwrap();
        assert!(hdr.starts_with("vapid t="));
        let jwt = hdr
            .strip_prefix("vapid t=")
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let parts: Vec<&str> = jwt.split('.').collect();
        assert_eq!(parts.len(), 3);
        let msg = format!("{}.{}", parts[0], parts[1]);
        let sig = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        let pub_bytes = URL_SAFE_NO_PAD.decode(&pub_b64).unwrap();
        let verifier = ring::signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &pub_bytes);
        verifier.verify(msg.as_bytes(), &sig).unwrap();
    }

    #[test]
    fn rfc8291_aes128gcm_frame_layout_and_ssrf_guard() {
        let rng = SystemRandom::new();
        let sub_priv = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let sub_pub = sub_priv.compute_public_key().unwrap();
        let mut auth = [0u8; 16];
        rng.fill(&mut auth).unwrap();

        let body = encrypt_aes128gcm(sub_pub.as_ref(), &auth, b"{\"title\":\"Charged\"}").unwrap();
        assert!(body.len() > 86 + 16);
        assert_eq!(u32::from_be_bytes([body[16], body[17], body[18], body[19]]), 4096);
        assert_eq!(body[20], 65);
        assert_eq!(body[21], 0x04);

        assert!(validate_push_endpoint("https://fcm.googleapis.com/fcm/send/xyz").is_ok());
        assert!(validate_push_endpoint("http://fcm.googleapis.com/fcm/send/xyz").is_err());
        assert!(validate_push_endpoint("https://localhost:8443/push").is_err());
        assert!(validate_push_endpoint("https://127.0.0.1/push").is_err());
        assert!(validate_push_endpoint("https://192.168.1.10/push").is_err());
        assert!(validate_push_endpoint("https://169.254.169.254/latest/meta-data").is_err());
        for bad_ip in [
            "100.64.0.1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "fe80::1",
            "fc00::1",
        ] {
            let ip: IpAddr = bad_ip.parse().unwrap();
            assert!(is_disallowed_push_ip(ip), "{bad_ip} must be blocked");
            let u = if ip.is_ipv6() {
                format!("{}://[{}]/push", "https", bad_ip)
            } else {
                format!("{}://{}/push", "https", bad_ip)
            };
            assert!(validate_push_endpoint(&u).is_err(), "{u} must be rejected");
        }
    }
}
