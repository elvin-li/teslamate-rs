use std::fs;
use std::path::Path;

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::error::{ApiError, Result};

const KEY_TAG: &[u8] = b"AES.GCM.V1";
const AAD: &[u8] = b"AES256GCM";
const IV_LEN: usize = 12;
const TAG_LEN: usize = 16;

/// 100% wire-compatible implementation of upstream `TeslaMate.Vault` (`Cloak 1.1.4` `Cloak.Ciphers.AES.GCM`).
/// - Key: `SHA256(encryption_key.as_bytes())`
/// - Wire: `TLV(0x01, len, "AES.GCM.V1") || IV (12B) || GCM AuthTag (16B) || Ciphertext`
/// - AAD: `"AES256GCM"`
#[derive(Clone)]
pub struct Vault {
    key: [u8; 32],
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault").field("key", &"[REDACTED]").finish()
    }
}

impl Drop for Vault {
    fn drop(&mut self) {
        for byte in &mut self.key {
            // SAFETY: `byte` is a valid aligned mutable reference into `self.key`.
            unsafe { std::ptr::write_volatile(byte, 0u8) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

impl Vault {
    pub fn new(encryption_key: &str) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(encryption_key.as_bytes());
        let digest = hasher.finalize();
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        Self { key }
    }

    pub fn from_env_or_files(import_dir: Option<&Path>) -> Option<Self> {
        if let Ok(k) = std::env::var("ENCRYPTION_KEY")
            && !k.is_empty()
        {
            return Some(Self::new(&k));
        }

        if let Some(dir) = import_dir
            && let Some(v) = Self::read_key_file(&dir.join("tm_encryption.key"))
        {
            return Some(v);
        }

        None
    }

    fn read_key_file(path: &Path) -> Option<Self> {
        let meta = fs::symlink_metadata(path).ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return None;
            }
        }
        let raw = fs::read_to_string(path).ok()?;
        let trimmed = raw.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            None
        } else {
            Some(Self::new(trimmed))
        }
    }

    pub fn encrypt(&self, plaintext: &str) -> Result<Vec<u8>> {
        let mut iv = [0u8; IV_LEN];
        rand::thread_rng().fill_bytes(&mut iv);
        self.encrypt_with_iv(plaintext, iv)
    }

    pub fn encrypt_with_iv(&self, plaintext: &str, iv: [u8; IV_LEN]) -> Result<Vec<u8>> {
        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| ApiError::Vault(format!("invalid key length: {e}")))?;

        let mut buf = plaintext.as_bytes().to_vec();
        let tag = cipher
            .encrypt_in_place_detached(Nonce::from_slice(&iv), AAD, &mut buf)
            .map_err(|e| ApiError::Vault(format!("encryption failed: {e}")))?;

        let mut out = Vec::with_capacity(2 + KEY_TAG.len() + IV_LEN + TAG_LEN + buf.len());
        encode_tlv(&mut out, KEY_TAG);
        out.extend_from_slice(&iv);
        out.extend_from_slice(tag.as_slice());
        out.extend_from_slice(&buf);
        Ok(out)
    }

    pub fn decrypt(&self, blob: &[u8]) -> Result<String> {
        let (tag, remainder) = decode_tlv(blob)?;
        if tag != KEY_TAG {
            return Err(ApiError::Vault(format!(
                "unsupported cipher tag: {:?}",
                String::from_utf8_lossy(tag)
            )));
        }
        if remainder.len() < IV_LEN + TAG_LEN {
            return Err(ApiError::Vault("ciphertext too short".to_owned()));
        }

        let (iv, rest) = remainder.split_at(IV_LEN);
        let (ciphertag, ciphertext) = rest.split_at(TAG_LEN);

        let cipher = Aes256Gcm::new_from_slice(&self.key)
            .map_err(|e| ApiError::Vault(format!("invalid key length: {e}")))?;

        let mut buf = ciphertext.to_vec();
        cipher
            .decrypt_in_place_detached(
                Nonce::from_slice(iv),
                AAD,
                &mut buf,
                Tag::from_slice(ciphertag),
            )
            .map_err(|_| ApiError::Vault("decryption failed (wrong ENCRYPTION_KEY or tampered blob)".to_owned()))?;

        String::from_utf8(buf).map_err(|e| ApiError::Vault(format!("invalid utf-8 plaintext: {e}")))
    }
}

fn encode_tlv(out: &mut Vec<u8>, tag: &[u8]) {
    out.push(0x01);
    let len = tag.len();
    if len < 128 {
        out.push(len as u8);
    } else {
        let bytes = len.to_be_bytes();
        let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(bytes.len() - 1);
        let len_bytes = &bytes[first_nz..];
        out.push(0x80 | (len_bytes.len() as u8));
        out.extend_from_slice(len_bytes);
    }
    out.extend_from_slice(tag);
}

fn decode_tlv(input: &[u8]) -> Result<(&[u8], &[u8])> {
    if input.len() < 2 {
        return Err(ApiError::Vault("missing TLV header".to_owned()));
    }
    if input[0] != 0x01 {
        return Err(ApiError::Vault("invalid Cloak TLV tag type byte".to_owned()));
    }
    let len_byte = input[1];
    let (header_len, tag_len) = if len_byte < 128 {
        (2usize, len_byte as usize)
    } else {
        let num_len_bytes = (len_byte & 0x7F) as usize;
        if num_len_bytes == 0 || num_len_bytes > std::mem::size_of::<usize>() {
            return Err(ApiError::Vault("invalid DER TLV length".to_owned()));
        }
        if input.len() < 2 + num_len_bytes || input[2] == 0 {
            return Err(ApiError::Vault("non-canonical or truncated DER TLV length".to_owned()));
        }
        let mut val = 0usize;
        for &b in &input[2..2 + num_len_bytes] {
            val = (val << 8) | (b as usize);
        }
        if val < 128 {
            return Err(ApiError::Vault("non-canonical short DER TLV length".to_owned()));
        }
        (2 + num_len_bytes, val)
    };

    let end = header_len
        .checked_add(tag_len)
        .ok_or_else(|| ApiError::Vault("TLV length overflow".to_owned()))?;
    if input.len() < end {
        return Err(ApiError::Vault("truncated TLV tag".to_owned()));
    }

    Ok((&input[header_len..end], &input[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_upstream_cloak_vectors() {
        let raw = include_str!("../../../tests/fixtures/vault_vectors.json");
        let parsed: serde_json::Value = serde_json::from_str(raw).unwrap();
        let vectors = parsed["vectors"].as_array().unwrap();
        assert!(!vectors.is_empty());

        for v in vectors {
            let key = v["encryption_key"].as_str().unwrap();
            let iv_hex = v["iv_hex"].as_str().unwrap();
            let plaintext = v["plaintext"].as_str().unwrap();
            let expected_hex = v["wire_hex"].as_str().unwrap();

            let iv_bytes = hex_to_bytes(iv_hex);
            let mut iv = [0u8; 12];
            iv.copy_from_slice(&iv_bytes);

            let vault = Vault::new(key);
            let encrypted = vault.encrypt_with_iv(plaintext, iv).unwrap();
            assert_eq!(bytes_to_hex(&encrypted), expected_hex);

            let decrypted = vault.decrypt(&encrypted).unwrap();
            assert_eq!(decrypted, plaintext);
        }
    }

    #[test]
    fn rejects_wrong_key_and_tampered_ciphertext() {
        let v1 = Vault::new("correct-horse-battery-staple");
        let v2 = Vault::new("wrong-key");
        let mut blob = v1.encrypt("secret-refresh-token").unwrap();
        assert!(v2.decrypt(&blob).is_err());

        let last = blob.len() - 1;
        blob[last] ^= 0xFF;
        assert!(v1.decrypt(&blob).is_err());
    }

    fn hex_to_bytes(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn bytes_to_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }
}
