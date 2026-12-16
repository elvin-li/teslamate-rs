use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::RwLock;

use tm_db::grafana_engine::{
    GrafanaQueryRequest, GrafanaQueryResponse, NormalizedDashboard, normalize_dashboard,
    query_grafana_dashboard, resolve_dashboard_vars, resolve_time_bounds, validate_read_only_sql,
};

include!(concat!(env!("OUT_DIR"), "/embedded_dashboards.rs"));

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DashboardListItem {
    pub uid: String,
    pub title: String,
    pub folder: String,
    pub source: String,
    pub tags: Vec<String>,
    pub panel_count: usize,
}

#[derive(Clone, Debug)]
struct CachedEntry {
    inserted_at: Instant,
    ttl: Duration,
    resp: GrafanaQueryResponse,
}

pub struct DashCache {
    entries: RwLock<HashMap<String, CachedEntry>>,
}

impl DashCache {
    pub fn new() -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
        }
    }

    pub async fn clear(&self) {
        self.entries.write().await.clear();
    }

    async fn get(&self, key: &str) -> Option<GrafanaQueryResponse> {
        let map = self.entries.read().await;
        if let Some(entry) = map.get(key)
            && entry.inserted_at.elapsed() < entry.ttl
        {
            let mut r = entry.resp.clone();
            r.cached = true;
            return Some(r);
        }
        None
    }

    async fn put(&self, key: String, resp: GrafanaQueryResponse, is_historical: bool) {
        let mut map = self.entries.write().await;
        let now = Instant::now();
        map.retain(|_, v| now.duration_since(v.inserted_at) < v.ttl);
        if map.len() >= 64
            && let Some(oldest_k) = map
                .iter()
                .min_by_key(|(_, v)| v.inserted_at)
                .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_k);
        }
        map.insert(
            key,
            CachedEntry {
                inserted_at: now,
                ttl: if is_historical {
                    Duration::from_secs(300)
                } else {
                    Duration::from_secs(60)
                },
                resp,
            },
        );
    }
}

pub struct StoredDashboard {
    pub uid: String,
    pub title: String,
    pub folder: String,
    pub source: String, // "builtin" | "synced" | "custom"
    pub raw: Value,
}

pub struct GrafanaStore {
    override_dir: Option<PathBuf>,
    map: RwLock<HashMap<String, StoredDashboard>>,
    pub cache: DashCache,
}

impl GrafanaStore {
    pub fn load(override_dir: Option<PathBuf>) -> Self {
        let mut map = HashMap::new();
        for (rel_path, raw_str) in BUILTIN_DASHBOARDS {
            if let Ok(raw) = serde_json::from_str::<Value>(raw_str)
                && let Some(uid) = raw.get("uid").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            {
                let folder = folder_from_rel(rel_path);
                let title = raw
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(uid)
                    .to_owned();
                map.insert(
                    uid.to_owned(),
                    StoredDashboard {
                        uid: uid.to_owned(),
                        title,
                        folder,
                        source: "builtin".to_owned(),
                        raw,
                    },
                );
            }
        }
        if let Some(dir) = &override_dir {
            load_dir_overrides(dir, dir, &mut map);
        }
        Self {
            override_dir,
            map: RwLock::new(map),
            cache: DashCache::new(),
        }
    }

    pub async fn reload_overrides(&self) {
        let mut fresh = HashMap::new();
        for (rel_path, raw_str) in BUILTIN_DASHBOARDS {
            if let Ok(raw) = serde_json::from_str::<Value>(raw_str)
                && let Some(uid) = raw.get("uid").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
            {
                let folder = folder_from_rel(rel_path);
                let title = raw
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or(uid)
                    .to_owned();
                fresh.insert(
                    uid.to_owned(),
                    StoredDashboard {
                        uid: uid.to_owned(),
                        title,
                        folder,
                        source: "builtin".to_owned(),
                        raw,
                    },
                );
            }
        }
        if let Some(dir) = &self.override_dir {
            load_dir_overrides(dir, dir, &mut fresh);
        }
        *self.map.write().await = fresh;
        self.cache.clear().await;
    }

    pub async fn list(&self) -> Vec<DashboardListItem> {
        let map = self.map.read().await;
        let mut out: Vec<DashboardListItem> = map
            .values()
            .map(|d| {
                let tags = d
                    .raw
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|x| x.as_str().map(ToOwned::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                let panel_count = d
                    .raw
                    .get("panels")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .map(|p| {
                                1 + p
                                    .get("panels")
                                    .and_then(|c| c.as_array())
                                    .map_or(0, Vec::len)
                            })
                            .sum()
                    })
                    .unwrap_or(0);
                DashboardListItem {
                    uid: d.uid.clone(),
                    title: d.title.clone(),
                    folder: d.folder.clone(),
                    source: d.source.clone(),
                    tags,
                    panel_count,
                }
            })
            .collect();
        out.sort_by(|a, b| a.title.cmp(&b.title));
        out
    }

    pub async fn get_normalized(&self, pool: &PgPool, uid: &str) -> Result<NormalizedDashboard, String> {
        let (folder, source, raw) = {
            let map = self.map.read().await;
            let d = map
                .get(uid)
                .ok_or_else(|| format!("dashboard uid '{uid}' not found"))?;
            (d.folder.clone(), d.source.clone(), d.raw.clone())
        };
        let mut norm = normalize_dashboard(&raw, &folder, &source)?;
        let req = GrafanaQueryRequest::default();
        let (from_ms, to_ms) = resolve_time_bounds(&req, &norm.time_from);
        let (_, _, resolved_vars) = resolve_dashboard_vars(pool, &raw, &req, from_ms, to_ms).await;
        norm.templating = resolved_vars;
        Ok(norm)
    }

    pub async fn query(
        &self,
        pool: &PgPool,
        uid: &str,
        req: &GrafanaQueryRequest,
    ) -> Result<GrafanaQueryResponse, String> {
        let raw = {
            let map = self.map.read().await;
            map.get(uid)
                .map(|d| d.raw.clone())
                .ok_or_else(|| format!("dashboard uid '{uid}' not found"))?
        };
        let cache_key = build_cache_key(uid, req);
        if let Some(hit) = self.cache.get(&cache_key).await {
            return Ok(hit);
        }
        let resp = query_grafana_dashboard(pool, &raw, uid, req)
            .await
            .map_err(|e| e.to_string())?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let is_historical = req.to_ms.is_some_and(|t| t < now_ms - 300_000);
        self.cache.put(cache_key, resp.clone(), is_historical).await;
        Ok(resp)
    }

    pub async fn import_json(&self, raw: Value) -> Result<DashboardListItem, String> {
        let uid = raw
            .get("uid")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
            .ok_or_else(|| "imported Grafana JSON requires alphanumeric/dash/underscore 'uid'".to_owned())?
            .to_owned();
        // Validate every SQL target is strictly read-only SELECT/WITH
        let norm = normalize_dashboard(&raw, "custom", "custom")?;
        for p in &norm.panels {
            for t in &p.targets {
                validate_read_only_sql(&t.raw_sql)?;
            }
        }
        if let Some(dir) = &self.override_dir {
            let custom_dir = dir.join("custom");
            fs::create_dir_all(&custom_dir)
                .map_err(|e| format!("failed to create custom dashboards dir: {e}"))?;
            let path = custom_dir.join(format!("{uid}.json"));
            let pretty = serde_json::to_vec_pretty(&raw).map_err(|e| e.to_string())?;
            fs::write(&path, &pretty).map_err(|e| format!("failed to save dashboard: {e}"))?;
        }
        {
            let mut map = self.map.write().await;
            map.insert(
                uid.clone(),
                StoredDashboard {
                    uid: uid.clone(),
                    title: norm.title.clone(),
                    folder: "custom".to_owned(),
                    source: "custom".to_owned(),
                    raw,
                },
            );
        }
        self.cache.clear().await;
        Ok(DashboardListItem {
            uid,
            title: norm.title,
            folder: "custom".to_owned(),
            source: "custom".to_owned(),
            tags: norm.tags,
            panel_count: norm.panels.len(),
        })
    }

    pub async fn delete_custom(&self, uid: &str) -> Result<(), String> {
        let dir = self
            .override_dir
            .as_ref()
            .ok_or_else(|| "GRAFANA_DASHBOARDS_DIR is not configured".to_owned())?;
        let candidate = dir.join("custom").join(format!("{uid}.json"));
        let synced = dir.join(format!("{uid}.json"));
        if candidate.is_file() {
            fs::remove_file(&candidate).map_err(|e| e.to_string())?;
        } else if synced.is_file() {
            fs::remove_file(&synced).map_err(|e| e.to_string())?;
        } else {
            return Err("cannot delete built-in dashboard (only synced/custom overrides)".to_owned());
        }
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
        )
        .await?;
        self.reload_overrides().await;
        Ok(count)
    }
}

fn sync_github_tree<'a>(
    http: &'a Client,
    api_url: &'a str,
    dest_dir: &'a Path,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<usize, String>> + Send + 'a>> {
    Box::pin(async move {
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
            if kind == "dir" && !name.is_empty() && name != "." && name != ".." {
                let sub_dir = dest_dir.join(name);
                fs::create_dir_all(&sub_dir).map_err(|e| e.to_string())?;
                if let Some(sub_url) = item.get("url").and_then(|v| v.as_str()) {
                    count += sync_github_tree(http, sub_url, &sub_dir).await?;
                }
            } else if kind == "file" && name.ends_with(".json")
                && let Some(dl_url) = item.get("download_url").and_then(|v| v.as_str())
            {
                let json_bytes = http
                    .get(dl_url)
                    .header("User-Agent", "teslamate-rs")
                    .send()
                    .await
                    .map_err(|e| format!("download {name} failed: {e}"))?
                    .bytes()
                    .await
                    .map_err(|e| e.to_string())?;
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

fn load_dir_overrides(root: &Path, cur: &Path, map: &mut HashMap<String, StoredDashboard>) {
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            load_dir_overrides(root, &p, map);
        } else if p.is_file()
            && p.extension().is_some_and(|e| e == "json")
            && let Ok(bytes) = fs::read(&p)
            && let Ok(raw) = serde_json::from_slice::<Value>(&bytes)
            && let Some(uid) = raw.get("uid").and_then(|v| v.as_str()).filter(|s| !s.is_empty())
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
            map.insert(
                uid.to_owned(),
                StoredDashboard {
                    uid: uid.to_owned(),
                    title,
                    folder,
                    source: source.to_owned(),
                    raw,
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
    let vars_str = pairs
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    let pids = req
        .panel_ids
        .as_ref()
        .map(|v| {
            let mut s = v.clone();
            s.sort_unstable();
            s.iter().map(i64::to_string).collect::<Vec<_>>().join(",")
        })
        .unwrap_or_default();
    format!("{uid}|{bucket_from}|{bucket_to}|{}|{vars_str}|{pids}", req.tz_offset_mins.unwrap_or(0))
}
