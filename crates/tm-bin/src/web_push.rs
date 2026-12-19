use std::net::IpAddr;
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

/// Validates a Web Push endpoint URL to enforce HTTPS and block private/loopback SSRF targets.
pub fn validate_push_endpoint(raw: &str) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|e| format!("invalid endpoint URL: {e}"))?;
    if url.scheme() != "https" {
        return Err("push endpoint must use https://".to_owned());
    }
    let Some(host) = url.host_str() else {
        return Err("push endpoint missing host".to_owned());
    };
    let hl = host.to_ascii_lowercase();
    if hl == "localhost" || hl.ends_with(".local") {
        return Err("push endpoint host not allowed".to_owned());
    }
    if let Ok(ip) = hl.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
        let disallowed = match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_broadcast()
            }
            IpAddr::V6(v6) => {
                v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00
            }
        };
        if disallowed {
            return Err("push endpoint IP not allowed".to_owned());
        }
    }
    Ok(url)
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

/// Builds an RFC 8292 `vapid t=<jwt>, k=<pub>` Authorization header.
pub fn build_vapid_auth_header(
    pkcs8_der: &[u8],
    public_key_b64: &str,
    endpoint: &Url,
    subject: &str,
    now_unix: i64,
) -> Result<String, String> {
    let origin = format!(
        "{}://{}",
        endpoint.scheme(),
        endpoint.host_str().unwrap_or_default()
    );
    let header_json = json!({ "typ": "JWT", "alg": "ES256" });
    let claims_json = json!({
        "aud": origin,
        "exp": now_unix + 12 * 3600,
        "sub": subject,
    });
    let h_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header_json).map_err(|e| e.to_string())?);
    let c_b64 = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims_json).map_err(|e| e.to_string())?);
    let signing_input = format!("{h_b64}.{c_b64}");

    let rng = SystemRandom::new();
    let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8_der, &rng)
        .map_err(|_| "invalid stored vapid key".to_owned())?;
    let sig = pair
        .sign(&rng, signing_input.as_bytes())
        .map_err(|_| "vapid jwt sign failed".to_owned())?;
    let s_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());
    Ok(format!("vapid t={signing_input}.{s_b64}, k={public_key_b64}"))
}

/// Encrypts a Web Push payload according to RFC 8291 (`aes128gcm` content coding)
/// using pure-Rust `ring` P-256 ECDH, HKDF-SHA256, and AES-128-GCM.
pub fn encrypt_aes128gcm(
    ua_public_bytes: &[u8],
    auth_secret: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    if ua_public_bytes.len() != 65 || ua_public_bytes[0] != 0x04 {
        return Err("invalid p256dh public key".to_owned());
    }
    if auth_secret.len() != 16 {
        return Err("invalid auth secret length".to_owned());
    }
    let rng = SystemRandom::new();
    let as_priv = EphemeralPrivateKey::generate(&ECDH_P256, &rng)
        .map_err(|_| "ephemeral keygen failed".to_owned())?;
    let as_pub = as_priv
        .compute_public_key()
        .map_err(|_| "compute public key failed".to_owned())?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| "salt rng failed".to_owned())?;

    let ua_peer = UnparsedPublicKey::new(&ECDH_P256, ua_public_bytes);
    agree_ephemeral(as_priv, &ua_peer, |shared| {
        encrypt_with_ecdh_secret(shared, ua_public_bytes, as_pub.as_ref(), auth_secret, &salt, plaintext)
    })
    .map_err(|_| "ecdh agree failed".to_owned())?
}

fn encrypt_with_ecdh_secret(
    ecdh_secret: &[u8],
    ua_pub: &[u8],
    as_pub: &[u8],
    auth_secret: &[u8],
    salt: &[u8; 16],
    plaintext: &[u8],
) -> Result<Vec<u8>, String> {
    // RFC 8291 §3.4: PRK_key = HKDF-Extract(auth_secret, ecdh_secret)
    let auth_prk = Salt::new(HKDF_SHA256, auth_secret).extract(ecdh_secret);
    let mut key_info = Vec::with_capacity(14 + ua_pub.len() + as_pub.len());
    key_info.extend_from_slice(b"WebPush: info\0");
    key_info.extend_from_slice(ua_pub);
    key_info.extend_from_slice(as_pub);
    let ikm = hkdf_expand_vec(&auth_prk, &key_info, 32)?;

    // RFC 8188: PRK = HKDF-Extract(salt, IKM)
    let cek_prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);
    let cek = hkdf_expand_vec(&cek_prk, b"Content-Encoding: aes128gcm\0", 16)?;
    let nonce_bytes = hkdf_expand_vec(&cek_prk, b"Content-Encoding: nonce\0", 12)?;

    let unbound = UnboundKey::new(&AES_128_GCM, &cek).map_err(|_| "aes key init failed".to_owned())?;
    let key = LessSafeKey::new(unbound);
    let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes)
        .map_err(|_| "nonce init failed".to_owned())?;

    // Single final record: plaintext || 0x02 delimiter
    let mut in_out = Vec::with_capacity(plaintext.len() + 1 + 16);
    in_out.extend_from_slice(plaintext);
    in_out.push(0x02);
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| "aes-gcm seal failed".to_owned())?;

    // RFC 8188 header: salt(16) || rs(4, BE) || idlen(1) || keyid(as_pub, 65)
    let mut body = Vec::with_capacity(16 + 4 + 1 + as_pub.len() + in_out.len());
    body.extend_from_slice(salt);
    body.extend_from_slice(&4096u32.to_be_bytes());
    body.push(as_pub.len() as u8);
    body.extend_from_slice(as_pub);
    body.extend_from_slice(&in_out);
    Ok(body)
}

pub async fn ensure_vapid_public_key(state: &AppState) -> Result<String, String> {
    let (_, pub_b64, _) = get_or_init_vapid(&state.pool, || {
        generate_vapid_keypair().map_err(tm_db::DbError::Config)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(pub_b64)
}

pub async fn send_push_to_all(
    state: &AppState,
    car_id_filter: Option<i16>,
    payload: &PushPayload,
    force_even_if_disabled: bool,
) -> Vec<PushDeliveryResult> {
    let prefs = state.feature_prefs.read().await.clone();
    if !prefs.web_push_enabled && !force_even_if_disabled {
        return Vec::new();
    }

    let vapid = match get_or_init_vapid(&state.pool, || {
        generate_vapid_keypair().map_err(tm_db::DbError::Config)
    })
    .await
    {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };
    let (pkcs8_der, pub_b64, subject) = vapid;

    let subs = match list_push_subs(&state.pool).await {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };

    let json_bytes = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let now_unix = Utc::now().timestamp();
    let mut results = Vec::new();

    for sub in subs {
        if !sub.enabled {
            continue;
        }
        if let (Some(filter_cid), Some(sub_cid)) = (car_id_filter, sub.car_id)
            && filter_cid != sub_cid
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

        let body = match encrypt_aes128gcm(&ua_pub, &auth, &json_bytes) {
            Ok(b) => b,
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
        let auth_hdr = match build_vapid_auth_header(&pkcs8_der, &pub_b64, &url, &subject, now_unix) {
            Ok(h) => h,
            Err(e) => {
                results.push(PushDeliveryResult {
                    sub_id: sub.id,
                    ok: false,
                    status: None,
                    error: Some(e),
                });
                continue;
            }
        };

        let resp = state
            .http
            .post(url)
            .timeout(Duration::from_secs(10))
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
        let token_part = hdr
            .strip_prefix("vapid t=")
            .unwrap()
            .split(',')
            .next()
            .unwrap();
        let parts: Vec<&str> = token_part.split('.').collect();
        assert_eq!(parts.len(), 3);
        let msg = format!("{}.{}", parts[0], parts[1]);
        let sig = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
        let pub_raw = URL_SAFE_NO_PAD.decode(&pub_b64).unwrap();
        let verifier = ring::signature::UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &pub_raw);
        verifier.verify(msg.as_bytes(), &sig).unwrap();
    }

    #[test]
    fn aes128gcm_roundtrip_matches_rfc8291() {
        let rng = SystemRandom::new();
        let ua_priv = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_pub = ua_priv.compute_public_key().unwrap();
        let mut auth_secret = [0u8; 16];
        rng.fill(&mut auth_secret).unwrap();

        let plaintext = b"{\"title\":\"Drive Complete\",\"body\":\"12.4 km\"}";
        let wire = encrypt_aes128gcm(ua_pub.as_ref(), &auth_secret, plaintext).unwrap();

        // Parse RFC 8188 header
        let salt = &wire[0..16];
        let idlen = wire[20] as usize;
        assert_eq!(idlen, 65);
        let as_pub = &wire[21..21 + idlen];
        let mut ciphertext = wire[21 + idlen..].to_vec();

        // Client-side decrypt
        let as_peer = UnparsedPublicKey::new(&ECDH_P256, as_pub);
        let decrypted = agree_ephemeral(ua_priv, &as_peer, |shared| -> Result<Vec<u8>, String> {
            let auth_prk = Salt::new(HKDF_SHA256, &auth_secret).extract(shared);
            let mut key_info = Vec::new();
            key_info.extend_from_slice(b"WebPush: info\0");
            key_info.extend_from_slice(ua_pub.as_ref());
            key_info.extend_from_slice(as_pub);
            let ikm = hkdf_expand_vec(&auth_prk, &key_info, 32)?;

            let cek_prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);
            let cek = hkdf_expand_vec(&cek_prk, b"Content-Encoding: aes128gcm\0", 16)?;
            let nonce_bytes = hkdf_expand_vec(&cek_prk, b"Content-Encoding: nonce\0", 12)?;

            let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).unwrap());
            let nonce = Nonce::try_assume_unique_for_key(&nonce_bytes).unwrap();
            let plain = key.open_in_place(nonce, Aad::empty(), &mut ciphertext).unwrap();
            assert_eq!(*plain.last().unwrap(), 0x02);
            Ok(plain[..plain.len() - 1].to_vec())
        })
        .unwrap()
        .unwrap();

        assert_eq!(decrypted, plaintext);
    }

    #[test]
    fn endpoint_validation_rejects_ssrf_and_http() {
        assert!(validate_push_endpoint("http://fcm.googleapis.com/send/1").is_err());
        assert!(validate_push_endpoint("https://127.0.0.1/send").is_err());
        assert!(validate_push_endpoint("https://169.254.169.254/latest").is_err());
        assert!(validate_push_endpoint("https://192.168.1.10/hook").is_err());
        assert!(validate_push_endpoint("https://localhost/push").is_err());
        assert!(validate_push_endpoint("https://fcm.googleapis.com/fcm/send/abc").is_ok());
        assert!(validate_push_endpoint("https://updates.push.services.mozilla.com/wpush/v2/abc").is_ok());
    }
}
