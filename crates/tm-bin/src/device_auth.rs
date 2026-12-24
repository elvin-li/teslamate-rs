use std::collections::{HashMap, VecDeque};
use std::sync::RwLock;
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

/// Returns `true` if `header_val` begins with an `Authorization: Bearer` scheme
/// (case-insensitive), regardless of whether the token format is valid.
pub fn has_bearer_scheme(header_val: &str) -> bool {
    header_val.len() >= 7 && header_val.as_bytes()[..7].eq_ignore_ascii_case(b"bearer ")
}

pub fn extract_bearer_token(header_val: &str) -> Option<&str> {
    if !has_bearer_scheme(header_val) {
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

/// Short-TTL in-memory cache of verified device token hashes to avoid PostgreSQL
/// queries and `last_used_at` WAL writes on every polled HTTP/MCP request.
/// Immediately cleared whenever any device token is revoked or modified.
pub struct VerifiedTokenCache {
    ttl: Duration,
    entries: RwLock<HashMap<String, (Instant, i32, String)>>,
}

impl Default for VerifiedTokenCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(60))
    }
}

impl VerifiedTokenCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: RwLock::new(HashMap::new()),
        }
    }

    pub fn get(&self, token_hash: &str) -> Option<(i32, String)> {
        let map = self.entries.read().unwrap_or_else(|e| e.into_inner());
        let (ts, id, scope) = map.get(token_hash)?;
        if ts.elapsed() < self.ttl {
            Some((*id, scope.clone()))
        } else {
            None
        }
    }

    pub fn insert(&self, token_hash: String, token_id: i32, scope: String) {
        let mut map = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if map.len() >= 256 {
            let ttl = self.ttl;
            map.retain(|_, (ts, _, _)| ts.elapsed() < ttl);
            if map.len() >= 256 {
                map.clear();
            }
        }
        map.insert(token_hash, (Instant::now(), token_id, scope));
    }

    pub fn clear(&self) {
        self.entries
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

/// Per-client bucketed sliding-window rate limiter for pairing-code redemption attempts,
/// preventing an unauthenticated caller from globally locking out legitimate device pairing.
pub struct PairingRateLimiter {
    buckets: HashMap<String, VecDeque<Instant>>,
    global_attempts: VecDeque<Instant>,
    max_per_client: usize,
    max_global: usize,
    max_buckets: usize,
    window: Duration,
}

impl Default for PairingRateLimiter {
    fn default() -> Self {
        Self::new(10, Duration::from_secs(300))
    }
}

impl PairingRateLimiter {
    pub fn new(max_per_client: usize, window: Duration) -> Self {
        Self {
            buckets: HashMap::new(),
            global_attempts: VecDeque::new(),
            max_per_client,
            max_global: max_per_client.saturating_mul(20).max(50),
            max_buckets: 256,
            window,
        }
    }

    pub fn allow_for_client(&mut self, client_key: &str) -> bool {
        let now = Instant::now();
        let win = self.window;

        while let Some(&front) = self.global_attempts.front() {
            if now.duration_since(front) >= win {
                self.global_attempts.pop_front();
            } else {
                break;
            }
        }
        if self.global_attempts.len() >= self.max_global {
            return false;
        }

        if self.buckets.len() >= self.max_buckets && !self.buckets.contains_key(client_key) {
            self.buckets.retain(|_, q| {
                while let Some(&f) = q.front() {
                    if now.duration_since(f) >= win {
                        q.pop_front();
                    } else {
                        break;
                    }
                }
                !q.is_empty()
            });
            if self.buckets.len() >= self.max_buckets {
                return false;
            }
        }

        let q = self.buckets.entry(client_key.to_owned()).or_default();
        while let Some(&front) = q.front() {
            if now.duration_since(front) >= win {
                q.pop_front();
            } else {
                break;
            }
        }
        if q.len() >= self.max_per_client {
            return false;
        }
        q.push_back(now);
        self.global_attempts.push_back(now);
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
        assert!(has_bearer_scheme("Bearer invalid_token"));
        assert!(!has_bearer_scheme("Basic dXNlcjpwYXNz"));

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
    fn pairing_rate_limiter_isolates_clients_against_global_dos() {
        let mut rl = PairingRateLimiter::new(2, Duration::from_secs(60));
        assert!(rl.allow_for_client("attacker_ip"));
        assert!(rl.allow_for_client("attacker_ip"));
        assert!(!rl.allow_for_client("attacker_ip"));
        // Legitimate client on a different IP is NOT locked out!
        assert!(rl.allow_for_client("legit_phone_ip"));
    }

    #[test]
    fn verified_token_cache_respects_ttl_and_clear() {
        let cache = VerifiedTokenCache::new(Duration::from_millis(20));
        cache.insert("hash_a".to_owned(), 42, "readonly".to_owned());
        assert_eq!(cache.get("hash_a"), Some((42, "readonly".to_owned())));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(cache.get("hash_a"), None);

        cache.insert("hash_b".to_owned(), 7, "mcp".to_owned());
        assert_eq!(cache.get("hash_b"), Some((7, "mcp".to_owned())));
        cache.clear();
        assert_eq!(cache.get("hash_b"), None);
    }
}
