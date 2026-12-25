use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::RwLock;

use tm_db::grafana_engine::{
    GrafanaQueryRequest, NormalizedDashboard, normalize_dashboard, query_grafana_dashboard,
    resolve_dashboard_vars, resolve_time_bounds, validate_read_only_sql,
};

use url::Url;

include!(concat!(env!("OUT_DIR"), "/embedded_dashboards.rs"));

pub fn is_valid_dashboard_uid(uid: &str) -> bool {
    !uid.is_empty()
        && uid.len() <= 128
        && uid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DashboardListItem {
    pub uid: String,
    pub title: String,
    pub folder: String,
    pub source: String,
    pub tags: Vec<String>,
    pub panel_count: usize,
}

const MAX_CACHE_ENTRIES: usize = 12;
const MAX_CACHE_TOTAL_BYTES: usize = 1536 * 1024;
const MAX_SINGLE_ENTRY_BYTES: usize = 512 * 1024;

const MAX_NORM_ENTRIES: usize = 4;
const NORM_TTL: Duration = Duration::from_secs(180);

#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn malloc_zone_pressure_relief(zone: *mut std::ffi::c_void, goal: usize) -> usize;
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// Ask the platform allocator to return freed arena/large-block pages to the OS.
pub fn trim_allocator_memory() {
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = malloc_zone_pressure_relief(std::ptr::null_mut(), 0);
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        let _ = malloc_trim(0);
    }
}

async fn trim_allocator_memory_async() {
    let _ = tokio::task::spawn_blocking(trim_allocator_memory).await;
}

pub fn gzip_bytes_fast(raw: &[u8]) -> std::io::Result<Bytes> {
    let mut enc = GzEncoder::new(Vec::with_capacity((raw.len() / 5).max(128)), Compression::fast());
    enc.write_all(raw)?;
    Ok(Bytes::from(enc.finish()?))
}

pub fn gunzip_bytes(gz: &[u8]) -> std::io::Result<Bytes> {
    let mut dec = GzDecoder::new(gz);
    let mut raw = Vec::with_capacity(gz.len().saturating_mul(4));
    dec.read_to_end(&mut raw)?;
    Ok(Bytes::from(raw))
}

fn mark_cached_true_and_gzip_inplace(raw: &mut Vec<u8>) -> Option<Bytes> {
    // GrafanaQueryResponse places `cached: false` as the trailing field; patch the last 6 bytes
    // in place without allocating a second multi-hundred-KB buffer.
    const NEEDLE: &[u8] = b"\"cached\":false}";
    if raw.ends_with(NEEDLE) {
        let keep = raw.len() - 6;
        raw.truncate(keep);
        raw.extend_from_slice(b"true}");
        let res = gzip_bytes_fast(raw).ok();
        raw.truncate(keep);
        raw.extend_from_slice(b"false}");
        return res;
    }
    let mut v: Value = serde_json::from_slice(raw).ok()?;
    if let Some(obj) = v.as_object_mut() {
        obj.insert("cached".to_owned(), Value::Bool(true));
    }
    let serialized = serde_json::to_vec(&v).ok()?;
    gzip_bytes_fast(&serialized).ok()
}

#[cfg(test)]
fn mark_cached_true_and_gzip(raw: &[u8]) -> Option<Bytes> {
    let mut buf = raw.to_vec();
    mark_cached_true_and_gzip_inplace(&mut buf)
}

#[derive(Debug)]
struct CachedEntry {
    inserted_at: Instant,
    ttl: Duration,
    last_access_seq: AtomicU64,
    gzip_bytes: Bytes,
}

pub struct DashCache {
    entries: RwLock<HashMap<String, CachedEntry>>,
    access_clock: AtomicU64,
}

impl DashCache {
    pub fn new() -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            access_clock: AtomicU64::new(1),
        }
    }

    pub async fn clear(&self) {
        self.entries.write().await.clear();
        trim_allocator_memory_async().await;
    }

    pub async fn evict_expired(&self) -> usize {
        let now = Instant::now();
        let mut map = self.entries.write().await;
        let before = map.len();
        map.retain(|_, v| now.duration_since(v.inserted_at) < v.ttl);
        before.saturating_sub(map.len())
    }

    async fn get(&self, key: &str) -> Option<Bytes> {
        let map = self.entries.read().await;
        if let Some(entry) = map.get(key)
            && entry.inserted_at.elapsed() < entry.ttl
        {
            let seq = self.access_clock.fetch_add(1, Ordering::Relaxed);
            entry.last_access_seq.store(seq, Ordering::Relaxed);
            return Some(entry.gzip_bytes.clone());
        }
        None
    }

    async fn put_gzip(&self, key: String, gzip_bytes: Bytes, is_historical: bool) {
        let gz_len = gzip_bytes.len();
        if gz_len > MAX_SINGLE_ENTRY_BYTES {
            return;
        }
        let mut evicted_any = false;
        {
            let mut map = self.entries.write().await;
            let now = Instant::now();
            let before = map.len();
            map.retain(|_, v| now.duration_since(v.inserted_at) < v.ttl);
            if map.len() < before {
                evicted_any = true;
            }
            let mut total_bytes: usize = map.values().map(|e| e.gzip_bytes.len()).sum();
            if let Some(existing) = map.remove(&key) {
                total_bytes = total_bytes.saturating_sub(existing.gzip_bytes.len());
            }
            while (map.len() >= MAX_CACHE_ENTRIES || total_bytes + gz_len > MAX_CACHE_TOTAL_BYTES)
                && !map.is_empty()
            {
                if let Some(lru_k) = map
                    .iter()
                    .min_by_key(|(_, v)| v.last_access_seq.load(Ordering::Relaxed))
                    .map(|(k, _)| k.clone())
                    && let Some(removed) = map.remove(&lru_k)
                {
                    total_bytes = total_bytes.saturating_sub(removed.gzip_bytes.len());
                    evicted_any = true;
                } else {
                    break;
                }
            }
            let seq = self.access_clock.fetch_add(1, Ordering::Relaxed);
            map.insert(
                key,
                CachedEntry {
                    inserted_at: now,
                    ttl: if is_historical {
                        Duration::from_secs(180)
                    } else {
                        Duration::from_secs(45)
                    },
                    last_access_seq: AtomicU64::new(seq),
                    gzip_bytes,
                },
            );
        }
        if evicted_any {
            trim_allocator_memory_async().await;
        }
    }
}

#[derive(Clone)]
enum DashboardSource {
    Builtin(&'static [u8]),
    Disk(PathBuf),
}

#[derive(Clone)]
struct CatalogEntry {
    meta: DashboardListItem,
    source_ref: DashboardSource,
}

struct CachedNorm {
    created_epoch: Instant,
    last_used_offset_ms: AtomicU64,
    norm: Arc<NormalizedDashboard>,
}

impl CachedNorm {
    fn new(now: Instant, norm: Arc<NormalizedDashboard>) -> Self {
        Self {
            created_epoch: now,
            last_used_offset_ms: AtomicU64::new(0),
            norm,
        }
    }

    fn touch(&self, now: Instant) {
        let ms = now.saturating_duration_since(self.created_epoch).as_millis() as u64;
        self.last_used_offset_ms.store(ms, Ordering::Relaxed);
    }

    fn idle_duration(&self, now: Instant) -> Duration {
        let used_ms = self.last_used_offset_ms.load(Ordering::Relaxed);
        let total_ms = now.saturating_duration_since(self.created_epoch).as_millis() as u64;
        Duration::from_millis(total_ms.saturating_sub(used_ms))
    }
}

fn decode_builtin_json(br: &[u8]) -> Option<Value> {
    let mut dec = brotli::Decompressor::new(br, 4096);
    let mut raw = Vec::new();
    dec.read_to_end(&mut raw).ok()?;
    serde_json::from_slice::<Value>(&raw).ok()
}

fn register_builtin_catalog(map: &mut HashMap<String, CatalogEntry>) {
    for meta in BUILTIN_DASHBOARDS {
        map.insert(
            meta.uid.to_owned(),
            CatalogEntry {
                meta: DashboardListItem {
                    uid: meta.uid.to_owned(),
                    title: meta.title.to_owned(),
                    folder: meta.folder.to_owned(),
                    source: "builtin".to_owned(),
                    tags: meta.tags.iter().map(|s| (*s).to_owned()).collect(),
                    panel_count: meta.panel_count,
                },
                source_ref: DashboardSource::Builtin(meta.br),
            },
        );
    }
}

pub struct GrafanaStore {
    override_dir: Option<PathBuf>,
    catalog: RwLock<HashMap<String, CatalogEntry>>,
    norm_cache: RwLock<HashMap<String, CachedNorm>>,
    inflight_norms: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Notify>>>,
    inflight_queries: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Notify>>>,
    version: AtomicU64,
    pub cache: DashCache,
}

struct SingleflightGuard<'a> {
    map: &'a std::sync::Mutex<HashMap<String, Arc<tokio::sync::Notify>>>,
    key: String,
}

impl Drop for SingleflightGuard<'_> {
    fn drop(&mut self) {
        if let Some(notify) = self
            .map
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key)
        {
            notify.notify_waiters();
        }
    }
}

impl GrafanaStore {
    pub fn load(override_dir: Option<PathBuf>) -> Self {
        let mut catalog = HashMap::new();
        register_builtin_catalog(&mut catalog);
        if let Some(dir) = &override_dir {
            load_dir_overrides(dir, dir, &mut catalog);
        }
        Self {
            override_dir,
            catalog: RwLock::new(catalog),
            norm_cache: RwLock::new(HashMap::new()),
            inflight_norms: std::sync::Mutex::new(HashMap::new()),
            inflight_queries: std::sync::Mutex::new(HashMap::new()),
            version: AtomicU64::new(1),
            cache: DashCache::new(),
        }
    }

    pub fn catalog_version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub async fn reload_overrides(&self) {
        let dir_opt = self.override_dir.clone();
        let fresh = tokio::task::spawn_blocking(move || {
            let mut m = HashMap::new();
            register_builtin_catalog(&mut m);
            if let Some(dir) = &dir_opt {
                load_dir_overrides(dir, dir, &mut m);
            }
            m
        })
        .await
        .unwrap_or_else(|_| {
            let mut m = HashMap::new();
            register_builtin_catalog(&mut m);
            m
        });
        *self.catalog.write().await = fresh;
        self.norm_cache.write().await.clear();
        self.cache.clear().await;
        self.version.fetch_add(1, Ordering::Release);
    }

    pub async fn evict_expired(&self) -> usize {
        let now = Instant::now();
        let evicted_norm = {
            let mut ncache = self.norm_cache.write().await;
            let before = ncache.len();
            ncache.retain(|_, v| v.idle_duration(now) < NORM_TTL);
            before.saturating_sub(ncache.len())
        };
        let evicted_resp = self.cache.evict_expired().await;
        if evicted_norm + evicted_resp > 0 {
            trim_allocator_memory_async().await;
        }
        evicted_norm + evicted_resp
    }

    pub async fn list(&self) -> Vec<DashboardListItem> {
        let map = self.catalog.read().await;
        let mut out: Vec<DashboardListItem> = map.values().map(|e| e.meta.clone()).collect();
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out
    }

    async fn load_norm(&self, uid: &str) -> Result<Arc<NormalizedDashboard>, String> {
        let now = Instant::now();
        {
            let ncache = self.norm_cache.read().await;
            if let Some(hit) = ncache.get(uid) {
                hit.touch(now);
                return Ok(Arc::clone(&hit.norm));
            }
        }

        let waiter = {
            let mut inflight = self
                .inflight_norms
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(n) = inflight.get(uid) {
                Some(Arc::clone(n))
            } else {
                inflight.insert(uid.to_owned(), Arc::new(tokio::sync::Notify::new()));
                None
            }
        };
        if let Some(notify) = waiter {
            let _ = tokio::time::timeout(Duration::from_secs(10), notify.notified()).await;
            let now2 = Instant::now();
            if let Some(hit) = self.norm_cache.read().await.get(uid) {
                hit.touch(now2);
                return Ok(Arc::clone(&hit.norm));
            }
        }
        let _sf_guard = SingleflightGuard {
            map: &self.inflight_norms,
            key: uid.to_owned(),
        };

        let entry = {
            let map = self.catalog.read().await;
            map.get(uid)
                .cloned()
                .ok_or_else(|| format!("dashboard uid '{uid}' not found"))?
        };

        let uid_owned = uid.to_owned();
        let norm = tokio::task::spawn_blocking(move || -> Result<Arc<NormalizedDashboard>, String> {
            let raw: Value = match &entry.source_ref {
                DashboardSource::Builtin(br) => decode_builtin_json(br)
                    .ok_or_else(|| format!("failed to decode builtin dashboard '{uid_owned}'"))?,
                DashboardSource::Disk(path) => {
                    let bytes = fs::read(path)
                        .map_err(|e| format!("failed to read dashboard {path:?}: {e}"))?;
                    serde_json::from_slice(&bytes)
                        .map_err(|e| format!("invalid dashboard JSON in {path:?}: {e}"))?
                }
            };
            Ok(Arc::new(normalize_dashboard(
                &raw,
                &entry.meta.folder,
                &entry.meta.source,
            )?))
        })
        .await
        .map_err(|e| format!("dashboard decode task failed: {e}"))??;

        {
            let mut ncache = self.norm_cache.write().await;
            ncache.retain(|_, v| v.idle_duration(now) < NORM_TTL);
            while ncache.len() >= MAX_NORM_ENTRIES {
                if let Some(oldest_k) = ncache
                    .iter()
                    .max_by_key(|(_, v)| v.idle_duration(now))
                    .map(|(k, _)| k.clone())
                {
                    ncache.remove(&oldest_k);
                } else {
                    break;
                }
            }
            ncache.insert(uid.to_owned(), CachedNorm::new(now, Arc::clone(&norm)));
        }

        Ok(norm)
    }

    pub async fn get_normalized(&self, pool: &PgPool, uid: &str) -> Result<NormalizedDashboard, String> {
        let mut norm = (*self.load_norm(uid).await?).clone();
        let req = GrafanaQueryRequest::default();
        let (from_ms, to_ms) = resolve_time_bounds(&req, &norm.time_from);
        let (_, _, resolved_vars) = resolve_dashboard_vars(pool, &norm, &req, from_ms, to_ms).await;
        norm.templating = resolved_vars
            .into_iter()
            .map(|mut v| {
                // Clear bogus upstream static defaults on detail pickers so active latest-in-window wins
                if (uid == "zm7wN6Zgz" && v.name == "drive_id" && v.current.as_deref() == Some("1514"))
                    || (uid == "BHhxFeZRz"
                        && v.name == "charging_process_id"
                        && v.current.as_deref() == Some("NULL"))
                {
                    v.current = None;
                }
                v
            })
            .collect();
        Ok(norm)
    }

    pub async fn query_encoded(
        &self,
        pool: &PgPool,
        uid: &str,
        req: &GrafanaQueryRequest,
        accept_gzip: bool,
    ) -> Result<(Bytes, bool), String> {
        let norm = self.load_norm(uid).await?;
        let cache_key = build_cache_key(uid, req);
        if let Some(gz_bytes) = self.cache.get(&cache_key).await {
            return Self::decode_cached_hit(gz_bytes, accept_gzip).await;
        }

        let waiter = {
            let mut inflight = self
                .inflight_queries
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(n) = inflight.get(&cache_key) {
                Some(Arc::clone(n))
            } else {
                inflight.insert(cache_key.clone(), Arc::new(tokio::sync::Notify::new()));
                None
            }
        };
        if let Some(notify) = waiter {
            let _ = tokio::time::timeout(Duration::from_secs(30), notify.notified()).await;
            if let Some(gz_bytes) = self.cache.get(&cache_key).await {
                return Self::decode_cached_hit(gz_bytes, accept_gzip).await;
            }
        }
        let _sf_guard = SingleflightGuard {
            map: &self.inflight_queries,
            key: cache_key.clone(),
        };

        let resp = query_grafana_dashboard(pool, &norm, uid, req)
            .await
            .map_err(|e| e.to_string())?;
        let mut raw_vec = serde_json::to_vec(&resp).map_err(|e| e.to_string())?;
        drop(resp);

        let raw_len = raw_vec.len();
        let (gz_cached, out) = if raw_len >= 16 * 1024 {
            tokio::task::spawn_blocking(move || -> Result<(Option<Bytes>, (Bytes, bool)), String> {
                if accept_gzip && raw_len >= 1024 {
                    let gz = gzip_bytes_fast(&raw_vec).map_err(|e| e.to_string())?;
                    let gz_cached = if gz.len() <= MAX_SINGLE_ENTRY_BYTES {
                        mark_cached_true_and_gzip_inplace(&mut raw_vec)
                    } else {
                        None
                    };
                    Ok((gz_cached, (gz, true)))
                } else {
                    let gz_cached = mark_cached_true_and_gzip_inplace(&mut raw_vec);
                    Ok((gz_cached, (Bytes::from(raw_vec), false)))
                }
            })
            .await
            .map_err(|e| format!("gzip task failed: {e}"))??
        } else if accept_gzip && raw_len >= 1024 {
            let gz = gzip_bytes_fast(&raw_vec).map_err(|e| e.to_string())?;
            let gz_cached = if gz.len() <= MAX_SINGLE_ENTRY_BYTES {
                mark_cached_true_and_gzip_inplace(&mut raw_vec)
            } else {
                None
            };
            (gz_cached, (gz, true))
        } else {
            let gz_cached = mark_cached_true_and_gzip_inplace(&mut raw_vec);
            (gz_cached, (Bytes::from(raw_vec), false))
        };

        if let Some(gz_cached) = gz_cached {
            let now_ms = chrono::Utc::now().timestamp_millis();
            let is_historical = req.to_ms.is_some_and(|t| t < now_ms - 300_000);
            self.cache.put_gzip(cache_key, gz_cached, is_historical).await;
        }

        if raw_len > 64 * 1024 {
            trim_allocator_memory_async().await;
        }
        Ok(out)
    }

    async fn decode_cached_hit(gz_bytes: Bytes, accept_gzip: bool) -> Result<(Bytes, bool), String> {
        if accept_gzip {
            return Ok((gz_bytes, true));
        }
        let raw = if gz_bytes.len() >= 16 * 1024 {
            tokio::task::spawn_blocking(move || gunzip_bytes(&gz_bytes))
                .await
                .map_err(|e| format!("cache gunzip join error: {e}"))?
                .map_err(|e| format!("cache gunzip error: {e}"))?
        } else {
            gunzip_bytes(&gz_bytes).map_err(|e| format!("cache gunzip error: {e}"))?
        };
        Ok((raw, false))
    }

    pub async fn import_json(&self, raw: Value) -> Result<DashboardListItem, String> {
        let uid = raw
            .get("uid")
            .and_then(|v| v.as_str())
            .filter(|s| is_valid_dashboard_uid(s))
            .ok_or_else(|| "imported Grafana JSON requires alphanumeric/dash/underscore 'uid' (max 128 chars)".to_owned())?
            .to_owned();
        // Validate every SQL target and templating query is strictly read-only SELECT/WITH
        let norm = normalize_dashboard(&raw, "custom", "custom")?;
        for tv in &norm.templating {
            if tv.kind == "query"
                && let Some(q) = tv.raw_query_sql.as_deref()
                && !q.trim().is_empty()
            {
                validate_read_only_sql(q)?;
            }
        }
        for p in &norm.panels {
            for t in &p.targets {
                validate_read_only_sql(&t.raw_sql)?;
            }
        }
        let dir = self
            .override_dir
            .as_ref()
            .ok_or_else(|| "GRAFANA_DASHBOARDS_DIR or BACKUP_DIR must be set for custom dashboards".to_owned())?;
        let custom_dir = dir.join("custom");
        let path = custom_dir.join(format!("{uid}.json"));
        let pretty = serde_json::to_vec_pretty(&raw).map_err(|e| e.to_string())?;
        let path_write = path.clone();
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            fs::create_dir_all(&custom_dir)
                .map_err(|e| format!("failed to create custom dashboards dir: {e}"))?;
            fs::write(&path_write, &pretty).map_err(|e| format!("failed to save dashboard: {e}"))
        })
        .await
        .map_err(|e| format!("dashboard write join error: {e}"))??;

        let meta = DashboardListItem {
            uid: uid.clone(),
            title: norm.title.clone(),
            folder: "custom".to_owned(),
            source: "custom".to_owned(),
            tags: norm.tags.clone(),
            panel_count: norm.panels.len(),
        };
        {
            let mut map = self.catalog.write().await;
            map.insert(
                uid.clone(),
                CatalogEntry {
                    meta: meta.clone(),
                    source_ref: DashboardSource::Disk(path),
                },
            );
        }
        {
            let now = Instant::now();
            let mut ncache = self.norm_cache.write().await;
            ncache.retain(|_, v| v.idle_duration(now) < NORM_TTL);
            while ncache.len() >= MAX_NORM_ENTRIES {
                if let Some(oldest_k) = ncache
                    .iter()
                    .max_by_key(|(_, v)| v.idle_duration(now))
                    .map(|(k, _)| k.clone())
                {
                    ncache.remove(&oldest_k);
                } else {
                    break;
                }
            }
            ncache.insert(uid, CachedNorm::new(now, Arc::new(norm)));
        }
        self.cache.clear().await;
        self.version.fetch_add(1, Ordering::Release);
        Ok(meta)
    }

    pub async fn delete_custom(&self, uid: &str) -> Result<(), String> {
        if !is_valid_dashboard_uid(uid) {
            return Err("invalid dashboard uid".to_owned());
        }
        let dir = self
            .override_dir
            .as_ref()
            .ok_or_else(|| "GRAFANA_DASHBOARDS_DIR is not configured".to_owned())?;
        let candidate = dir.join("custom").join(format!("{uid}.json"));
        let synced = dir.join(format!("{uid}.json"));
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            if candidate.is_file() {
                fs::remove_file(&candidate).map_err(|e| e.to_string())
            } else if synced.is_file() {
                fs::remove_file(&synced).map_err(|e| e.to_string())
            } else {
                Err("cannot delete built-in dashboard (only synced/custom overrides)".to_owned())
            }
        })
        .await
        .map_err(|e| format!("dashboard delete join error: {e}"))??;
        self.reload_overrides().await;
        Ok(())
    }

    pub async fn sync_from_upstream(&self, http: &Client) -> Result<usize, String> {
        let dir = self
            .override_dir
            .as_ref()
            .ok_or_else(|| "GRAFANA_DASHBOARDS_DIR or BACKUP_DIR must be set for upstream sync".to_owned())?;
        fs::create_dir_all(dir).map_err(|e| format!("failed to create {dir:?}: {e}"))?;

        let count = sync_github_tree(
            http,
            "https://api.github.com/repos/teslamate-org/teslamate/contents/grafana/dashboards",
            dir,
            0,
        )
        .await?;
        self.reload_overrides().await;
        Ok(count)
    }
}

fn is_safe_github_entry_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
}

fn validate_github_url(raw: &str, allow_raw: bool) -> Result<(), String> {
    let parsed = Url::parse(raw).map_err(|e| format!("invalid GitHub URL: {e}"))?;
    if parsed.scheme() != "https" {
        return Err("GitHub URL must use https".to_owned());
    }
    match parsed.host_str() {
        Some("api.github.com") => Ok(()),
        Some("raw.githubusercontent.com") if allow_raw => Ok(()),
        other => Err(format!("disallowed GitHub host: {:?}", other)),
    }
}

fn sync_github_tree<'a>(
    http: &'a Client,
    api_url: &'a str,
    dest_dir: &'a Path,
    depth: usize,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<usize, String>> + Send + 'a>> {
    Box::pin(async move {
        if depth >= 4 {
            return Err("GitHub dashboard tree exceeds max recursion depth".to_owned());
        }
        validate_github_url(api_url, false)?;
        let resp = http
            .get(api_url)
            .header("User-Agent", "teslamate-rs")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| format!("GitHub API request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("GitHub API error {}", resp.status()));
        }
        let items: Vec<Value> = resp.json().await.map_err(|e| e.to_string())?;
        let mut count = 0usize;
        for item in items {
            let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !is_safe_github_entry_name(name) {
                continue;
            }
            if kind == "dir" {
                let sub_dir = dest_dir.join(name);
                fs::create_dir_all(&sub_dir).map_err(|e| e.to_string())?;
                if let Some(sub_url) = item.get("url").and_then(|v| v.as_str()) {
                    count += sync_github_tree(http, sub_url, &sub_dir, depth + 1).await?;
                }
            } else if kind == "file" && name.ends_with(".json")
                && let Some(dl_url) = item.get("download_url").and_then(|v| v.as_str())
            {
                validate_github_url(dl_url, true)?;
                let dl_resp = http
                    .get(dl_url)
                    .header("User-Agent", "teslamate-rs")
                    .send()
                    .await
                    .map_err(|e| format!("download {name} failed: {e}"))?;
                if !dl_resp.status().is_success() {
                    return Err(format!("download {name} failed: HTTP {}", dl_resp.status()));
                }
                let json_bytes = dl_resp.bytes().await.map_err(|e| e.to_string())?;
                if serde_json::from_slice::<Value>(&json_bytes).is_ok() {
                    fs::write(dest_dir.join(name), &json_bytes).map_err(|e| e.to_string())?;
                    count += 1;
                }
            }
        }
        Ok(count)
    })
}

fn folder_from_rel(rel: &str) -> String {
    if rel.starts_with("internal/") {
        "Internal".to_owned()
    } else if rel.starts_with("reports/") {
        "Reports".to_owned()
    } else if rel.starts_with("custom/") {
        "custom".to_owned()
    } else {
        "General".to_owned()
    }
}

fn count_raw_panels(raw: &Value) -> usize {
    let mut count = 0usize;
    if let Some(panels) = raw.get("panels").and_then(|v| v.as_array()) {
        for p in panels {
            count += 1;
            if p.get("type").and_then(|v| v.as_str()) == Some("row")
                && let Some(children) = p.get("panels").and_then(|v| v.as_array())
            {
                count += children.len();
            }
        }
    }
    count
}

fn load_dir_overrides(root: &Path, cur: &Path, map: &mut HashMap<String, CatalogEntry>) {
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            load_dir_overrides(root, &p, map);
        } else if ft.is_file()
            && p.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = fs::read(&p)
            && let Ok(raw) = serde_json::from_slice::<Value>(&bytes)
            && let Some(uid) = raw
                .get("uid")
                .and_then(|v| v.as_str())
                .filter(|s| is_valid_dashboard_uid(s))
        {
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let source = if rel.starts_with("custom/") { "custom" } else { "synced" };
            let folder = folder_from_rel(&rel);
            let title = raw
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(uid)
                .to_owned();
            let tags = raw
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            map.insert(
                uid.to_owned(),
                CatalogEntry {
                    meta: DashboardListItem {
                        uid: uid.to_owned(),
                        title,
                        folder,
                        source: source.to_owned(),
                        tags,
                        panel_count: count_raw_panels(&raw),
                    },
                    source_ref: DashboardSource::Disk(p),
                },
            );
        }
    }
}

fn build_cache_key(uid: &str, req: &GrafanaQueryRequest) -> String {
    // Round dynamic `now` timestamps to 30s buckets so rapid refreshes hit cache cleanly
    let bucket_from = req.from_ms.map(|m| m / 30_000).unwrap_or(-1);
    let bucket_to = req.to_ms.map(|m| m / 30_000).unwrap_or(-1);
    let mut pairs: Vec<(&String, &String)> = req.vars.iter().collect();
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    // Length-prefixed encoding prevents delimiter collisions when `$location` contains `&`, `=`, or `|`
    let mut vars_str = String::with_capacity(pairs.len() * 16);
    for (k, v) in pairs {
        use std::fmt::Write as _;
        let _ = write!(vars_str, "{}:{}={}:{};", k.len(), k, v.len(), v);
    }
    let pids = req
        .panel_ids
        .as_ref()
        .map(|v| {
            let mut s = v.clone();
            s.sort_unstable();
            s.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        })
        .unwrap_or_default();
    let tz_key = req
        .tz_name
        .as_deref()
        .and_then(tm_db::grafana_engine::sanitize_iana_tz_syntax)
        .unwrap_or("");
    format!(
        "{}:{uid}|{bucket_from}|{bucket_to}|{}|{}:{tz_key}|{vars_str}|{pids}",
        uid.len(),
        req.tz_offset_mins.unwrap_or(0),
        tz_key.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tm_db::grafana_engine::{ColumnDef, ColumnarDataFrame, GrafanaQueryResponse, PanelQueryResult};

    fn dummy_raw(rows: usize) -> Vec<u8> {
        let mut panels = HashMap::new();
        panels.insert(
            "1".to_owned(),
            PanelQueryResult {
                panel_id: 1,
                frames: vec![ColumnarDataFrame {
                    ref_id: "A".to_owned(),
                    columns: vec![
                        ColumnDef { name: "time".to_owned(), kind: "time".to_owned() },
                        ColumnDef { name: "val".to_owned(), kind: "number".to_owned() },
                    ],
                    cols: vec![
                        (0..rows).map(|i| serde_json::json!(i)).collect(),
                        (0..rows).map(|i| serde_json::json!(i)).collect(),
                    ],
                    row_count: rows,
                    elapsed_ms: 1,
                    error: None,
                }],
                error: None,
                shared_from_panel_id: None,
            },
        );
        let resp = GrafanaQueryResponse {
            uid: "test".to_owned(),
            from_ms: 0,
            to_ms: 1000,
            resolved_vars: HashMap::new(),
            resolved_var_texts: HashMap::new(),
            panels,
            elapsed_ms: 1,
            cached: false,
        };
        serde_json::to_vec(&resp).unwrap()
    }

    #[tokio::test]
    async fn dash_cache_enforces_entry_and_byte_budget() {
        let cache = DashCache::new();
        // Oversized single entry (>512KB compressed) must not be cached
        let huge = Bytes::from(vec![b'x'; MAX_SINGLE_ENTRY_BYTES + 1024]);
        cache.put_gzip("huge".to_owned(), huge, false).await;
        assert!(cache.get("huge").await.is_none());

        // Inserting more than MAX_CACHE_ENTRIES evicts oldest entries cleanly and sets cached=true
        for i in 0..20 {
            let raw = dummy_raw(10);
            let gz = mark_cached_true_and_gzip(&raw).unwrap();
            cache.put_gzip(format!("k{i}"), gz, false).await;
        }
        let len = cache.entries.read().await.len();
        assert!(len <= MAX_CACHE_ENTRIES);
        let hit = cache.get("k19").await.expect("latest entry cached");
        let dec = gunzip_bytes(&hit).unwrap();
        let parsed: Value = serde_json::from_slice(&dec).unwrap();
        assert_eq!(parsed.get("cached").and_then(|v| v.as_bool()), Some(true));
    }

    #[test]
    fn build_cache_key_prevents_delimiter_collisions_on_arbitrary_filter_strings() {
        let mut r1 = GrafanaQueryRequest::default();
        r1.vars.insert("a".to_owned(), "1&b=2".to_owned());

        let mut r2 = GrafanaQueryRequest::default();
        r2.vars.insert("a".to_owned(), "1".to_owned());
        r2.vars.insert("b".to_owned(), "2".to_owned());

        assert_ne!(
            build_cache_key("Y8upc6ZRk", &r1),
            build_cache_key("Y8upc6ZRk", &r2),
            "distinct variable maps containing '&' and '=' must never collide in cache key"
        );
    }
}
