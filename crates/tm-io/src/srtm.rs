use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::FileExt;

#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom};

use flate2::write::GzDecoder;
use rustc_hash::FxHashSet;

const SRTM3_SAMPLES: usize = 1201;
const SRTM3_BYTES: u64 = (SRTM3_SAMPLES * SRTM3_SAMPLES * 2) as u64; // 2_884_802
const SRTM1_SAMPLES: usize = 3601;
const SRTM1_BYTES: u64 = (SRTM1_SAMPLES * SRTM1_SAMPLES * 2) as u64; // 25_934_402
const VOID_VALUE: i16 = -32768;

const DEFAULT_SKADI_BASE_URL: &str = "https://s3.amazonaws.com/elevation-tiles-prod/skadi";
const MISSING_TILES_CAP: usize = 4096;
const CIRCUIT_FAILURE_THRESHOLD: u32 = 3;
const CIRCUIT_BACKOFF: Duration = Duration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub enum SrtmError {
    #[error("SRTM download service temporarily unavailable (circuit breaker open)")]
    Unavailable,
    #[error("SRTM HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("SRTM HTTP status error: {0}")]
    HttpStatus(reqwest::StatusCode),
    #[error("SRTM I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid SRTM tile size: {0} bytes")]
    InvalidTile(u64),
}

#[derive(Debug, Default)]
struct DownloadState {
    missing_tiles: FxHashSet<String>,
    missing_order: VecDeque<String>,
    consecutive_errors: u32,
    circuit_open_until: Option<Instant>,
}

impl DownloadState {
    fn is_missing(&self, tile_file: &str) -> bool {
        self.missing_tiles.contains(tile_file)
    }

    fn insert_missing(&mut self, tile_file: String) {
        if self.missing_tiles.contains(&tile_file) {
            return;
        }
        if self.missing_order.len() >= MISSING_TILES_CAP
            && let Some(oldest) = self.missing_order.pop_front()
        {
            self.missing_tiles.remove(&oldest);
        }
        self.missing_order.push_back(tile_file.clone());
        self.missing_tiles.insert(tile_file);
    }

    fn check_circuit(&mut self) -> Result<(), SrtmError> {
        if let Some(until) = self.circuit_open_until {
            if Instant::now() < until {
                return Err(SrtmError::Unavailable);
            }
            self.circuit_open_until = None;
        }
        Ok(())
    }

    fn record_success(&mut self) {
        self.consecutive_errors = 0;
        self.circuit_open_until = None;
    }

    fn record_failure(&mut self) {
        self.consecutive_errors = self.consecutive_errors.saturating_add(1);
        if self.consecutive_errors >= CIRCUIT_FAILURE_THRESHOLD {
            self.circuit_open_until = Some(Instant::now() + CIRCUIT_BACKOFF);
        }
    }
}

/// Zero-resident-memory SRTM `.hgt` elevation reader with on-demand Skadi tile downloading.
/// Never loads `.hgt` tiles into heap memory; reads strictly 8 bytes
/// (two 4-byte adjacent row reads via `read_exact_at`) per lookup.
#[derive(Clone, Debug)]
struct CachedTileFd {
    name: String,
    file: Arc<File>,
    file_len: u64,
}

#[derive(Clone, Debug)]
pub struct SrtmReader {
    cache_dir: Option<PathBuf>,
    base_url: String,
    state: Arc<Mutex<DownloadState>>,
    fd_cache: Arc<Mutex<Vec<CachedTileFd>>>,
    download_lock: Arc<tokio::sync::Mutex<()>>,
}

impl Default for SrtmReader {
    fn default() -> Self {
        Self::new(None)
    }
}

impl SrtmReader {
    pub fn new(cache_dir: Option<PathBuf>) -> Self {
        Self {
            cache_dir,
            base_url: DEFAULT_SKADI_BASE_URL.to_owned(),
            state: Arc::new(Mutex::new(DownloadState::default())),
            fd_cache: Arc::new(Mutex::new(Vec::with_capacity(2))),
            download_lock: Arc::new(tokio::sync::Mutex::new(())),
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    pub fn cache_dir(&self) -> Option<&Path> {
        self.cache_dir.as_deref()
    }

    pub fn tile_stem(lat: f64, lon: f64) -> String {
        let lat_floor = (lat.floor() as i32).clamp(-90, 89);
        let lon_floor = (lon.floor() as i32).clamp(-180, 179);
        let ns = if lat_floor >= 0 { 'N' } else { 'S' };
        let ew = if lon_floor >= 0 { 'E' } else { 'W' };
        format!("{ns}{:02}{ew}{:03}", lat_floor.abs(), lon_floor.abs())
    }

    pub fn tile_name(lat: f64, lon: f64) -> String {
        format!("{}.hgt", Self::tile_stem(lat, lon))
    }

    pub fn skadi_relative_path(lat: f64, lon: f64) -> String {
        let stem = Self::tile_stem(lat, lon);
        let lat_band = &stem[..3];
        format!("{lat_band}/{stem}.hgt.gz")
    }

    pub fn skadi_url(lat: f64, lon: f64) -> String {
        format!(
            "{}/{}",
            DEFAULT_SKADI_BASE_URL,
            Self::skadi_relative_path(lat, lon)
        )
    }

    /// Zero-heap lookup via strictly 8 bytes (`read_exact_at`) using a 2-slot open-fd cache
    /// (0 bytes of tile data kept in RAM; eliminates repeated `open`/`fstat`/`close` syscalls).
    pub fn lookup(&self, lat: f64, lon: f64) -> Option<i16> {
        let dir = self.cache_dir.as_deref()?;
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        let tile_name = Self::tile_name(lat, lon);
        let cached = {
            let guard = self.fd_cache.lock().unwrap_or_else(|e| e.into_inner());
            guard.iter().find(|e| e.name == tile_name).cloned()
        };
        let (file, file_len) = if let Some(hit) = cached {
            (hit.file, hit.file_len)
        } else {
            let path = dir.join(&tile_name);
            let f = File::open(&path).ok()?;
            let len = f.metadata().ok()?.len();
            if len != SRTM3_BYTES && len != SRTM1_BYTES {
                return None;
            }
            let arc_f = Arc::new(f);
            let mut guard = self.fd_cache.lock().unwrap_or_else(|e| e.into_inner());
            if !guard.iter().any(|e| e.name == tile_name) {
                if guard.len() >= 2 {
                    guard.remove(0);
                }
                guard.push(CachedTileFd {
                    name: tile_name,
                    file: Arc::clone(&arc_f),
                    file_len: len,
                });
            }
            (arc_f, len)
        };
        elevation_from_file_with_len(&file, file_len, lat, lon)
    }

    /// Alias preserved for existing callers.
    pub fn elevation(&self, lat: f64, lon: f64) -> Option<i16> {
        self.lookup(lat, lon)
    }

    /// Reads elevation from disk if cached, otherwise streams `.hgt.gz` from
    /// Skadi to `{cache_dir}/{tile}.hgt.tmp`, atomically renames to `.hgt`,
    /// and reads elevation via `self.lookup(lat, lon)` without keeping the
    /// tile in heap memory.
    pub async fn get_or_download_elevation(
        &self,
        http: &reqwest::Client,
        lat: f64,
        lon: f64,
    ) -> Result<Option<i16>, SrtmError> {
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Ok(None);
        }
        let Some(dir) = self.cache_dir.as_deref() else {
            return Ok(None);
        };

        let tile_file = Self::tile_name(lat, lon);
        let tile_path = dir.join(&tile_file);
        if is_valid_tile_file(&tile_path) {
            return Ok(self.lookup(lat, lon));
        }

        let _guard = self.download_lock.lock().await;
        if is_valid_tile_file(&tile_path) {
            return Ok(self.lookup(lat, lon));
        }

        {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.is_missing(&tile_file) {
                return Ok(None);
            }
            st.check_circuit()?;
        }

        let url = format!(
            "{}/{}",
            self.base_url.trim_end_matches('/'),
            Self::skadi_relative_path(lat, lon)
        );
        let mut resp = match http.get(&url).send().await {
            Ok(r) => r,
            Err(e) => {
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_failure();
                return Err(SrtmError::Http(e));
            }
        };

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            st.insert_missing(tile_file);
            st.record_success();
            return Ok(None);
        }

        if !resp.status().is_success() {
            let status = resp.status();
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_failure();
            return Err(SrtmError::HttpStatus(status));
        }

        if let Err(e) = std::fs::create_dir_all(dir) {
            self.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .record_failure();
            return Err(SrtmError::Io(e));
        }

        static TMP_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = TMP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp_path = dir.join(format!("{tile_file}.{}.{seq}.tmp", std::process::id()));
        struct TempUnlinkGuard {
            path: PathBuf,
            armed: bool,
        }
        impl Drop for TempUnlinkGuard {
            fn drop(&mut self) {
                if self.armed {
                    let _ = std::fs::remove_file(&self.path);
                }
            }
        }
        let mut tmp_guard = TempUnlinkGuard {
            path: tmp_path.clone(),
            armed: true,
        };
        let result = stream_gunzip_to_file(&mut resp, &tmp_path).await;
        match result {
            Ok(written_len) if written_len == SRTM3_BYTES || written_len == SRTM1_BYTES => {
                if let Err(e) = std::fs::rename(&tmp_path, &tile_path) {
                    self.state
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record_failure();
                    return Err(SrtmError::Io(e));
                }
                tmp_guard.armed = false;
                {
                    let mut fds = self.fd_cache.lock().unwrap_or_else(|e| e.into_inner());
                    fds.retain(|e| e.name != tile_file);
                }
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_success();
                Ok(self.lookup(lat, lon))
            }
            Ok(bad_len) => {
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_failure();
                Err(SrtmError::InvalidTile(bad_len))
            }
            Err(e) => {
                self.state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .record_failure();
                Err(e)
            }
        }
    }
}

fn is_valid_tile_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|m| m.is_file() && matches!(m.len(), SRTM3_BYTES | SRTM1_BYTES))
}

struct CappedBufWriter {
    inner: BufWriter<File>,
    written: u64,
    limit: u64,
}

impl Write for CappedBufWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written.saturating_add(buf.len() as u64) > self.limit {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "decompressed SRTM tile exceeds size limit",
            ));
        }
        let n = self.inner.write(buf)?;
        self.written = self.written.saturating_add(n as u64);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

async fn stream_gunzip_to_file(
    resp: &mut reqwest::Response,
    tmp_path: &Path,
) -> Result<u64, SrtmError> {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(4);
    let tmp_owned = tmp_path.to_path_buf();
    let writer = tokio::task::spawn_blocking(move || -> std::io::Result<u64> {
        let file = File::create(&tmp_owned)?;
        let capped = CappedBufWriter {
            inner: BufWriter::new(file),
            written: 0,
            limit: SRTM1_BYTES + 1,
        };
        let mut decoder = GzDecoder::new(capped);
        while let Some(chunk) = rx.blocking_recv() {
            decoder.write_all(&chunk)?;
        }
        let mut capped = decoder.finish()?;
        capped.flush()?;
        capped.inner.flush()?;
        capped.inner.get_ref().sync_all()?;
        Ok(capped.inner.get_ref().metadata()?.len())
    });

    let mut chunk_err = None;
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if tx.send(chunk.to_vec()).await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(e) => {
                chunk_err = Some(e);
                break;
            }
        }
    }
    drop(tx);
    let writer_res = writer.await;
    if let Some(e) = chunk_err {
        return Err(SrtmError::Http(e));
    }
    let len = writer_res
        .map_err(|e| SrtmError::Io(std::io::Error::other(e.to_string())))??;
    Ok(len)
}

pub fn elevation_from_file(file: &File, lat: f64, lon: f64) -> Option<i16> {
    let file_len = file.metadata().ok()?.len();
    elevation_from_file_with_len(file, file_len, lat, lon)
}

fn elevation_from_file_with_len(file: &File, file_len: u64, lat: f64, lon: f64) -> Option<i16> {
    let samples = match file_len {
        SRTM3_BYTES => SRTM3_SAMPLES,
        SRTM1_BYTES => SRTM1_SAMPLES,
        _ => return None,
    };

    let lat_floor = lat.floor().clamp(-90.0, 89.0);
    let lon_floor = lon.floor().clamp(-180.0, 179.0);
    let frac_lat = (lat - lat_floor).clamp(0.0, 1.0);
    let frac_lon = (lon - lon_floor).clamp(0.0, 1.0);

    let max_idx = (samples - 1) as f64;
    // Row 0 in .hgt is the northernmost row (lat_floor + 1.0)
    let row_f = (1.0 - frac_lat) * max_idx;
    let col_f = frac_lon * max_idx;

    let r0 = (row_f.floor() as usize).min(samples - 2);
    let c0 = (col_f.floor() as usize).min(samples - 2);
    let dr = row_f - (r0 as f64);
    let dc = col_f - (c0 as f64);

    // Read strictly 8 bytes: 4 bytes on row r0 (c0, c0+1) and 4 bytes on row r1 (c0, c0+1)
    let off0 = ((r0 * samples + c0) * 2) as u64;
    let off1 = (((r0 + 1) * samples + c0) * 2) as u64;
    let mut row0_bytes = [0u8; 4];
    let mut row1_bytes = [0u8; 4];
    read_4_at(file, off0, &mut row0_bytes)?;
    read_4_at(file, off1, &mut row1_bytes)?;

    let v00 = i16::from_be_bytes([row0_bytes[0], row0_bytes[1]]);
    let v01 = i16::from_be_bytes([row0_bytes[2], row0_bytes[3]]);
    let v10 = i16::from_be_bytes([row1_bytes[0], row1_bytes[1]]);
    let v11 = i16::from_be_bytes([row1_bytes[2], row1_bytes[3]]);

    let corners = [
        (v00, (1.0 - dr) * (1.0 - dc)),
        (v01, (1.0 - dr) * dc),
        (v10, dr * (1.0 - dc)),
        (v11, dr * dc),
    ];

    let mut weighted_sum = 0.0;
    let mut weight_total = 0.0;
    for (val, w) in corners {
        if val != VOID_VALUE {
            weighted_sum += (val as f64) * w;
            weight_total += w;
        }
    }

    if weight_total <= 0.0 {
        None
    } else {
        Some((weighted_sum / weight_total).round() as i16)
    }
}

#[cfg(unix)]
fn read_4_at(file: &File, offset: u64, buf: &mut [u8; 4]) -> Option<()> {
    file.read_exact_at(buf, offset).ok()
}

#[cfg(not(unix))]
fn read_4_at(mut file: &File, offset: u64, buf: &mut [u8; 4]) -> Option<()> {
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(buf).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn build_synthetic_hgt() -> Vec<u8> {
        let mut data = vec![0u8; SRTM3_BYTES as usize];
        for chunk in data.as_chunks_mut::<2>().0 {
            *chunk = VOID_VALUE.to_be_bytes();
        }
        let set_cell = |buf: &mut [u8], r: usize, c: usize, val: i16| {
            let idx = (r * SRTM3_SAMPLES + c) * 2;
            buf[idx..idx + 2].copy_from_slice(&val.to_be_bytes());
        };
        set_cell(&mut data, 600, 600, 100);
        set_cell(&mut data, 600, 601, 200);
        set_cell(&mut data, 601, 600, 300);
        set_cell(&mut data, 601, 601, 400);
        data
    }

    async fn spawn_mock_server(
        status: u16,
        body: Vec<u8>,
        hits: Arc<AtomicUsize>,
    ) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                hits.fetch_add(1, Ordering::SeqCst);
                let body = body.clone();
                tokio::spawn(async move {
                    let mut req_buf = [0u8; 1024];
                    let _ = sock.read(&mut req_buf).await;
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Internal Server Error",
                    };
                    let header = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[test]
    fn formats_tile_names_across_hemispheres() {
        assert_eq!(SrtmReader::tile_name(31.23, 121.47), "N31E121.hgt");
        assert_eq!(SrtmReader::tile_name(37.77, -122.41), "N37W123.hgt");
        assert_eq!(SrtmReader::tile_name(-33.86, 151.20), "S34E151.hgt");
        assert_eq!(SrtmReader::tile_name(-0.5, -0.5), "S01W001.hgt");
    }

    #[test]
    fn formats_skadi_paths_and_urls() {
        assert_eq!(
            SrtmReader::skadi_relative_path(31.23, 121.47),
            "N31/N31E121.hgt.gz"
        );
        assert_eq!(
            SrtmReader::skadi_relative_path(-33.86, -58.5),
            "S34/S34W059.hgt.gz"
        );
        assert_eq!(
            SrtmReader::skadi_relative_path(0.5, -0.5),
            "N00/N00W001.hgt.gz"
        );
        assert_eq!(
            SrtmReader::skadi_url(31.23, 121.47),
            "https://s3.amazonaws.com/elevation-tiles-prod/skadi/N31/N31E121.hgt.gz"
        );
    }

    #[test]
    fn reads_8_byte_offsets_and_bilinearly_interpolates() {
        let tmp = std::env::temp_dir().join(format!("tm_srtm_test_{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let tile_path = tmp.join("N31E121.hgt");

        let data = build_synthetic_hgt();
        let mut f = File::create(&tile_path).unwrap();
        f.write_all(&data).unwrap();
        drop(f);

        let reader = SrtmReader::new(Some(tmp.clone()));
        assert_eq!(reader.lookup(31.5, 121.5), Some(100));

        let step = 1.0 / 1200.0;
        let mid_lat = 31.5 - step * 0.5;
        let mid_lon = 121.5 + step * 0.5;
        assert_eq!(reader.elevation(mid_lat, mid_lon), Some(250));

        assert_eq!(reader.lookup(45.0, 10.0), None);
        assert_eq!(SrtmReader::tile_stem(90.0, 180.0), "N89E179");
        assert_eq!(SrtmReader::tile_stem(-90.0, -180.0), "S90W180");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn downloads_gunzips_atomically_and_reads_via_8_byte_lookup() {
        let tmp = std::env::temp_dir().join(format!("tm_srtm_dl_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let hgt_bytes = build_synthetic_hgt();
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(&hgt_bytes).unwrap();
        let gz_bytes = gz.finish().unwrap();

        let hits = Arc::new(AtomicUsize::new(0));
        let (base_url, srv) = spawn_mock_server(200, gz_bytes, Arc::clone(&hits)).await;

        let reader = SrtmReader::new(Some(tmp.clone())).with_base_url(base_url);
        let http = reqwest::Client::new();

        let step = 1.0 / 1200.0;
        let elev = reader
            .get_or_download_elevation(&http, 31.5 - step * 0.5, 121.5 + step * 0.5)
            .await
            .unwrap();
        assert_eq!(elev, Some(250));
        assert!(tmp.join("N31E121.hgt").exists());
        assert!(!tmp.join("N31E121.hgt.tmp").exists());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second lookup reads directly from disk without hitting HTTP
        let elev2 = reader
            .get_or_download_elevation(&http, 31.5, 121.5)
            .await
            .unwrap();
        assert_eq!(elev2, Some(100));
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        srv.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn caches_404_missing_tiles_and_trips_circuit_breaker_on_errors() {
        let tmp = std::env::temp_dir().join(format!("tm_srtm_cb_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // 1. 404 negative cache
        let hits_404 = Arc::new(AtomicUsize::new(0));
        let (url_404, srv_404) = spawn_mock_server(404, Vec::new(), Arc::clone(&hits_404)).await;
        let reader_404 = SrtmReader::new(Some(tmp.clone())).with_base_url(url_404);
        let http = reqwest::Client::new();

        assert_eq!(
            reader_404
                .get_or_download_elevation(&http, 10.5, 20.5)
                .await
                .unwrap(),
            None
        );
        assert_eq!(
            reader_404
                .get_or_download_elevation(&http, 10.6, 20.6)
                .await
                .unwrap(),
            None
        );
        assert_eq!(hits_404.load(Ordering::SeqCst), 1);
        srv_404.abort();

        // 2. 3 consecutive download errors trip circuit breaker -> Unavailable without HTTP
        let hits_500 = Arc::new(AtomicUsize::new(0));
        let (url_500, srv_500) = spawn_mock_server(500, Vec::new(), Arc::clone(&hits_500)).await;
        let reader_500 = SrtmReader::new(Some(tmp.clone())).with_base_url(url_500);

        for lat in [40.5, 41.5, 42.5] {
            let err = reader_500
                .get_or_download_elevation(&http, lat, 10.5)
                .await
                .unwrap_err();
            assert!(matches!(err, SrtmError::HttpStatus(_)));
        }
        assert_eq!(hits_500.load(Ordering::SeqCst), 3);

        // 4th call must fail immediately with SrtmError::Unavailable without hitting server
        let err = reader_500
            .get_or_download_elevation(&http, 43.5, 10.5)
            .await
            .unwrap_err();
        assert!(matches!(err, SrtmError::Unavailable));
        assert_eq!(hits_500.load(Ordering::SeqCst), 3);

        srv_500.abort();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
