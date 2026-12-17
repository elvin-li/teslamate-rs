use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use chrono::Utc;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use hmac::{Hmac, Mac};
use rand::RngCore;
use reqwest::Client;
use ring::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use tm_crypto_api::Vault;
use tm_db::DbConfig;

use crate::backup::{apply_pg_env, resolve_pg_dump_bin};

const CONFIG_FILENAME: &str = ".cloud_backup_config.enc";
const MAGIC_PLAIN_GZ: u8 = 0x00;
const MAGIC_ENC_GZ: u8 = 0x01;

// FastCDC parameters (64-bit Gear rolling hash)
const CDC_MIN: usize = 128 * 1024;
const CDC_AVG: usize = 512 * 1024;
const CDC_MAX: usize = 2 * 1024 * 1024;
const CDC_MASK_S: u64 = 0x0000_d930_0353_0000; // ~20 bits -> used below CDC_AVG
const CDC_MASK_L: u64 = 0x0000_0930_0351_0000; // ~16 bits -> used >= CDC_AVG

const GEAR_TABLE: [u64; 256] = make_gear_table();

const fn make_gear_table() -> [u64; 256] {
    let mut table = [0u64; 256];
    let mut i = 0usize;
    let mut z: u64 = 0x9e37_79b9_7f4a_7c15;
    while i < 256 {
        z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut x = z;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        table[i] = x ^ (x >> 31);
        i += 1;
    }
    table
}

/// Find the next content-defined chunk boundary inside `buf` using FastCDC.
pub fn find_cdc_boundary(buf: &[u8]) -> usize {
    let n = buf.len();
    if n <= CDC_MIN {
        return n;
    }
    let limit = n.min(CDC_MAX);
    let mid = limit.min(CDC_AVG);
    let mut fp: u64 = 0;
    let mut i = CDC_MIN;
    while i < mid {
        fp = (fp << 1).wrapping_add(GEAR_TABLE[buf[i] as usize]);
        if (fp & CDC_MASK_S) == 0 {
            return i;
        }
        i += 1;
    }
    while i < limit {
        fp = (fp << 1).wrapping_add(GEAR_TABLE[buf[i] as usize]);
        if (fp & CDC_MASK_L) == 0 {
            return i;
        }
        i += 1;
    }
    limit
}

/// Stream a `Read` source into deterministic FastCDC chunks with bounded memory (~2 MB buffer).
pub fn stream_fastcdc_chunks<R: Read, F>(mut reader: R, mut on_chunk: F) -> Result<(), String>
where
    F: FnMut(&[u8]) -> Result<(), String>,
{
    let mut buf = Vec::with_capacity(CDC_MAX + 64 * 1024);
    let mut tmp = vec![0u8; 64 * 1024];
    let mut eof = false;

    loop {
        while !eof && buf.len() < CDC_MAX {
            match reader.read(&mut tmp) {
                Ok(0) => eof = true,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                Err(e) => return Err(format!("stream read error: {e}")),
            }
        }
        if buf.is_empty() {
            break;
        }
        let cut = if eof && buf.len() <= CDC_MAX {
            if buf.len() <= CDC_MIN {
                buf.len()
            } else {
                find_cdc_boundary(&buf)
            }
        } else {
            find_cdc_boundary(&buf)
        };
        on_chunk(&buf[..cut])?;
        buf.drain(..cut);
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudProvider {
    #[default]
    Gcs,
    Gdrive,
    S3,
    Webdav,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloudBackupConfig {
    #[serde(default)]
    pub provider: CloudProvider,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub encrypt: bool,
    #[serde(default = "default_prefix")]
    pub prefix: String,
    // GCS
    #[serde(default)]
    pub gcs_bucket: String,
    #[serde(default)]
    pub gcs_service_account_json: String,
    // Google Drive
    #[serde(default)]
    pub gdrive_client_id: String,
    #[serde(default)]
    pub gdrive_client_secret: String,
    #[serde(default)]
    pub gdrive_refresh_token: String,
    #[serde(default)]
    pub gdrive_folder_id: String,
    // S3-compatible
    #[serde(default)]
    pub s3_endpoint: String,
    #[serde(default = "default_region")]
    pub s3_region: String,
    #[serde(default)]
    pub s3_bucket: String,
    #[serde(default)]
    pub s3_access_key_id: String,
    #[serde(default)]
    pub s3_secret_access_key: String,
    #[serde(default = "default_true")]
    pub s3_force_path_style: bool,
    // WebDAV
    #[serde(default)]
    pub webdav_url: String,
    #[serde(default)]
    pub webdav_username: String,
    #[serde(default)]
    pub webdav_password: String,
}

fn default_true() -> bool {
    true
}
fn default_prefix() -> String {
    "teslamate-backups".to_owned()
}
fn default_region() -> String {
    "auto".to_owned()
}

impl Default for CloudBackupConfig {
    fn default() -> Self {
        Self {
            provider: CloudProvider::Gcs,
            enabled: false,
            encrypt: true,
            prefix: default_prefix(),
            gcs_bucket: String::new(),
            gcs_service_account_json: String::new(),
            gdrive_client_id: String::new(),
            gdrive_client_secret: String::new(),
            gdrive_refresh_token: String::new(),
            gdrive_folder_id: String::new(),
            s3_endpoint: String::new(),
            s3_region: default_region(),
            s3_bucket: String::new(),
            s3_access_key_id: String::new(),
            s3_secret_access_key: String::new(),
            s3_force_path_style: true,
            webdav_url: String::new(),
            webdav_username: String::new(),
            webdav_password: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MaskedCloudBackupConfig {
    pub provider: CloudProvider,
    pub enabled: bool,
    pub encrypt: bool,
    pub prefix: String,
    pub gcs_bucket: String,
    pub has_gcs_service_account_json: bool,
    pub gdrive_client_id: String,
    pub has_gdrive_client_secret: bool,
    pub has_gdrive_refresh_token: bool,
    pub gdrive_folder_id: String,
    pub s3_endpoint: String,
    pub s3_region: String,
    pub s3_bucket: String,
    pub s3_access_key_id: String,
    pub has_s3_secret_access_key: bool,
    pub s3_force_path_style: bool,
    pub webdav_url: String,
    pub webdav_username: String,
    pub has_webdav_password: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CloudBackupConfigPatch {
    pub provider: Option<CloudProvider>,
    pub enabled: Option<bool>,
    pub encrypt: Option<bool>,
    pub prefix: Option<String>,
    pub gcs_bucket: Option<String>,
    pub gcs_service_account_json: Option<String>,
    pub gdrive_client_id: Option<String>,
    pub gdrive_client_secret: Option<String>,
    pub gdrive_refresh_token: Option<String>,
    pub gdrive_folder_id: Option<String>,
    pub s3_endpoint: Option<String>,
    pub s3_region: Option<String>,
    pub s3_bucket: Option<String>,
    pub s3_access_key_id: Option<String>,
    pub s3_secret_access_key: Option<String>,
    pub s3_force_path_style: Option<bool>,
    pub webdav_url: Option<String>,
    pub webdav_username: Option<String>,
    pub webdav_password: Option<String>,
}

impl CloudBackupConfig {
    pub fn to_masked(&self) -> MaskedCloudBackupConfig {
        MaskedCloudBackupConfig {
            provider: self.provider.clone(),
            enabled: self.enabled,
            encrypt: self.encrypt,
            prefix: self.prefix.clone(),
            gcs_bucket: self.gcs_bucket.clone(),
            has_gcs_service_account_json: !self.gcs_service_account_json.trim().is_empty(),
            gdrive_client_id: self.gdrive_client_id.clone(),
            has_gdrive_client_secret: !self.gdrive_client_secret.trim().is_empty(),
            has_gdrive_refresh_token: !self.gdrive_refresh_token.trim().is_empty(),
            gdrive_folder_id: self.gdrive_folder_id.clone(),
            s3_endpoint: self.s3_endpoint.clone(),
            s3_region: self.s3_region.clone(),
            s3_bucket: self.s3_bucket.clone(),
            s3_access_key_id: self.s3_access_key_id.clone(),
            has_s3_secret_access_key: !self.s3_secret_access_key.trim().is_empty(),
            s3_force_path_style: self.s3_force_path_style,
            webdav_url: self.webdav_url.clone(),
            webdav_username: self.webdav_username.clone(),
            has_webdav_password: !self.webdav_password.trim().is_empty(),
        }
    }

    pub fn apply_patch(&mut self, patch: CloudBackupConfigPatch) {
        if let Some(v) = patch.provider {
            self.provider = v;
        }
        if let Some(v) = patch.enabled {
            self.enabled = v;
        }
        if let Some(v) = patch.encrypt {
            self.encrypt = v;
        }
        if let Some(v) = patch.prefix {
            self.prefix = v.trim_matches('/').to_owned();
        }
        if let Some(v) = patch.gcs_bucket {
            self.gcs_bucket = v.trim().to_owned();
        }
        if let Some(v) = patch.gcs_service_account_json.filter(|s| !s.trim().is_empty()) {
            self.gcs_service_account_json = v;
        }
        if let Some(v) = patch.gdrive_client_id {
            self.gdrive_client_id = v.trim().to_owned();
        }
        if let Some(v) = patch.gdrive_client_secret.filter(|s| !s.trim().is_empty()) {
            self.gdrive_client_secret = v.trim().to_owned();
        }
        if let Some(v) = patch.gdrive_refresh_token.filter(|s| !s.trim().is_empty()) {
            self.gdrive_refresh_token = v.trim().to_owned();
        }
        if let Some(v) = patch.gdrive_folder_id {
            self.gdrive_folder_id = v.trim().to_owned();
        }
        if let Some(v) = patch.s3_endpoint {
            self.s3_endpoint = v.trim().trim_end_matches('/').to_owned();
        }
        if let Some(v) = patch.s3_region {
            self.s3_region = v.trim().to_owned();
        }
        if let Some(v) = patch.s3_bucket {
            self.s3_bucket = v.trim().to_owned();
        }
        if let Some(v) = patch.s3_access_key_id {
            self.s3_access_key_id = v.trim().to_owned();
        }
        if let Some(v) = patch.s3_secret_access_key.filter(|s| !s.trim().is_empty()) {
            self.s3_secret_access_key = v.trim().to_owned();
        }
        if let Some(v) = patch.s3_force_path_style {
            self.s3_force_path_style = v;
        }
        if let Some(v) = patch.webdav_url {
            self.webdav_url = v.trim().trim_end_matches('/').to_owned();
        }
        if let Some(v) = patch.webdav_username {
            self.webdav_username = v;
        }
        if let Some(v) = patch.webdav_password.filter(|s| !s.trim().is_empty()) {
            self.webdav_password = v;
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CloudSnapshotManifest {
    pub id: String,
    pub created_at: String,
    pub schema_version: Option<i64>,
    pub encrypted: bool,
    pub total_raw_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_chunks: usize,
    pub uploaded_chunks: usize,
    pub reused_chunks: usize,
    pub dedup_pct: f64,
    pub chunks: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CloudBackupProgress {
    pub running: bool,
    pub phase: String,
    pub chunks_total: usize,
    pub chunks_uploaded: usize,
    pub chunks_reused: usize,
    pub bytes_uploaded: u64,
    pub total_raw_bytes: u64,
    pub dedup_pct: f64,
    pub message: Option<String>,
}

pub fn load_config(dir: &Path, vault: Option<&Vault>) -> Result<CloudBackupConfig, String> {
    let path = dir.join(CONFIG_FILENAME);
    if !path.is_file() {
        return Ok(CloudBackupConfig::default());
    }
    let raw = fs::read(&path).map_err(|e| format!("failed to read cloud config: {e}"))?;
    let json_str = if let Some(v) = vault {
        v.decrypt(&raw).map_err(|e| format!("failed to decrypt cloud config: {e}"))?
    } else {
        String::from_utf8(raw).map_err(|e| format!("invalid utf8 cloud config: {e}"))?
    };
    serde_json::from_str(&json_str).map_err(|e| format!("invalid cloud config json: {e}"))
}

pub fn save_config(dir: &Path, vault: Option<&Vault>, cfg: &CloudBackupConfig) -> Result<(), String> {
    let v = vault.ok_or_else(|| {
        "ENCRYPTION_KEY must be set before saving cloud backup credentials".to_owned()
    })?;
    fs::create_dir_all(dir).map_err(|e| format!("failed to create config dir: {e}"))?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    let bytes = v
        .encrypt(&json)
        .map_err(|e| format!("failed to encrypt cloud config: {e}"))?;
    let tmp = dir.join(format!("{CONFIG_FILENAME}.tmp"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| format!("failed to open cloud config temp file: {e}"))?;
        f.write_all(&bytes)
            .and_then(|()| f.sync_all())
            .map_err(|e| format!("failed to write cloud config: {e}"))?;
    }
    #[cfg(not(unix))]
    fs::write(&tmp, &bytes).map_err(|e| format!("failed to write cloud config: {e}"))?;
    fs::rename(&tmp, dir.join(CONFIG_FILENAME))
        .map_err(|e| format!("failed to persist cloud config: {e}"))?;
    Ok(())
}

pub fn is_valid_chunk_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn derive_chunk_key(encryption_key: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"tm-cloud-chunk-v1:");
    h.update(encryption_key.as_bytes());
    h.finalize().into()
}

pub fn encode_chunk(raw: &[u8], encryption_key: Option<&str>) -> Result<Vec<u8>, String> {
    let mut gz = Vec::new();
    {
        let mut enc = GzEncoder::new(&mut gz, Compression::default());
        enc.write_all(raw).map_err(|e| format!("gzip error: {e}"))?;
        enc.finish().map_err(|e| format!("gzip finish error: {e}"))?;
    }
    if let Some(key_str) = encryption_key {
        let key = derive_chunk_key(key_str);
        let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
        let mut nonce_bytes = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let ct = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), gz.as_slice())
            .map_err(|e| format!("chunk encrypt error: {e}"))?;
        let mut out = Vec::with_capacity(1 + 12 + ct.len());
        out.push(MAGIC_ENC_GZ);
        out.extend_from_slice(&nonce_bytes);
        out.extend_from_slice(&ct);
        Ok(out)
    } else {
        let mut out = Vec::with_capacity(1 + gz.len());
        out.push(MAGIC_PLAIN_GZ);
        out.extend_from_slice(&gz);
        Ok(out)
    }
}

pub fn decode_chunk(blob: &[u8], encryption_key: Option<&str>) -> Result<Vec<u8>, String> {
    if blob.is_empty() {
        return Err("empty chunk payload".to_owned());
    }
    let gz_bytes: Vec<u8> = match blob[0] {
        MAGIC_PLAIN_GZ => blob[1..].to_vec(),
        MAGIC_ENC_GZ => {
            if blob.len() < 13 {
                return Err("truncated encrypted chunk".to_owned());
            }
            let key_str = encryption_key
                .ok_or_else(|| "ENCRYPTION_KEY required to decrypt cloud backup chunk".to_owned())?;
            let key = derive_chunk_key(key_str);
            let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
            cipher
                .decrypt(Nonce::from_slice(&blob[1..13]), &blob[13..])
                .map_err(|_| "chunk decryption failed (wrong key or tampered data)".to_owned())?
        }
        other => return Err(format!("unknown chunk version byte 0x{other:02x}")),
    };
    let dec = GzDecoder::new(gz_bytes.as_slice());
    let mut raw = Vec::new();
    let max_bytes = (CDC_MAX * 2) as u64;
    dec.take(max_bytes + 1)
        .read_to_end(&mut raw)
        .map_err(|e| format!("chunk gunzip failed: {e}"))?;
    if raw.len() as u64 > max_bytes {
        return Err("decompressed chunk exceeds maximum size limit".to_owned());
    }
    Ok(raw)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    hex_encode(&digest)
}

fn chunk_rel_path(prefix: &str, hash: &str) -> String {
    let shard = &hash[..2.min(hash.len())];
    if prefix.is_empty() {
        format!("chunks/{shard}/{hash}.bin")
    } else {
        format!("{prefix}/chunks/{shard}/{hash}.bin")
    }
}

fn snapshot_rel_path(prefix: &str, id: &str) -> String {
    if prefix.is_empty() {
        format!("snapshots/{id}.json")
    } else {
        format!("{prefix}/snapshots/{id}.json")
    }
}

fn snapshots_prefix(prefix: &str) -> String {
    if prefix.is_empty() {
        "snapshots/".to_owned()
    } else {
        format!("{prefix}/snapshots/")
    }
}

fn chunks_prefix(prefix: &str) -> String {
    if prefix.is_empty() {
        "chunks/".to_owned()
    } else {
        format!("{prefix}/chunks/")
    }
}

pub fn validate_snapshot_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 80
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("invalid snapshot id".to_owned());
    }
    Ok(())
}

// ============================================================================
// Pure-Rust Cloud Storage Drivers (GCS / Google Drive / S3 / WebDAV)
// ============================================================================

#[derive(Deserialize)]
struct GcsServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".to_owned()
}

fn pem_to_der(pem: &str) -> Result<Vec<u8>, String> {
    let b64: String = pem
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("-----"))
        .collect();
    B64_STD
        .decode(b64.as_bytes())
        .map_err(|e| format!("invalid PEM private_key base64: {e}"))
}

async fn exchange_gcs_token(http: &Client, sa_json: &str) -> Result<String, String> {
    let sa: GcsServiceAccount = serde_json::from_str(sa_json)
        .map_err(|e| format!("invalid GCS service account JSON: {e}"))?;
    if sa.token_uri != "https://oauth2.googleapis.com/token" {
        return Err("GCS service account token_uri must be https://oauth2.googleapis.com/token".to_owned());
    }
    let der = pem_to_der(&sa.private_key)?;
    let key_pair = RsaKeyPair::from_pkcs8(&der)
        .map_err(|e| format!("failed to load PKCS8 RSA private key: {e}"))?;

    let now = Utc::now().timestamp();
    let header = B64_URL.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
    let claims = serde_json::json!({
        "iss": sa.client_email,
        "scope": "https://www.googleapis.com/auth/devstorage.read_write",
        "aud": sa.token_uri,
        "iat": now,
        "exp": now + 3500,
    });
    let claims_b64 = B64_URL.encode(claims.to_string().as_bytes());
    let signing_input = format!("{header}.{claims_b64}");

    let rng = ring::rand::SystemRandom::new();
    let mut sig = vec![0u8; key_pair.public().modulus_len()];
    key_pair
        .sign(&RSA_PKCS1_SHA256, &rng, signing_input.as_bytes(), &mut sig)
        .map_err(|_| "JWT RS256 signing failed".to_owned())?;
    let jwt = format!("{signing_input}.{}", B64_URL.encode(&sig));

    let resp = http
        .post(&sa.token_uri)
        .form(&[
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", jwt.as_str()),
        ])
        .send()
        .await
        .map_err(|e| format!("GCS OAuth request failed: {e}"))?;
    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!("GCS OAuth error {status}: {}", trunc_err_body(&body_text)));
    }
    let body: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("GCS OAuth response parse failed: {e}"))?;
    body.get("access_token")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .ok_or_else(|| "GCS OAuth response missing access_token".to_owned())
}

async fn exchange_gdrive_token(http: &Client, cfg: &CloudBackupConfig) -> Result<String, String> {
    if cfg.gdrive_client_id.is_empty()
        || cfg.gdrive_client_secret.is_empty()
        || cfg.gdrive_refresh_token.is_empty()
    {
        return Err("Google Drive OAuth client_id, client_secret, and refresh_token are required".to_owned());
    }
    let resp = http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("client_id", cfg.gdrive_client_id.as_str()),
            ("client_secret", cfg.gdrive_client_secret.as_str()),
            ("refresh_token", cfg.gdrive_refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ])
        .send()
        .await
        .map_err(|e| format!("Google Drive token request failed: {e}"))?;
    let status = resp.status();
    let body_text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(format!(
            "Google Drive OAuth error {status}: {}",
            trunc_err_body(&body_text)
        ));
    }
    let body: serde_json::Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("Google Drive token parse failed: {e}"))?;
    body.get("access_token")
        .and_then(|v| v.as_str())
        .map(ToOwned::to_owned)
        .ok_or_else(|| "Google Drive token missing access_token".to_owned())
}

type HmacSha256 = Hmac<Sha256>;

fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC key");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

/// Pure-Rust AWS Signature V4 signer (usable against AWS S3, R2, B2, OSS, COS, MinIO).
#[allow(clippy::too_many_arguments)]
pub fn sign_s3_v4_headers(
    method: &str,
    host: &str,
    canonical_uri: &str,
    canonical_query: &str,
    payload: &[u8],
    region: &str,
    access_key: &str,
    secret_key: &str,
    now: chrono::DateTime<Utc>,
) -> Vec<(&'static str, String)> {
    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(payload);

    let canonical_headers = format!(
        "host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
    );
    let signed_headers = "host;x-amz-content-sha256;x-amz-date";
    let canonical_req = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );
    let cred_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{cred_scope}\n{}",
        sha256_hex(canonical_req.as_bytes())
    );

    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let sig = hex_encode(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let auth = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{cred_scope}, SignedHeaders={signed_headers}, Signature={sig}"
    );
    vec![
        ("x-amz-date", amz_date),
        ("x-amz-content-sha256", payload_hash),
        ("Authorization", auth),
    ]
}

fn s3_url_parts(cfg: &CloudBackupConfig, key: &str, query: &str) -> Result<(String, String, String), String> {
    let base = if cfg.s3_endpoint.is_empty() {
        format!("https://s3.{}.amazonaws.com", cfg.s3_region)
    } else {
        cfg.s3_endpoint.clone()
    };
    let parsed = url::Url::parse(&base).map_err(|e| format!("invalid S3 endpoint URL: {e}"))?;
    let scheme = parsed.scheme();
    let base_host = parsed
        .host_str()
        .ok_or_else(|| "S3 endpoint missing host".to_owned())?;
    let port_suffix = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
    let base_path = parsed.path().trim_end_matches('/');

    let clean_key = key.trim_start_matches('/');
    let (host, path) = if cfg.s3_force_path_style || cfg.s3_bucket.is_empty() {
        let p = if clean_key.is_empty() {
            format!("{base_path}/{}/", cfg.s3_bucket)
        } else {
            format!("{base_path}/{}/{}", cfg.s3_bucket, clean_key)
        };
        (format!("{base_host}{port_suffix}"), p)
    } else {
        let p = if clean_key.is_empty() {
            format!("{base_path}/")
        } else {
            format!("{base_path}/{clean_key}")
        };
        (format!("{}.{base_host}{port_suffix}", cfg.s3_bucket), p)
    };
    let full_url = if query.is_empty() {
        format!("{scheme}://{host}{path}")
    } else {
        format!("{scheme}://{host}{path}?{query}")
    };
    Ok((host, path, full_url))
}

fn trunc_err_body(s: &str) -> &str {
    const MAX: usize = 512;
    if s.len() <= MAX {
        return s.trim();
    }
    let mut end = MAX;
    while !s.is_char_boundary(end) && end > 0 {
        end -= 1;
    }
    s[..end].trim()
}

fn validate_cloud_token(val: &str, label: &str, allow_empty: bool) -> Result<(), String> {
    if val.is_empty() {
        return if allow_empty {
            Ok(())
        } else {
            Err(format!("{label} is required"))
        };
    }
    if val.contains("..")
        || val
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace() || matches!(b, b'@' | b'?' | b'#'))
    {
        return Err(format!("{label} contains disallowed characters"));
    }
    Ok(())
}

fn is_forbidden_metadata_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.octets()[0] == 169 && v4.octets()[1] == 254,
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return v4.octets()[0] == 169 && v4.octets()[1] == 254;
            }
            let segs = v6.segments();
            (segs[0] & 0xffc0) == 0xfe80
                || v6 == "fd00:ec2::254".parse::<std::net::Ipv6Addr>().expect("valid v6")
        }
    }
}

fn validate_safe_remote_url(raw: &str, label: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw).map_err(|e| format!("invalid {label} URL: {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("{label} must use http:// or https://"));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| format!("{label} missing host"))?;
    let host_lc = host.to_ascii_lowercase();
    if host_lc == "metadata.google.internal" || host_lc.ends_with(".metadata.google.internal") {
        return Err(format!("{label} host is disallowed"));
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>()
        && is_forbidden_metadata_ip(ip)
    {
        return Err(format!("{label} IP address is disallowed"));
    }
    Ok(())
}

fn build_no_redirect_client(fallback: &Client) -> Client {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(35))
        .build()
        .unwrap_or_else(|_| fallback.clone())
}

fn unescape_xml_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#x2F;", "/")
        .replace("&#x2f;", "/")
        .replace("&#47;", "/")
        .replace("&amp;", "&")
}

fn extract_xml_tags(xml: &str, tag: &str) -> Vec<String> {
    let tag_lc = tag.to_ascii_lowercase();
    let bytes = xml.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;
    while let Some(rel_lt) = xml[i..].find('<') {
        let lt = i + rel_lt;
        let Some(rel_gt) = xml[lt..].find('>') else {
            break;
        };
        let gt = lt + rel_gt;
        let raw_tag = &bytes[lt + 1..gt];
        // Match opening tag without attributes/self-close: <tag> or <ns:tag>
        if !raw_tag.is_empty() && raw_tag[0] != b'/' && raw_tag[0] != b'?' && raw_tag[0] != b'!' && !raw_tag.ends_with(b"/") {
            let tag_head = &xml[lt + 1..gt];
            let name_only = tag_head.split_whitespace().next().unwrap_or("");
            let local = name_only.rsplit_once(':').map(|(_, l)| l).unwrap_or(name_only);
            if local.eq_ignore_ascii_case(&tag_lc) {
                let close_suffix = format!("</{name_only}>");
                let bare_close = format!("</{tag}>");
                let close_bytes = close_suffix.as_bytes();
                let bare_bytes = bare_close.as_bytes();
                let content_start = gt + 1;
                // Case-insensitive search for matching closing tag (or unqualified </tag>)
                let rest = &xml[content_start..];
                let rest_bytes = rest.as_bytes();
                let found_end = rest
                    .char_indices()
                    .find_map(|(pos, ch)| {
                        if ch != '<' {
                            return None;
                        }
                        if rest_bytes
                            .get(pos..pos + close_bytes.len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(close_bytes))
                        {
                            Some((pos, close_bytes.len()))
                        } else if rest_bytes
                            .get(pos..pos + bare_bytes.len())
                            .is_some_and(|s| s.eq_ignore_ascii_case(bare_bytes))
                        {
                            Some((pos, bare_bytes.len()))
                        } else {
                            None
                        }
                    });
                if let Some((end_rel, close_len)) = found_end {
                    out.push(unescape_xml_entities(rest[..end_rel].trim()));
                    i = content_start + end_rel + close_len;
                    continue;
                }
            }
        }
        i = gt + 1;
    }
    out
}

fn percent_encode_component(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub struct RemoteStorage {
    http: Client,
    cfg: CloudBackupConfig,
    gcs_token: Option<String>,
    gdrive_token: Option<String>,
    gdrive_chunks_folder: Option<String>,
    gdrive_snaps_folder: Option<String>,
}

impl RemoteStorage {
    pub async fn connect(http: Client, mut cfg: CloudBackupConfig) -> Result<Self, String> {
        cfg.prefix = cfg.prefix.trim_matches('/').to_owned();
        validate_cloud_token(&cfg.prefix, "backup prefix", true)?;
        let no_redir = build_no_redirect_client(&http);
        let mut st = Self {
            http: no_redir,
            cfg,
            gcs_token: None,
            gdrive_token: None,
            gdrive_chunks_folder: None,
            gdrive_snaps_folder: None,
        };
        match st.cfg.provider {
            CloudProvider::Gcs => {
                if st.cfg.gcs_bucket.is_empty() || st.cfg.gcs_service_account_json.is_empty() {
                    return Err("GCS bucket and service account JSON are required".to_owned());
                }
                st.gcs_token = Some(exchange_gcs_token(&st.http, &st.cfg.gcs_service_account_json).await?);
            }
            CloudProvider::Gdrive => {
                let tok = exchange_gdrive_token(&st.http, &st.cfg).await?;
                st.gdrive_token = Some(tok);
                st.ensure_gdrive_folders().await?;
            }
            CloudProvider::S3 => {
                validate_cloud_token(&st.cfg.s3_region, "S3 region", false)?;
                validate_cloud_token(&st.cfg.s3_bucket, "S3 bucket", false)?;
                if !st.cfg.s3_endpoint.is_empty() {
                    validate_safe_remote_url(&st.cfg.s3_endpoint, "S3 endpoint")?;
                }
                if st.cfg.s3_bucket.is_empty()
                    || st.cfg.s3_access_key_id.is_empty()
                    || st.cfg.s3_secret_access_key.is_empty()
                {
                    return Err("S3 bucket, access_key_id, and secret_access_key are required".to_owned());
                }
            }
            CloudProvider::Webdav => {
                if st.cfg.webdav_url.is_empty() {
                    return Err("WebDAV URL is required".to_owned());
                }
                validate_safe_remote_url(&st.cfg.webdav_url, "WebDAV URL")?;
            }
        }
        Ok(st)
    }

    async fn gdrive_find_or_create_folder(&self, parent_id: &str, name: &str) -> Result<String, String> {
        let tok = self.gdrive_token.as_deref().ok_or("no gdrive token")?;
        let q = format!(
            "'{parent_id}' in parents and name = '{}' and mimeType = 'application/vnd.google-apps.folder' and trashed = false",
            name.replace('\'', "\\'")
        );
        let url = format!(
            "https://www.googleapis.com/drive/v3/files?q={}&fields=files(id,name)&pageSize=1",
            percent_encode_component(&q)
        );
        let r: serde_json::Value = self
            .http
            .get(&url)
            .bearer_auth(tok)
            .send()
            .await
            .map_err(|e| format!("Drive folder lookup failed: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Drive folder parse failed: {e}"))?;
        if let Some(id) = r
            .get("files")
            .and_then(|f| f.as_array())
            .and_then(|a| a.first())
            .and_then(|x| x.get("id"))
            .and_then(|s| s.as_str())
        {
            return Ok(id.to_owned());
        }
        let body = serde_json::json!({
            "name": name,
            "mimeType": "application/vnd.google-apps.folder",
            "parents": [parent_id],
        });
        let created: serde_json::Value = self
            .http
            .post("https://www.googleapis.com/drive/v3/files?fields=id")
            .bearer_auth(tok)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("Drive create folder failed: {e}"))?
            .json()
            .await
            .map_err(|e| format!("Drive create folder parse failed: {e}"))?;
        created
            .get("id")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned)
            .ok_or_else(|| format!("Drive folder create missing id: {created}"))
    }

    async fn ensure_gdrive_folders(&mut self) -> Result<(), String> {
        let root_parent = if self.cfg.gdrive_folder_id.is_empty() {
            "root".to_owned()
        } else {
            self.cfg.gdrive_folder_id.clone()
        };
        let base_folder = if self.cfg.prefix.is_empty() {
            root_parent
        } else {
            self.gdrive_find_or_create_folder(&root_parent, &self.cfg.prefix).await?
        };
        self.gdrive_chunks_folder =
            Some(self.gdrive_find_or_create_folder(&base_folder, "chunks").await?);
        self.gdrive_snaps_folder =
            Some(self.gdrive_find_or_create_folder(&base_folder, "snapshots").await?);
        Ok(())
    }

    async fn gdrive_list_folder_files(&self, folder_id: &str) -> Result<HashMap<String, String>, String> {
        let tok = self.gdrive_token.as_deref().ok_or("no gdrive token")?;
        let mut out = HashMap::new();
        let mut page_token: Option<String> = None;
        let q = format!("'{folder_id}' in parents and trashed = false");
        loop {
            let mut url = format!(
                "https://www.googleapis.com/drive/v3/files?q={}&fields=nextPageToken,files(id,name)&pageSize=1000",
                percent_encode_component(&q)
            );
            if let Some(pt) = page_token.as_deref() {
                url.push_str("&pageToken=");
                url.push_str(&percent_encode_component(pt));
            }
            let r: serde_json::Value = self
                .http
                .get(&url)
                .bearer_auth(tok)
                .send()
                .await
                .map_err(|e| format!("Drive list failed: {e}"))?
                .json()
                .await
                .map_err(|e| format!("Drive list parse failed: {e}"))?;
            if let Some(arr) = r.get("files").and_then(|v| v.as_array()) {
                for item in arr {
                    if let (Some(id), Some(name)) = (
                        item.get("id").and_then(|s| s.as_str()),
                        item.get("name").and_then(|s| s.as_str()),
                    ) {
                        out.insert(name.to_owned(), id.to_owned());
                    }
                }
            }
            match r.get("nextPageToken").and_then(|v| v.as_str()) {
                Some(nt) if !nt.is_empty() => page_token = Some(nt.to_owned()),
                _ => break,
            }
        }
        Ok(out)
    }

    async fn gdrive_upload_file(&self, folder_id: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        let tok = self.gdrive_token.as_deref().ok_or("no gdrive token")?;
        let boundary = "tm_multipart_9d3a1f7";
        let meta = serde_json::json!({
            "name": name,
            "parents": [folder_id],
        })
        .to_string();
        let mut body = Vec::with_capacity(meta.len() + bytes.len() + 256);
        body.extend_from_slice(
            format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes(),
        );
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

        let resp = self
            .http
            .post("https://www.googleapis.com/upload/drive/v3/files?uploadType=multipart")
            .bearer_auth(tok)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .map_err(|e| format!("Drive upload failed: {e}"))?;
        if !resp.status().is_success() {
            let st = resp.status();
            let t = resp.text().await.unwrap_or_default();
            return Err(format!("Drive upload error {st}: {t}"));
        }
        Ok(())
    }

    pub async fn test_connection(&self) -> Result<String, String> {
        let snaps = self.list_snapshots().await?;
        Ok(format!(
            "Connected to {:?} backend cleanly ({} snapshots found)",
            self.cfg.provider,
            snaps.len()
        ))
    }

    pub async fn list_existing_chunks(&self) -> Result<HashSet<String>, String> {
        let mut out = HashSet::new();
        let pfx = chunks_prefix(&self.cfg.prefix);
        match self.cfg.provider {
            CloudProvider::Gcs => {
                let tok = self.gcs_token.as_deref().ok_or("no gcs token")?;
                let mut page_token: Option<String> = None;
                loop {
                    let mut url = format!(
                        "https://storage.googleapis.com/storage/v1/b/{}/o?prefix={}&fields=nextPageToken,items(name)",
                        percent_encode_component(&self.cfg.gcs_bucket),
                        percent_encode_component(&pfx),
                    );
                    if let Some(pt) = page_token.as_deref() {
                        url.push_str("&pageToken=");
                        url.push_str(&percent_encode_component(pt));
                    }
                    let resp = self
                        .http
                        .get(&url)
                        .bearer_auth(tok)
                        .send()
                        .await
                        .map_err(|e| format!("GCS list failed: {e}"))?;
                    if !resp.status().is_success() {
                        let st = resp.status();
                        let t = resp.text().await.unwrap_or_default();
                        return Err(format!("GCS list error {st}: {}", trunc_err_body(&t)));
                    }
                    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                    if let Some(items) = v.get("items").and_then(|x| x.as_array()) {
                        for it in items {
                            if let Some(name) = it.get("name").and_then(|s| s.as_str())
                                && let Some(hash) = name.rsplit('/').next().and_then(|f| f.strip_suffix(".bin"))
                            {
                                out.insert(hash.to_owned());
                            }
                        }
                    }
                    match v.get("nextPageToken").and_then(|s| s.as_str()) {
                        Some(nt) if !nt.is_empty() => page_token = Some(nt.to_owned()),
                        _ => break,
                    }
                }
            }
            CloudProvider::Gdrive => {
                let fid = self.gdrive_chunks_folder.as_deref().ok_or("missing chunks folder")?;
                let files = self.gdrive_list_folder_files(fid).await?;
                for name in files.keys() {
                    if let Some(hash) = name.strip_suffix(".bin") {
                        out.insert(hash.to_owned());
                    }
                }
            }
            CloudProvider::S3 => {
                let mut cont: Option<String> = None;
                loop {
                    let query = if let Some(ct) = cont.as_deref() {
                        format!(
                            "continuation-token={}&list-type=2&prefix={}",
                            percent_encode_component(ct),
                            percent_encode_component(&pfx),
                        )
                    } else {
                        format!("list-type=2&prefix={}", percent_encode_component(&pfx))
                    };
                    let (host, path, full_url) = s3_url_parts(&self.cfg, "", &query)?;
                    let hdrs = sign_s3_v4_headers(
                        "GET",
                        &host,
                        &path,
                        &query,
                        b"",
                        &self.cfg.s3_region,
                        &self.cfg.s3_access_key_id,
                        &self.cfg.s3_secret_access_key,
                        Utc::now(),
                    );
                    let mut req = self.http.get(&full_url);
                    for (k, v) in hdrs {
                        req = req.header(k, v);
                    }
                    let resp = req.send().await.map_err(|e| format!("S3 list failed: {e}"))?;
                    let st = resp.status();
                    let xml = resp.text().await.unwrap_or_default();
                    if !st.is_success() {
                        return Err(format!("S3 list error {st}: {}", trunc_err_body(&xml)));
                    }
                    for key in extract_xml_tags(&xml, "Key") {
                        if let Some(hash) = key.rsplit('/').next().and_then(|f| f.strip_suffix(".bin")) {
                            out.insert(hash.to_owned());
                        }
                    }
                    let truncated = extract_xml_tags(&xml, "IsTruncated")
                        .first()
                        .is_some_and(|s| s == "true");
                    if truncated {
                        cont = extract_xml_tags(&xml, "NextContinuationToken").into_iter().next();
                        if cont.is_none() {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            CloudProvider::Webdav => {
                let base_chunks = if self.cfg.prefix.is_empty() {
                    format!("{}/chunks", self.cfg.webdav_url)
                } else {
                    format!("{}/{}/chunks", self.cfg.webdav_url, self.cfg.prefix)
                };
                let _ = self.webdav_mkcol(&base_chunks).await;
                let resp = self
                    .http
                    .request(
                        reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                        format!("{base_chunks}/"),
                    )
                    .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
                    .header("Depth", "infinity")
                    .send()
                    .await
                    .map_err(|e| format!("WebDAV PROPFIND failed: {e}"))?;
                let st = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if st.is_success() || st.as_u16() == 207 {
                    for href in extract_xml_tags(&body, "href") {
                        if let Some(hash) = href.rsplit('/').next().and_then(|f| f.strip_suffix(".bin")) {
                            out.insert(hash.to_owned());
                        }
                    }
                } else {
                    return Err(format!("WebDAV PROPFIND error {st}: {}", trunc_err_body(&body)));
                }
            }
        }
        Ok(out)
    }

    async fn webdav_mkcol(&self, url: &str) -> Result<(), String> {
        let resp = self
            .http
            .request(reqwest::Method::from_bytes(b"MKCOL").unwrap(), url)
            .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
            .send()
            .await
            .map_err(|e| format!("WebDAV MKCOL failed: {e}"))?;
        let c = resp.status().as_u16();
        if (200..300).contains(&c) || c == 405 || c == 301 || c == 409 {
            Ok(())
        } else {
            Err(format!("WebDAV MKCOL {url} failed with {c}"))
        }
    }

    pub async fn put_object(&self, rel_path: &str, bytes: &[u8]) -> Result<(), String> {
        match self.cfg.provider {
            CloudProvider::Gcs => {
                let tok = self.gcs_token.as_deref().ok_or("no gcs token")?;
                let url = format!(
                    "https://storage.googleapis.com/upload/storage/v1/b/{}/o?uploadType=media&name={}",
                    percent_encode_component(&self.cfg.gcs_bucket),
                    percent_encode_component(rel_path),
                );
                let resp = self
                    .http
                    .post(&url)
                    .bearer_auth(tok)
                    .header("Content-Type", "application/octet-stream")
                    .body(bytes.to_vec())
                    .send()
                    .await
                    .map_err(|e| format!("GCS upload failed: {e}"))?;
                if !resp.status().is_success() {
                    let st = resp.status();
                    let t = resp.text().await.unwrap_or_default();
                    return Err(format!("GCS upload error {st}: {}", trunc_err_body(&t)));
                }
            }
            CloudProvider::Gdrive => {
                let filename = rel_path.rsplit('/').next().unwrap_or(rel_path);
                let folder = if rel_path.contains("/snapshots/") || rel_path.starts_with("snapshots/") {
                    self.gdrive_snaps_folder.as_deref().ok_or("missing snapshots folder")?
                } else {
                    self.gdrive_chunks_folder.as_deref().ok_or("missing chunks folder")?
                };
                self.gdrive_upload_file(folder, filename, bytes).await?;
            }
            CloudProvider::S3 => {
                let (host, path, full_url) = s3_url_parts(&self.cfg, rel_path, "")?;
                let hdrs = sign_s3_v4_headers(
                    "PUT",
                    &host,
                    &path,
                    "",
                    bytes,
                    &self.cfg.s3_region,
                    &self.cfg.s3_access_key_id,
                    &self.cfg.s3_secret_access_key,
                    Utc::now(),
                );
                let mut req = self.http.put(&full_url).body(bytes.to_vec());
                for (k, v) in hdrs {
                    req = req.header(k, v);
                }
                let resp = req.send().await.map_err(|e| format!("S3 PUT failed: {e}"))?;
                if !resp.status().is_success() {
                    let st = resp.status();
                    let t = resp.text().await.unwrap_or_default();
                    return Err(format!("S3 PUT error {st}: {}", trunc_err_body(&t)));
                }
            }
            CloudProvider::Webdav => {
                let full_url = format!("{}/{}", self.cfg.webdav_url, rel_path);
                // Ensure parent directories exist cleanly
                if let Some(parent) = full_url.rsplit_once('/').map(|(p, _)| p) {
                    if let Some(grandparent) = parent.rsplit_once('/').map(|(p, _)| p) {
                        let _ = self.webdav_mkcol(grandparent).await;
                    }
                    let _ = self.webdav_mkcol(parent).await;
                }
                let resp = self
                    .http
                    .put(&full_url)
                    .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
                    .body(bytes.to_vec())
                    .send()
                    .await
                    .map_err(|e| format!("WebDAV PUT failed: {e}"))?;
                if !resp.status().is_success() {
                    let st = resp.status();
                    let t = resp.text().await.unwrap_or_default();
                    return Err(format!("WebDAV PUT error {st}: {}", trunc_err_body(&t)));
                }
            }
        }
        Ok(())
    }

    pub async fn get_object(&self, rel_path: &str, gdrive_file_id: Option<&str>) -> Result<Vec<u8>, String> {
        match self.cfg.provider {
            CloudProvider::Gcs => {
                let tok = self.gcs_token.as_deref().ok_or("no gcs token")?;
                let url = format!(
                    "https://storage.googleapis.com/storage/v1/b/{}/o/{}?alt=media",
                    percent_encode_component(&self.cfg.gcs_bucket),
                    percent_encode_component(rel_path),
                );
                let resp = self
                    .http
                    .get(&url)
                    .bearer_auth(tok)
                    .send()
                    .await
                    .map_err(|e| format!("GCS GET failed: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("GCS GET error {}", resp.status()));
                }
                resp.bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(|e| e.to_string())
            }
            CloudProvider::Gdrive => {
                let tok = self.gdrive_token.as_deref().ok_or("no gdrive token")?;
                let fid = gdrive_file_id.ok_or("missing gdrive file id")?;
                let url = format!("https://www.googleapis.com/drive/v3/files/{fid}?alt=media");
                let resp = self
                    .http
                    .get(&url)
                    .bearer_auth(tok)
                    .send()
                    .await
                    .map_err(|e| format!("Drive GET failed: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("Drive GET error {}", resp.status()));
                }
                resp.bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(|e| e.to_string())
            }
            CloudProvider::S3 => {
                let (host, path, full_url) = s3_url_parts(&self.cfg, rel_path, "")?;
                let hdrs = sign_s3_v4_headers(
                    "GET",
                    &host,
                    &path,
                    "",
                    b"",
                    &self.cfg.s3_region,
                    &self.cfg.s3_access_key_id,
                    &self.cfg.s3_secret_access_key,
                    Utc::now(),
                );
                let mut req = self.http.get(&full_url);
                for (k, v) in hdrs {
                    req = req.header(k, v);
                }
                let resp = req.send().await.map_err(|e| format!("S3 GET failed: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("S3 GET error {}", resp.status()));
                }
                resp.bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(|e| e.to_string())
            }
            CloudProvider::Webdav => {
                let full_url = format!("{}/{}", self.cfg.webdav_url, rel_path);
                let resp = self
                    .http
                    .get(&full_url)
                    .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
                    .send()
                    .await
                    .map_err(|e| format!("WebDAV GET failed: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("WebDAV GET error {}", resp.status()));
                }
                resp.bytes()
                    .await
                    .map(|b| b.to_vec())
                    .map_err(|e| e.to_string())
            }
        }
    }

    pub async fn delete_object(&self, rel_path: &str, gdrive_file_id: Option<&str>) -> Result<(), String> {
        match self.cfg.provider {
            CloudProvider::Gcs => {
                let tok = self.gcs_token.as_deref().ok_or("no gcs token")?;
                let url = format!(
                    "https://storage.googleapis.com/storage/v1/b/{}/o/{}",
                    percent_encode_component(&self.cfg.gcs_bucket),
                    percent_encode_component(rel_path),
                );
                let resp = self
                    .http
                    .delete(&url)
                    .bearer_auth(tok)
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !resp.status().is_success() && resp.status().as_u16() != 404 {
                    return Err(format!("GCS delete error {}", resp.status()));
                }
            }
            CloudProvider::Gdrive => {
                if let Some(fid) = gdrive_file_id {
                    let tok = self.gdrive_token.as_deref().ok_or("no gdrive token")?;
                    let resp = self
                        .http
                        .delete(format!("https://www.googleapis.com/drive/v3/files/{fid}"))
                        .bearer_auth(tok)
                        .send()
                        .await
                        .map_err(|e| e.to_string())?;
                    if !resp.status().is_success() && resp.status().as_u16() != 404 {
                        return Err(format!("Drive delete error {}", resp.status()));
                    }
                }
            }
            CloudProvider::S3 => {
                let (host, path, full_url) = s3_url_parts(&self.cfg, rel_path, "")?;
                let hdrs = sign_s3_v4_headers(
                    "DELETE",
                    &host,
                    &path,
                    "",
                    b"",
                    &self.cfg.s3_region,
                    &self.cfg.s3_access_key_id,
                    &self.cfg.s3_secret_access_key,
                    Utc::now(),
                );
                let mut req = self.http.delete(&full_url);
                for (k, v) in hdrs {
                    req = req.header(k, v);
                }
                let resp = req.send().await.map_err(|e| e.to_string())?;
                if !resp.status().is_success() && resp.status().as_u16() != 404 {
                    return Err(format!("S3 delete error {}", resp.status()));
                }
            }
            CloudProvider::Webdav => {
                let full_url = format!("{}/{}", self.cfg.webdav_url, rel_path);
                let resp = self
                    .http
                    .delete(&full_url)
                    .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
                    .send()
                    .await
                    .map_err(|e| e.to_string())?;
                if !resp.status().is_success() && resp.status().as_u16() != 404 {
                    return Err(format!("WebDAV delete error {}", resp.status()));
                }
            }
        }
        Ok(())
    }

    pub async fn list_snapshots(&self) -> Result<Vec<CloudSnapshotManifest>, String> {
        let pfx = snapshots_prefix(&self.cfg.prefix);
        let mut keys_and_ids: Vec<(String, Option<String>)> = Vec::new();
        match self.cfg.provider {
            CloudProvider::Gcs => {
                let tok = self.gcs_token.as_deref().ok_or("no gcs token")?;
                let mut page_token: Option<String> = None;
                loop {
                    let mut url = format!(
                        "https://storage.googleapis.com/storage/v1/b/{}/o?prefix={}&fields=nextPageToken,items(name)",
                        percent_encode_component(&self.cfg.gcs_bucket),
                        percent_encode_component(&pfx),
                    );
                    if let Some(pt) = page_token.as_deref() {
                        url.push_str("&pageToken=");
                        url.push_str(&percent_encode_component(pt));
                    }
                    let resp = self
                        .http
                        .get(&url)
                        .bearer_auth(tok)
                        .send()
                        .await
                        .map_err(|e| format!("GCS list snapshots failed: {e}"))?;
                    if !resp.status().is_success() {
                        let st = resp.status();
                        let t = resp.text().await.unwrap_or_default();
                        return Err(format!("GCS snapshots list error {st}: {}", trunc_err_body(&t)));
                    }
                    let v: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
                    if let Some(items) = v.get("items").and_then(|x| x.as_array()) {
                        for it in items {
                            if let Some(name) = it.get("name").and_then(|s| s.as_str())
                                && name.ends_with(".json")
                            {
                                keys_and_ids.push((name.to_owned(), None));
                            }
                        }
                    }
                    match v.get("nextPageToken").and_then(|s| s.as_str()) {
                        Some(nt) if !nt.is_empty() => page_token = Some(nt.to_owned()),
                        _ => break,
                    }
                }
            }
            CloudProvider::Gdrive => {
                let fid = self.gdrive_snaps_folder.as_deref().ok_or("missing snapshots folder")?;
                let files = self.gdrive_list_folder_files(fid).await?;
                for (name, id) in files {
                    if name.ends_with(".json") {
                        keys_and_ids.push((format!("{pfx}{name}"), Some(id)));
                    }
                }
            }
            CloudProvider::S3 => {
                let mut cont: Option<String> = None;
                loop {
                    let query = if let Some(ct) = cont.as_deref() {
                        format!(
                            "continuation-token={}&list-type=2&prefix={}",
                            percent_encode_component(ct),
                            percent_encode_component(&pfx),
                        )
                    } else {
                        format!("list-type=2&prefix={}", percent_encode_component(&pfx))
                    };
                    let (host, path, full_url) = s3_url_parts(&self.cfg, "", &query)?;
                    let hdrs = sign_s3_v4_headers(
                        "GET",
                        &host,
                        &path,
                        &query,
                        b"",
                        &self.cfg.s3_region,
                        &self.cfg.s3_access_key_id,
                        &self.cfg.s3_secret_access_key,
                        Utc::now(),
                    );
                    let mut req = self.http.get(&full_url);
                    for (k, v) in hdrs {
                        req = req.header(k, v);
                    }
                    let resp = req.send().await.map_err(|e| format!("S3 list failed: {e}"))?;
                    let st = resp.status();
                    let xml = resp.text().await.unwrap_or_default();
                    if !st.is_success() {
                        return Err(format!("S3 snapshots list error {st}: {}", trunc_err_body(&xml)));
                    }
                    for k in extract_xml_tags(&xml, "Key") {
                        if k.ends_with(".json") {
                            keys_and_ids.push((k, None));
                        }
                    }
                    let truncated = extract_xml_tags(&xml, "IsTruncated")
                        .first()
                        .is_some_and(|s| s == "true");
                    if truncated {
                        cont = extract_xml_tags(&xml, "NextContinuationToken").into_iter().next();
                        if cont.is_none() {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
            CloudProvider::Webdav => {
                let base_snaps = if self.cfg.prefix.is_empty() {
                    format!("{}/snapshots", self.cfg.webdav_url)
                } else {
                    format!("{}/{}/snapshots", self.cfg.webdav_url, self.cfg.prefix)
                };
                let _ = self.webdav_mkcol(&base_snaps).await;
                let resp = self
                    .http
                    .request(
                        reqwest::Method::from_bytes(b"PROPFIND").unwrap(),
                        format!("{base_snaps}/"),
                    )
                    .basic_auth(&self.cfg.webdav_username, Some(&self.cfg.webdav_password))
                    .header("Depth", "1")
                    .send()
                    .await
                    .map_err(|e| format!("WebDAV PROPFIND failed: {e}"))?;
                let st = resp.status();
                let body = resp.text().await.unwrap_or_default();
                if st.is_success() || st.as_u16() == 207 {
                    let mut seen = HashSet::new();
                    for href in extract_xml_tags(&body, "href") {
                        if let Some(fname) = href.rsplit('/').next()
                            && fname.ends_with(".json")
                            && seen.insert(fname.to_owned())
                        {
                            keys_and_ids.push((format!("{pfx}{fname}"), None));
                        }
                    }
                } else {
                    return Err(format!("WebDAV snapshots PROPFIND error {st}: {}", trunc_err_body(&body)));
                }
            }
        }

        let mut snaps = Vec::new();
        for (rel, gid) in keys_and_ids {
            let raw = self.get_object(&rel, gid.as_deref()).await?;
            let m = serde_json::from_slice::<CloudSnapshotManifest>(&raw)
                .map_err(|e| format!("invalid snapshot manifest '{rel}': {e}"))?;
            snaps.push(m);
        }
        snaps.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
        Ok(snaps)
    }

    pub async fn get_snapshot_by_id(&self, id: &str) -> Result<(CloudSnapshotManifest, HashMap<String, String>), String> {
        validate_snapshot_id(id)?;
        let mut gdrive_map = HashMap::new();
        if self.cfg.provider == CloudProvider::Gdrive {
            if let Some(fid) = self.gdrive_chunks_folder.as_deref() {
                gdrive_map = self.gdrive_list_folder_files(fid).await?;
            }
            if let Some(sfid) = self.gdrive_snaps_folder.as_deref() {
                let sfiles = self.gdrive_list_folder_files(sfid).await?;
                if let Some(id_str) = sfiles.get(&format!("{id}.json")) {
                    let raw = self.get_object(&snapshot_rel_path(&self.cfg.prefix, id), Some(id_str)).await?;
                    let manifest: CloudSnapshotManifest =
                        serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
                    return Ok((manifest, gdrive_map));
                }
                return Err("snapshot not found".to_owned());
            }
        }
        let raw = self.get_object(&snapshot_rel_path(&self.cfg.prefix, id), None).await?;
        let manifest: CloudSnapshotManifest = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
        Ok((manifest, gdrive_map))
    }

    pub async fn delete_snapshot_by_id(&self, id: &str) -> Result<(), String> {
        validate_snapshot_id(id)?;
        let rel = snapshot_rel_path(&self.cfg.prefix, id);
        if self.cfg.provider == CloudProvider::Gdrive
            && let Some(sfid) = self.gdrive_snaps_folder.as_deref()
        {
            let sfiles = self.gdrive_list_folder_files(sfid).await?;
            let fid = sfiles.get(&format!("{id}.json")).map(String::as_str);
            return self.delete_object(&rel, fid).await;
        }
        self.delete_object(&rel, None).await
    }

    pub async fn verify_snapshot(
        &self,
        id: &str,
        encryption_key: Option<&str>,
    ) -> Result<(usize, u64), String> {
        let (snap, gmap) = self.get_snapshot_by_id(id).await?;
        let mut total_bytes = 0u64;
        for hash in &snap.chunks {
            let rel = chunk_rel_path(&self.cfg.prefix, hash);
            let gid = gmap.get(&format!("{hash}.bin")).map(String::as_str);
            let blob = self.get_object(&rel, gid).await?;
            let raw = decode_chunk(&blob, encryption_key)?;
            let got = sha256_hex(&raw);
            if got != *hash {
                return Err(format!("chunk {hash} hash mismatch (got {got})"));
            }
            total_bytes += raw.len() as u64;
        }
        Ok((snap.chunks.len(), total_bytes))
    }

    pub async fn prune_unreferenced_chunks(&self) -> Result<(usize, usize), String> {
        let snaps = self.list_snapshots().await?;
        let mut referenced: HashSet<String> = HashSet::new();
        for s in snaps {
            for h in s.chunks {
                referenced.insert(h);
            }
        }
        let mut deleted = 0usize;
        if self.cfg.provider == CloudProvider::Gdrive {
            let fid = self.gdrive_chunks_folder.as_deref().ok_or("missing chunks folder")?;
            let files = self.gdrive_list_folder_files(fid).await?;
            for (name, id) in files {
                if let Some(hash) = name.strip_suffix(".bin")
                    && !referenced.contains(hash)
                {
                    let rel = chunk_rel_path(&self.cfg.prefix, hash);
                    self.delete_object(&rel, Some(&id)).await?;
                    deleted += 1;
                }
            }
        } else {
            let existing = self.list_existing_chunks().await?;
            for hash in existing {
                if !referenced.contains(&hash) {
                    let rel = chunk_rel_path(&self.cfg.prefix, &hash);
                    self.delete_object(&rel, None).await?;
                    deleted += 1;
                }
            }
        }
        Ok((deleted, referenced.len()))
    }
}

/// Execute an incremental `pg_dump` snapshot via FastCDC deduplication onto `RemoteStorage`.
pub async fn run_incremental_cloud_backup(
    storage: Arc<RemoteStorage>,
    db: DbConfig,
    pg_dump_override: Option<String>,
    encrypt: bool,
    encryption_key: Option<String>,
    schema_version: Option<i64>,
    progress: Arc<RwLock<CloudBackupProgress>>,
) -> Result<CloudSnapshotManifest, String> {
    {
        let mut p = progress.write().await;
        *p = CloudBackupProgress {
            running: true,
            phase: "indexing remote chunks".to_owned(),
            message: Some("Listing existing remote deduplication index…".to_owned()),
            ..Default::default()
        };
    }

    let enc_key_opt = if encrypt {
        let k = encryption_key
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "ENCRYPTION_KEY is not set; disable chunk encryption or set ENCRYPTION_KEY".to_owned())?;
        Some(k.to_owned())
    } else {
        None
    };

    let mut existing = storage.list_existing_chunks().await?;
    let pg_dump = resolve_pg_dump_bin(pg_dump_override.as_deref())
        .ok_or_else(|| "pg_dump executable not found".to_owned())?;

    {
        let mut p = progress.write().await;
        p.phase = "streaming & uploading delta chunks".to_owned();
        p.message = Some(format!("Indexed {} existing remote chunks; streaming pg_dump…", existing.len()));
    }

    let mut cmd = Command::new(pg_dump);
    cmd.arg("--no-owner")
        .arg("--no-privileges")
        .arg("--format=plain")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_pg_env(&mut cmd, &db);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to start pg_dump: {e}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "failed to capture pg_dump stdout".to_owned())?;
    let stderr_thread = child.stderr.take().map(|se| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = se.take(64 * 1024).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    // Stream chunks synchronously through a bounded mpsc(4) so FastCDC stays <= 4 MB RAM
    // while async HTTP uploads overlap cleanly!
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<(String, Vec<u8>), String>>(4);
    let chunker = tokio::task::spawn_blocking(move || {
        let res = stream_fastcdc_chunks(stdout, |chunk| {
            let hash = sha256_hex(chunk);
            tx.blocking_send(Ok((hash, chunk.to_vec())))
                .map_err(|_| "chunk consumer dropped".to_owned())
        });
        if let Err(e) = &res {
            let _ = tx.blocking_send(Err(e.clone()));
            let _ = child.kill();
        }
        let status_res = child.wait();
        let err_buf = stderr_thread
            .and_then(|h| h.join().ok())
            .unwrap_or_default();
        match status_res {
            Ok(status) if !status.success() && res.is_ok() => {
                let _ = tx.blocking_send(Err(format!("pg_dump exited {status}: {}", err_buf.trim())));
            }
            Err(e) if res.is_ok() => {
                let _ = tx.blocking_send(Err(format!("pg_dump wait error: {e}")));
            }
            _ => {}
        }
    });

    let mut chunk_hashes = Vec::new();
    let mut total_raw_bytes = 0u64;
    let mut uploaded_bytes = 0u64;
    let mut uploaded_chunks = 0usize;
    let mut reused_chunks = 0usize;

    while let Some(item) = rx.recv().await {
        let (hash, raw_chunk) = item?;
        total_raw_bytes += raw_chunk.len() as u64;
        chunk_hashes.push(hash.clone());

        if existing.contains(&hash) {
            reused_chunks += 1;
        } else {
            let encoded = encode_chunk(&raw_chunk, enc_key_opt.as_deref())?;
            let rel = chunk_rel_path(&storage.cfg.prefix, &hash);
            storage.put_object(&rel, &encoded).await?;
            uploaded_bytes += encoded.len() as u64;
            uploaded_chunks += 1;
            existing.insert(hash);
        }

        let tot = chunk_hashes.len();
        let dedup_pct = if tot > 0 {
            ((reused_chunks as f64 / tot as f64) * 1000.0).round() / 10.0
        } else {
            0.0
        };
        let mut p = progress.write().await;
        p.chunks_total = tot;
        p.chunks_uploaded = uploaded_chunks;
        p.chunks_reused = reused_chunks;
        p.bytes_uploaded = uploaded_bytes;
        p.total_raw_bytes = total_raw_bytes;
        p.dedup_pct = dedup_pct;
    }

    chunker
        .await
        .map_err(|e| format!("chunker task join error: {e}"))?;

    let tot = chunk_hashes.len();
    let dedup_pct = if tot > 0 {
        ((reused_chunks as f64 / tot as f64) * 1000.0).round() / 10.0
    } else {
        0.0
    };
    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let manifest = CloudSnapshotManifest {
        id: format!("snap-{stamp}"),
        created_at: Utc::now().to_rfc3339(),
        schema_version,
        encrypted: encrypt,
        total_raw_bytes,
        uploaded_bytes,
        total_chunks: tot,
        uploaded_chunks,
        reused_chunks,
        dedup_pct,
        chunks: chunk_hashes,
    };

    let m_bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    storage
        .put_object(&snapshot_rel_path(&storage.cfg.prefix, &manifest.id), &m_bytes)
        .await?;

    {
        let mut p = progress.write().await;
        p.running = false;
        p.phase = "completed".to_owned();
        p.message = Some(format!(
            "Snapshot {} finished: {} chunks ({} reused, {} uploaded, {:.1}% dedup, {:.2} MB uploaded)",
            manifest.id,
            tot,
            reused_chunks,
            uploaded_chunks,
            dedup_pct,
            uploaded_bytes as f64 / (1024.0 * 1024.0)
        ));
    }

    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fastcdc_is_deterministic_and_deduplicates_appended_sql() {
        let mut dump_v1 = Vec::with_capacity(4 * 1024 * 1024);
        for i in 0..80_000u32 {
            dump_v1.extend_from_slice(
                format!("INSERT INTO positions VALUES ({i}, 31.2304, 121.4737, 80, 21.5);\n")
                    .as_bytes(),
            );
        }

        let mut chunks_v1 = Vec::new();
        stream_fastcdc_chunks(dump_v1.as_slice(), |c| {
            chunks_v1.push((sha256_hex(c), c.to_vec()));
            Ok(())
        })
        .unwrap();
        assert!(chunks_v1.len() >= 4, "expected >=4 CDC chunks");

        // Append 100 new rows -> tail changes, but prefix chunks must dedup cleanly
        let mut dump_v2 = dump_v1.clone();
        for i in 80_000..80_100u32 {
            dump_v2.extend_from_slice(
                format!("INSERT INTO positions VALUES ({i}, 31.2399, 121.4810, 79, 22.0);\n")
                    .as_bytes(),
            );
        }

        let existing: HashSet<String> = chunks_v1.iter().map(|(h, _)| h.clone()).collect();
        let mut v2_hashes = Vec::new();
        let mut reused = 0usize;
        let mut reassembled = Vec::new();
        stream_fastcdc_chunks(dump_v2.as_slice(), |c| {
            let h = sha256_hex(c);
            if existing.contains(&h) {
                reused += 1;
            }
            v2_hashes.push(h);
            reassembled.extend_from_slice(c);
            Ok(())
        })
        .unwrap();

        assert_eq!(reassembled, dump_v2);
        let dedup_ratio = reused as f64 / v2_hashes.len() as f64;
        assert!(
            dedup_ratio > 0.75,
            "expected high FastCDC dedup on append, got {reused}/{} ({:.1}%)",
            v2_hashes.len(),
            dedup_ratio * 100.0
        );
    }

    #[test]
    fn chunk_encode_decode_roundtrip_plaintext_and_encrypted() {
        let payload = b"CREATE TABLE test (id int);\nINSERT INTO test VALUES (1),(2);\n";
        let plain_blob = encode_chunk(payload, None).unwrap();
        assert_eq!(plain_blob[0], MAGIC_PLAIN_GZ);
        assert_eq!(decode_chunk(&plain_blob, None).unwrap(), payload);

        let enc_blob = encode_chunk(payload, Some("my-secret-key")).unwrap();
        assert_eq!(enc_blob[0], MAGIC_ENC_GZ);
        assert_eq!(decode_chunk(&enc_blob, Some("my-secret-key")).unwrap(), payload);
        assert!(decode_chunk(&enc_blob, Some("wrong-key")).is_err());
        assert!(decode_chunk(&enc_blob, None).is_err());
    }

    #[test]
    fn config_mask_preserves_existing_secrets() {
        let mut cfg = CloudBackupConfig {
            provider: CloudProvider::S3,
            s3_bucket: "tm-bak".into(),
            s3_access_key_id: "AKIA123".into(),
            s3_secret_access_key: "super-secret-key".into(),
            ..Default::default()
        };
        let masked = cfg.to_masked();
        assert!(masked.has_s3_secret_access_key);

        // Blank secret in patch must keep existing secret
        cfg.apply_patch(CloudBackupConfigPatch {
            s3_bucket: Some("tm-bak-2".into()),
            s3_secret_access_key: Some(String::new()),
            ..Default::default()
        });
        assert_eq!(cfg.s3_bucket, "tm-bak-2");
        assert_eq!(cfg.s3_secret_access_key, "super-secret-key");
    }

    #[test]
    fn aws_sigv4_produces_expected_format() {
        let dt = chrono::DateTime::parse_from_rfc3339("2026-12-16T04:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let hdrs = sign_s3_v4_headers(
            "GET",
            "s3.us-east-1.amazonaws.com",
            "/my-bucket/",
            "list-type=2&prefix=teslamate/",
            b"",
            "us-east-1",
            "AKIAEXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            dt,
        );
        assert_eq!(hdrs[0].1, "20261216T040000Z");
        assert!(hdrs[2].1.starts_with("AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/20261216/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="));
    }
}
