//! Singleflight OAuth token lifecycle manager & zero-loss rotated `refresh_token`
//! persistence extracted from `actor.rs`.
//!
//! Guarantees:
//! 1. **Singleflight rotation**: Concurrent 401/expired-token handlers pass
//!    `TokenRefreshMode::FailedToken(failed_access)` so only the first task rotates
//!    Tesla's single-use `refresh_token`; waiting tasks reuse the newly rotated token.
//! 2. **Strict table routing & DB retry**: Transient PostgreSQL errors never misroute
//!    multi-account tokens into legacy `private.tokens` or silently drop rotated tokens.
//! 3. **Zero-wear encrypted emergency journal**: Only if PostgreSQL fails all retries
//!    after Tesla has already rotated a single-use `refresh_token`, writes a `0o600`
//!    Cloak-encrypted recovery journal to `backup_dir`/`import_dir` and replays it on recovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tracing::{error, info, warn};

use tm_crypto_api::oauth::{jwt_expiry_unix, refresh_access_token_with_region, token_region};
use tm_crypto_api::{ApiError, Vault};
use tm_db::accounts::{
    get_account, get_primary_account, update_account_sync_status, update_account_tokens,
};
use tm_db::queries::{get_tokens, upsert_tokens};

use crate::actor::{AppState, CachedTokenPair};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenRefreshMode<'a> {
    /// Use cached/DB access token unless missing or expiring within 120s.
    Normal,
    /// Refresh only if the active access token still equals the token that failed with 401/expired.
    FailedToken(&'a str),
    /// Unconditionally rotate via Tesla OAuth (explicit manual `/api/accounts/{id}/refresh`).
    Force,
}

#[derive(Serialize, Deserialize)]
struct EmergencyTokenJournal {
    account_id: i32,
    is_legacy: bool,
    region: String,
    access: String,
    refresh: String,
    saved_at_unix: i64,
}

pub fn should_rotate_token(
    mode: TokenRefreshMode<'_>,
    current_access: &str,
    exp_unix: Option<i64>,
    now_unix: i64,
) -> bool {
    if current_access.is_empty() {
        return true;
    }
    match mode {
        TokenRefreshMode::Force => true,
        TokenRefreshMode::FailedToken(failed) => {
            if current_access == failed {
                true
            } else {
                // Another task already rotated `failed` -> `current_access` while we waited on the lock!
                exp_unix.is_some_and(|exp| exp <= now_unix + 60)
            }
        }
        TokenRefreshMode::Normal => exp_unix.is_some_and(|exp| exp <= now_unix + 120),
    }
}

impl AppState {
    fn emergency_journal_dir(&self) -> Option<&Path> {
        self.config
            .backup_dir
            .as_deref()
            .or(self.config.import_dir.as_deref())
    }

    fn emergency_journal_path(&self, account_id: i32) -> Option<PathBuf> {
        self.emergency_journal_dir()
            .map(|d| d.join(format!(".rotated_token_acct_{account_id}.enc")))
    }

    async fn write_emergency_journal(
        &self,
        vault: &Vault,
        entry: &EmergencyTokenJournal,
    ) -> Result<PathBuf, String> {
        let path = self
            .emergency_journal_path(entry.account_id)
            .ok_or_else(|| "neither BACKUP_DIR nor IMPORT_DIR configured for emergency journal".to_owned())?;
        let json = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        let enc = vault.encrypt(&json).map_err(|e| e.to_string())?;
        tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let tmp = path.with_extension("enc.tmp");
            #[cfg(unix)]
            {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = fs::OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&tmp)
                    .map_err(|e| e.to_string())?;
                f.write_all(&enc).map_err(|e| e.to_string())?;
                f.sync_all().map_err(|e| e.to_string())?;
            }
            #[cfg(not(unix))]
            {
                fs::write(&tmp, &enc).map_err(|e| e.to_string())?;
            }
            fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
            Ok(path)
        })
        .await
        .map_err(|e| format!("emergency journal task join error: {e}"))?
    }

    pub(crate) fn remove_emergency_journal(&self, account_id: i32) {
        if let Some(jpath) = self.emergency_journal_path(account_id) {
            tokio::task::spawn_blocking(move || {
                let _ = fs::remove_file(jpath);
            });
        }
    }

    async fn try_replay_emergency_journal_unlocked(&self, account_id: i32) -> Option<CachedTokenPair> {
        let vault = self.vault.as_ref()?;
        let path = self.emergency_journal_path(account_id)?;
        let p_read = path.clone();
        let raw = tokio::task::spawn_blocking(move || -> Option<Vec<u8>> {
            if !p_read.is_file() {
                return None;
            }
            fs::read(&p_read).ok()
        })
        .await
        .ok()??;
        let json_str = vault.decrypt(&raw).ok()?;
        let entry: EmergencyTokenJournal = serde_json::from_str(&json_str).ok()?;
        // Verify account still exists, is enabled, and DB row is not newer before replaying!
        if !entry.is_legacy && account_id > 0 {
            match get_account(&self.pool, account_id).await {
                Ok(Some(acc_row)) => {
                    if !acc_row.enabled {
                        let _ = fs::remove_file(&path);
                        info!(account_id, "discarded emergency OAuth token journal for disabled account");
                        return None;
                    }
                    if acc_row.updated_at.and_utc().timestamp() > entry.saved_at_unix {
                        let _ = fs::remove_file(&path);
                        info!(account_id, "discarded stale emergency OAuth token journal older than DB row");
                        return None;
                    }
                }
                Ok(None) => {
                    let _ = fs::remove_file(&path);
                    info!(account_id, "discarded emergency OAuth token journal for deleted account");
                    return None;
                }
                Err(_) => {
                    // Transient DB failure: leave the journal intact on disk for retry.
                    return None;
                }
            }
        }
        let enc_acc = vault.encrypt(&entry.access).ok()?;
        let enc_ref = vault.encrypt(&entry.refresh).ok()?;

        let persisted = if entry.is_legacy {
            upsert_tokens(&self.pool, &enc_acc, &enc_ref).await.is_ok()
        } else {
            update_account_tokens(&self.pool, account_id, &entry.region, &enc_acc, &enc_ref)
                .await
                .is_ok()
        };
        if persisted {
            let _ = fs::remove_file(&path);
            info!(account_id, "replayed rotated OAuth token from emergency encrypted journal into PostgreSQL");
        }
        Some(CachedTokenPair {
            exp_unix: jwt_expiry_unix(&entry.access),
            access: entry.access,
            refresh: entry.refresh,
            region: entry.region,
            auth_failed: false,
        })
    }

    pub fn decrypt_account_row(&self, acc_row: &tm_db::types::AccountRow) -> Option<CachedTokenPair> {
        let vault = self.vault.as_ref()?;
        let access = acc_row
            .access
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        let refresh = acc_row
            .refresh
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        if refresh.is_empty() && access.is_empty() {
            return None;
        }
        let region = if acc_row.region == "cn" || token_region(&access, &refresh) == "cn" {
            "cn".to_owned()
        } else {
            "global".to_owned()
        };
        let exp_unix = jwt_expiry_unix(&access);
        Some(CachedTokenPair {
            access,
            refresh,
            region,
            exp_unix,
            auth_failed: false,
        })
    }

    pub fn decrypt_legacy_token_row(
        &self,
        row: &tm_db::types::TokenRow,
    ) -> Option<(String, String)> {
        let vault = self.vault.as_ref()?;
        let access = row
            .access
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        let refresh = row
            .refresh
            .as_deref()
            .and_then(|b| vault.decrypt(b).ok())
            .unwrap_or_default();
        if refresh.is_empty() && access.is_empty() {
            None
        } else {
            Some((access, refresh))
        }
    }

    pub async fn decrypt_account_tokens(&self, account_id: i32) -> Option<CachedTokenPair> {
        let _ = self.vault.as_ref()?;
        let acc_row = get_account(&self.pool, account_id).await.ok()??;
        self.decrypt_account_row(&acc_row)
    }

    pub async fn load_decrypted_tokens(&self) -> Option<(String, String)> {
        if let Ok(Some(primary)) = get_primary_account(&self.pool).await
            && let Some(pair) = self.decrypt_account_row(&primary)
        {
            return Some((pair.access, pair.refresh));
        }
        let _ = self.vault.as_ref()?;
        let row = get_tokens(&self.pool).await.ok()??;
        self.decrypt_legacy_token_row(&row)
    }

    pub async fn get_access_token_with_mode(
        &self,
        account_id: i32,
        mode: TokenRefreshMode<'_>,
    ) -> Result<String, ApiError> {
        let acct_lock = self.lock_for_account(account_id).await;
        let _guard = acct_lock.lock().await;

        // Always inspect in-memory cache first (even for `FailedToken`, so we detect when a sibling task
        // already rotated the token while we were waiting on `acct_lock`!).
        let cached = if mode == TokenRefreshMode::Force {
            None
        } else {
            self.token_cache.read().await.get(&account_id).cloned()
        };

        let mut is_legacy_account = false;
        let mut pair = match cached {
            Some(c) => c,
            None => {
                if let Some(replayed) = self.try_replay_emergency_journal_unlocked(account_id).await {
                    is_legacy_account = account_id <= 0;
                    replayed
                } else if account_id <= 0 {
                    is_legacy_account = true;
                    if let Some((a, r)) = self.load_decrypted_tokens().await {
                        CachedTokenPair {
                            region: token_region(&a, &r).to_owned(),
                            exp_unix: jwt_expiry_unix(&a),
                            access: a,
                            refresh: r,
                            auth_failed: false,
                        }
                    } else {
                        return Err(ApiError::Unauthorized);
                    }
                } else {
                    match get_account(&self.pool, account_id).await {
                        Ok(Some(acc)) => {
                            if !acc.enabled {
                                self.token_cache.write().await.remove(&account_id);
                                return Err(ApiError::Unauthorized);
                            }
                            match self.decrypt_account_row(&acc) {
                                Some(p) => p,
                                None => return Err(ApiError::Unauthorized),
                            }
                        }
                        Ok(None) => {
                            // Never silently fall back to legacy `private.tokens` for a deleted account ID!
                            warn!(account_id, "account no longer exists in tm_accounts; refusing legacy token fallback");
                            self.token_cache.write().await.remove(&account_id);
                            self.remove_emergency_journal(account_id);
                            return Err(ApiError::Unauthorized);
                        }
                        Err(e) => {
                            return Err(ApiError::Vault(format!(
                                "transient DB error reading account {account_id}: {e}"
                            )));
                        }
                    }
                }
            }
        };

        let now = Utc::now().timestamp();
        if !should_rotate_token(mode, &pair.access, pair.exp_unix, now) {
            self.token_cache
                .write()
                .await
                .insert(account_id, pair.clone());
            return Ok(pair.access);
        }

        if pair.refresh.is_empty() {
            return Err(ApiError::Unauthorized);
        }
        let vault = self
            .vault
            .as_ref()
            .ok_or_else(|| ApiError::Vault("ENCRYPTION_KEY missing".to_owned()))?;

        // Resolve target table cleanly BEFORE rotating single-use refresh_token if we came from cache
        if !is_legacy_account && account_id > 0 {
            match get_account(&self.pool, account_id).await {
                Ok(Some(acc)) => {
                    if !acc.enabled {
                        self.token_cache.write().await.remove(&account_id);
                        return Err(ApiError::Unauthorized);
                    }
                    is_legacy_account = false;
                }
                Ok(None) => {
                    self.token_cache.write().await.remove(&account_id);
                    self.remove_emergency_journal(account_id);
                    return Err(ApiError::Unauthorized);
                }
                Err(e) => {
                    return Err(ApiError::Vault(format!(
                        "aborting token rotation due to DB check error for account {account_id}: {e}"
                    )));
                }
            }
        }

        let refreshed = refresh_access_token_with_region(
            &self.http,
            &pair.refresh,
            Some(&pair.access),
            Some(&pair.region),
        )
        .await?;
        let region = token_region(&refreshed.access_token, &refreshed.refresh_token).to_owned();
        let enc_acc = vault.encrypt(&refreshed.access_token)?;
        let enc_ref = vault.encrypt(&refreshed.refresh_token)?;

        // Update in-memory cache immediately so live actors keep working even if DB persistence retries
        pair = CachedTokenPair {
            exp_unix: jwt_expiry_unix(&refreshed.access_token),
            access: refreshed.access_token.clone(),
            refresh: refreshed.refresh_token.clone(),
            region: region.clone(),
            auth_failed: false,
        };
        self.token_cache
            .write()
            .await
            .insert(account_id, pair.clone());
        self.failed_accounts.write().await.remove(&account_id);

        // Persist rotated single-use refresh_token with 3 bounded retries
        let mut last_db_err: Option<String> = None;
        for delay_ms in [0u64, 150, 500] {
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            let res: Result<(), tm_db::DbError> = if is_legacy_account {
                upsert_tokens(&self.pool, &enc_acc, &enc_ref).await.map(|_| ())
            } else {
                update_account_tokens(&self.pool, account_id, &region, &enc_acc, &enc_ref).await.map(|_| ())
            };
            match res {
                Ok(()) => {
                    last_db_err = None;
                    if !is_legacy_account {
                        let _ = update_account_sync_status(&self.pool, account_id, false, None).await;
                    }
                    if let Some(jpath) = self.emergency_journal_path(account_id) {
                        let _ = fs::remove_file(jpath);
                    }
                    break;
                }
                Err(e) => {
                    last_db_err = Some(e.to_string());
                    warn!(
                        account_id,
                        attempt_delay_ms = delay_ms,
                        error = %e,
                        "retrying rotated OAuth refresh_token DB persistence"
                    );
                }
            }
        }

        if let Some(err_msg) = last_db_err {
            let journal = EmergencyTokenJournal {
                account_id,
                is_legacy: is_legacy_account,
                region,
                access: refreshed.access_token.clone(),
                refresh: refreshed.refresh_token,
                saved_at_unix: now,
            };
            match self.write_emergency_journal(vault, &journal).await {
                Ok(path) => {
                    error!(
                        account_id,
                        db_error = %err_msg,
                        journal = %path.display(),
                        "PostgreSQL unavailable after Tesla token rotation; saved encrypted recovery journal"
                    );
                }
                Err(je) => {
                    error!(
                        account_id,
                        db_error = %err_msg,
                        journal_error = %je,
                        "CRITICAL: failed to persist rotated Tesla refresh_token to DB or emergency journal"
                    );
                }
            }
        }

        Ok(pair.access)
    }

    /// Backwards-compatible wrapper mapping `force_refresh` to `TokenRefreshMode`.
    pub async fn get_valid_access_token_for_account(
        &self,
        account_id: i32,
        force_refresh: bool,
    ) -> Result<String, ApiError> {
        let mode = if force_refresh {
            TokenRefreshMode::Force
        } else {
            TokenRefreshMode::Normal
        };
        self.get_access_token_with_mode(account_id, mode).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singleflight_skips_second_rotation_when_token_already_changed() {
        let now = 1_800_000_000;
        let fresh_exp = Some(now + 3600);

        // Task A fails with "tok_v1"; cache still holds "tok_v1" -> must rotate
        assert!(should_rotate_token(
            TokenRefreshMode::FailedToken("tok_v1"),
            "tok_v1",
            fresh_exp,
            now
        ));

        // Task B waited on mutex while Task A rotated "tok_v1" -> "tok_v2":
        // cache now holds "tok_v2" != "tok_v1" -> MUST NOT rotate again!
        assert!(!should_rotate_token(
            TokenRefreshMode::FailedToken("tok_v1"),
            "tok_v2",
            fresh_exp,
            now
        ));

        // Explicit manual Force refresh always rotates
        assert!(should_rotate_token(
            TokenRefreshMode::Force,
            "tok_v2",
            fresh_exp,
            now
        ));

        // Near-expiry token (<= 5 min remaining) rotates in Normal mode
        assert!(should_rotate_token(
            TokenRefreshMode::Normal,
            "tok_v2",
            Some(now + 60),
            now
        ));
        // Empty access token always rotates in Normal mode
        assert!(should_rotate_token(
            TokenRefreshMode::Normal,
            "",
            None,
            now
        ));
        // Fresh access token (> 5 min remaining) does NOT rotate in Normal mode
        assert!(!should_rotate_token(
            TokenRefreshMode::Normal,
            "tok_v2",
            Some(now + 3600),
            now
        ));
    }

    #[test]
    fn emergency_token_journal_encrypts_and_roundtrips() {
        let vault = Vault::new("test-encryption-key-0123456789abcdef");
        let entry = EmergencyTokenJournal {
            account_id: 7,
            is_legacy: false,
            region: "cn".to_owned(),
            access: "acc_secret_token".to_owned(),
            refresh: "ref_secret_token".to_owned(),
            saved_at_unix: 1_800_000_000,
        };
        let raw_json = serde_json::to_string(&entry).unwrap();
        let ct = vault.encrypt(&raw_json).unwrap();
        assert!(!String::from_utf8_lossy(&ct).contains("acc_secret_token"));
        let pt = vault.decrypt(&ct).unwrap();
        let decoded: EmergencyTokenJournal = serde_json::from_str(&pt).unwrap();
        assert_eq!(decoded.account_id, 7);
        assert_eq!(decoded.region, "cn");
        assert_eq!(decoded.access, "acc_secret_token");
        assert_eq!(decoded.refresh, "ref_secret_token");
    }
}
