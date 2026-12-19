use std::collections::VecDeque;
use std::time::{Duration, Instant};

use axum::http::Method;
use base64::Engine as _;
use rand::RngCore as _;
use sha2::{Digest, Sha256};

const PAIR_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AuthPrincipal {
    Admin,
    ReadOnlyToken {
        token_id: i32,
        scope: String,
    },
}

pub fn sha256_hex(input: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Generates a new random device bearer token (`tmrs_...`), its display prefix,
/// and its SHA-256 hex digest for storage.
pub fn generate_device_token() -> (String, String, String) {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let token = format!("tmrs_{b64}");
    let prefix = token.chars().take(12).collect::<String>();
    let hash = sha256_hex(token.as_bytes());
    (token, prefix, hash)
}

/// Generates an unambiguous 8-character pairing code formatted `XXXX-XXXX` and
/// its SHA-256 hex digest of the normalized uppercase form.
pub fn generate_pairing_code() -> (String, String) {
    let mut raw = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut raw);
    let mut plain = String::with_capacity(8);
    for b in raw {
        let idx = (b as usize) % PAIR_ALPHABET.len();
        plain.push(PAIR_ALPHABET[idx] as char);
    }
    let formatted = format!("{}-{}", &plain[..4], &plain[4..]);
    let hash = sha256_hex(plain.as_bytes());
    (formatted, hash)
}

pub fn normalize_pairing_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

pub fn extract_bearer_token(header_val: &str) -> Option<&str> {
    if header_val.len() < 7 || !header_val.as_bytes()[..7].eq_ignore_ascii_case(b"bearer ") {
        return None;
    }
    let tok = header_val[7..].trim();
    if tok.starts_with("tmrs_") && tok.len() >= 16 {
        Some(tok)
    } else {
        None
    }
}

/// Strict least-privilege authorization for device tokens.
pub fn is_allowed_for_token(
    method: &Method,
    path: &str,
    scope: &str,
    mcp_enabled: bool,
) -> bool {
    if scope == "mcp" {
        return method == Method::POST && path == "/mcp" && mcp_enabled;
    }
    // `readonly` scope
    if path == "/mcp" {
        return method == Method::POST && mcp_enabled;
    }
    if path == "/ws/live" {
        return method == Method::GET;
    }
    if method == Method::POST
        && path.starts_with("/api/grafana/dashboards/")
        && path.ends_with("/query")
    {
        return true;
    }
    if *method != Method::GET && *method != Method::HEAD {
        return false;
    }
    // Static frontend assets and public health checks are allowed for readonly devices
    if !path.starts_with("/api/") {
        return true;
    }
    const DENIED_PREFIXES: &[&str] = &[
        "/api/accounts",
        "/api/cloud-backup",
        "/api/backups",
        "/api/device-tokens",
        "/api/push",
        "/api/maintenance",
        "/api/import",
        "/api/settings",
        "/api/feature-prefs",
    ];
    for p in DENIED_PREFIXES {
        if path == *p || path.starts_with(&format!("{p}/")) {
            return false;
        }
    }
    true
}

/// Lightweight fixed-window rate limiter for pairing-code redemption attempts.
pub struct PairingRateLimiter {
    attempts: VecDeque<Instant>,
    max_attempts: usize,
    window: Duration,
}

impl Default for PairingRateLimiter {
    fn default() -> Self {
        Self::new(10, Duration::from_secs(300))
    }
}

impl PairingRateLimiter {
    pub fn new(max_attempts: usize, window: Duration) -> Self {
        Self {
            attempts: VecDeque::new(),
            max_attempts,
            window,
        }
    }

    pub fn allow(&mut self) -> bool {
        let now = Instant::now();
        while let Some(&front) = self.attempts.front() {
            if now.duration_since(front) >= self.window {
                self.attempts.pop_front();
            } else {
                break;
            }
        }
        if self.attempts.len() >= self.max_attempts {
            return false;
        }
        self.attempts.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_and_pairing_code_generation() {
        let (tok, prefix, hash) = generate_device_token();
        assert!(tok.starts_with("tmrs_"));
        assert_eq!(prefix, &tok[..12]);
        assert_eq!(hash.len(), 64);
        assert_eq!(extract_bearer_token(&format!("Bearer {tok}")), Some(tok.as_str()));
        assert_eq!(extract_bearer_token("Basic abc"), None);

        let (code, chash) = generate_pairing_code();
        assert_eq!(code.len(), 9);
        assert_eq!(code.as_bytes()[4], b'-');
        let norm = normalize_pairing_code(&format!(" {} ", code.to_lowercase()));
        assert_eq!(sha256_hex(norm.as_bytes()), chash);
    }

    #[test]
    fn token_scope_enforcement_blocks_sensitive_routes() {
        assert!(is_allowed_for_token(&Method::POST, "/mcp", "mcp", true));
        assert!(!is_allowed_for_token(&Method::POST, "/mcp", "mcp", false));
        assert!(!is_allowed_for_token(&Method::GET, "/api/bootstrap", "mcp", true));

        assert!(is_allowed_for_token(&Method::GET, "/api/bootstrap", "readonly", false));
        assert!(is_allowed_for_token(&Method::GET, "/api/drives", "readonly", false));
        assert!(is_allowed_for_token(
            &Method::POST,
            "/api/grafana/dashboards/kOuP_Fggz/query",
            "readonly",
            false
        ));
        assert!(is_allowed_for_token(&Method::POST, "/mcp", "readonly", true));
        assert!(!is_allowed_for_token(&Method::POST, "/mcp", "readonly", false));
        assert!(!is_allowed_for_token(&Method::GET, "/api/accounts", "readonly", true));
        assert!(!is_allowed_for_token(&Method::GET, "/api/device-tokens", "readonly", true));
        assert!(!is_allowed_for_token(&Method::GET, "/api/cloud-backup/config", "readonly", true));
        assert!(!is_allowed_for_token(&Method::PATCH, "/api/settings", "readonly", true));
        assert!(!is_allowed_for_token(&Method::DELETE, "/api/geofences/1", "readonly", true));
    }

    #[test]
    fn pairing_rate_limiter_enforces_limit() {
        let mut rl = PairingRateLimiter::new(2, Duration::from_secs(60));
        assert!(rl.allow());
        assert!(rl.allow());
        assert!(!rl.allow());
    }
}
