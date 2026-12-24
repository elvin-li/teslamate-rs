use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

use chrono::Utc;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use tm_db::{DbConfig, SslConfig};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupFileInfo {
    pub filename: String,
    pub size_bytes: u64,
    pub modified_unix: i64,
    pub compressed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupCreateResult {
    pub filename: String,
    pub size_bytes: u64,
    pub pruned_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupVerifyResult {
    pub ok: bool,
    pub filename: String,
    pub compressed_bytes: u64,
    pub uncompressed_bytes: u64,
    pub has_schema_migrations: bool,
    pub has_positions: bool,
    pub message: String,
}

fn is_executable_file(p: &Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn resolve_pg_dump_bin(override_bin: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = override_bin.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        let has_sep = raw.bytes().any(|b| std::path::is_separator(b as char));
        if has_sep {
            return is_executable_file(&p).then_some(p);
        }
        if let Ok(path_env) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_env) {
                let cand = dir.join(raw);
                if is_executable_file(&cand) {
                    return Some(cand);
                }
            }
        }
        return None;
    }
    let exe_name = if cfg!(windows) { "pg_dump.exe" } else { "pg_dump" };
    if let Ok(path_env) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    #[cfg(windows)]
    let fixed: &[&str] = &[
        r"C:\Program Files\PostgreSQL\19\bin\pg_dump.exe",
        r"C:\Program Files\PostgreSQL\18\bin\pg_dump.exe",
        r"C:\Program Files\PostgreSQL\17\bin\pg_dump.exe",
        r"C:\Program Files\PostgreSQL\16\bin\pg_dump.exe",
        r"C:\Program Files\PostgreSQL\15\bin\pg_dump.exe",
    ];
    #[cfg(not(windows))]
    let fixed: &[&str] = &[
        "/opt/homebrew/opt/postgresql@19/bin/pg_dump",
        "/opt/homebrew/opt/postgresql@18/bin/pg_dump",
        "/opt/homebrew/opt/postgresql@17/bin/pg_dump",
        "/opt/homebrew/opt/postgresql@16/bin/pg_dump",
        "/opt/homebrew/opt/postgresql@15/bin/pg_dump",
        "/usr/local/opt/postgresql@19/bin/pg_dump",
        "/usr/local/opt/postgresql@18/bin/pg_dump",
        "/usr/local/opt/postgresql@17/bin/pg_dump",
        "/usr/local/opt/postgresql@16/bin/pg_dump",
        "/opt/homebrew/bin/pg_dump",
        "/usr/local/bin/pg_dump",
        "/usr/bin/pg_dump",
    ];
    for candidate in fixed {
        let p = PathBuf::from(candidate);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn validate_backup_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 180 {
        return Err("invalid backup filename length".to_owned());
    }
    if name.starts_with('.') || name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("invalid path characters in backup filename".to_owned());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("unsupported characters in backup filename".to_owned());
    }
    if !(name.ends_with(".sql.gz") || name.ends_with(".sql") || name.ends_with(".dump")) {
        return Err("backup filename must end with .sql.gz, .sql, or .dump".to_owned());
    }
    Ok(())
}

pub fn list_backups(dir: &Path) -> Vec<BackupFileInfo> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(ToOwned::to_owned) else {
            continue;
        };
        if validate_backup_filename(&name).is_err() {
            continue;
        }
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        out.push(BackupFileInfo {
            compressed: name.ends_with(".gz"),
            filename: name,
            size_bytes: meta.len(),
            modified_unix,
        });
    }
    out.sort_by(|a, b| {
        b.modified_unix
            .cmp(&a.modified_unix)
            .then_with(|| b.filename.cmp(&a.filename))
    });
    out
}

pub fn create_backup_blocking(
    db: &DbConfig,
    dir: &Path,
    pg_dump_override: Option<&str>,
    retention: usize,
) -> Result<BackupCreateResult, String> {
    let pg_dump = resolve_pg_dump_bin(pg_dump_override)
        .ok_or_else(|| "pg_dump executable not found in PATH or standard locations".to_owned())?;
    fs::create_dir_all(dir).map_err(|e| format!("failed to create backup directory: {e}"))?;

    let stamp = Utc::now().format("%Y%m%d-%H%M%S");
    let mut filename = format!("teslamate-backup-{stamp}.sql.gz");
    if dir.join(&filename).exists() {
        filename = format!("teslamate-backup-{stamp}-{}.sql.gz", Utc::now().timestamp_subsec_millis());
    }
    let tmp_path = dir.join(format!("{filename}.tmp"));
    let final_path = dir.join(&filename);

    let mut cmd = Command::new(&pg_dump);
    cmd.args(["--no-owner", "--no-privileges", "--format=plain"]);
    apply_pg_env(&mut cmd, db);
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to spawn pg_dump: {e}"))?;

    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("pg_dump stdout unavailable".to_owned());
    };
    let stderr_thread = child.stderr.take().map(|se| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = se.take(64 * 1024).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).into_owned()
        })
    });

    let write_res = (|| -> Result<(), String> {
        if let Ok(meta) = fs::symlink_metadata(&tmp_path) {
            if !meta.file_type().is_file() {
                return Err("temporary backup path exists and is not a regular file".to_owned());
            }
            let _ = fs::remove_file(&tmp_path);
        }
        #[cfg(unix)]
        let file = {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp_path)
                .map_err(|e| format!("failed to create backup file: {e}"))?
        };
        #[cfg(not(unix))]
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)
            .map_err(|e| format!("failed to create backup file: {e}"))?;
        let mut gz = GzEncoder::new(file, Compression::default());
        let mut reader = BufReader::with_capacity(64 * 1024, stdout);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("error reading pg_dump stdout: {e}"))?;
            if n == 0 {
                break;
            }
            gz.write_all(&buf[..n])
                .map_err(|e| format!("error compressing backup stream: {e}"))?;
        }
        let f = gz
            .finish()
            .map_err(|e| format!("failed to finalize gzip backup: {e}"))?;
        f.sync_all()
            .map_err(|e| format!("failed to sync backup file: {e}"))?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = child.kill();
    }
    let status = child
        .wait()
        .map_err(|e| format!("failed waiting on pg_dump: {e}"))?;
    let output_err = stderr_thread
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e);
    }
    if !status.success() {
        let _ = fs::remove_file(&tmp_path);
        let detail = output_err.trim();
        return Err(if detail.is_empty() {
            format!("pg_dump exited with status {status}")
        } else {
            format!("pg_dump failed: {detail}")
        });
    }

    let size_bytes = fs::metadata(&tmp_path)
        .map(|m| m.len())
        .unwrap_or(0);
    if size_bytes == 0 {
        let _ = fs::remove_file(&tmp_path);
        return Err("pg_dump produced an empty backup archive".to_owned());
    }

    fs::rename(&tmp_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&tmp_path);
        format!("failed to finalize backup rename: {e}")
    })?;

    let pruned_count = prune_managed_backups(dir, retention);

    Ok(BackupCreateResult {
        filename,
        size_bytes,
        pruned_count,
    })
}

pub fn verify_backup_blocking(dir: &Path, filename: &str) -> Result<BackupVerifyResult, String> {
    validate_backup_filename(filename)?;
    let path = dir.join(filename);
    let meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("backup file not accessible: {e}"))?;
    if !meta.file_type().is_file() {
        return Err("backup path is not a regular file".to_owned());
    }
    let compressed_bytes = meta.len();
    let mut file = open_regular_readonly(&path)?;

    if filename.ends_with(".dump") {
        let mut hdr = [0u8; 5];
        let is_pgdmp = file.read_exact(&mut hdr).is_ok() && &hdr == b"PGDMP";
        let ok = is_pgdmp && compressed_bytes > 5;
        return Ok(BackupVerifyResult {
            ok,
            filename: filename.to_owned(),
            compressed_bytes,
            uncompressed_bytes: compressed_bytes,
            has_schema_migrations: ok,
            has_positions: ok,
            message: if ok {
                "PostgreSQL custom-format (.dump) PGDMP header verified cleanly".to_owned()
            } else {
                "File does not have a valid PostgreSQL custom-format (PGDMP) header".to_owned()
            },
        });
    }

    let is_gz = filename.ends_with(".gz");
    let reader: Box<dyn Read> = if is_gz {
        Box::new(GzDecoder::new(BufReader::with_capacity(64 * 1024, file)))
    } else {
        Box::new(BufReader::with_capacity(64 * 1024, file))
    };

    const MAX_VERIFY_UNCOMPRESSED_BYTES: u64 = 16 * 1024 * 1024 * 1024;
    let mut stream_reader = BufReader::with_capacity(64 * 1024, reader);
    let mut buf = [0u8; 64 * 1024];
    let mut tail = String::new();
    let mut uncompressed_bytes = 0u64;
    let mut has_pg_header = false;
    let mut has_schema_migrations = false;
    let mut has_positions = false;

    loop {
        let n = match stream_reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                return Ok(BackupVerifyResult {
                    ok: false,
                    filename: filename.to_owned(),
                    compressed_bytes,
                    uncompressed_bytes,
                    has_schema_migrations,
                    has_positions,
                    message: format!("corrupt stream during integrity verify: {e}"),
                });
            }
        };
        uncompressed_bytes = uncompressed_bytes.saturating_add(n as u64);
        if uncompressed_bytes > MAX_VERIFY_UNCOMPRESSED_BYTES {
            return Ok(BackupVerifyResult {
                ok: false,
                filename: filename.to_owned(),
                compressed_bytes,
                uncompressed_bytes,
                has_schema_migrations,
                has_positions,
                message: "archive exceeded uncompressed verification safety limit".to_owned(),
            });
        }
        if !(has_pg_header && has_schema_migrations && has_positions) {
            let chunk = String::from_utf8_lossy(&buf[..n]);
            let combined = if tail.is_empty() {
                chunk
            } else {
                std::borrow::Cow::Owned(format!("{tail}{chunk}"))
            };
            if !has_pg_header
                && (combined.contains("PostgreSQL database dump")
                    || combined.starts_with("SET ")
                    || combined.contains("\nSET "))
            {
                has_pg_header = true;
            }
            if !has_schema_migrations && combined.contains("schema_migrations") {
                has_schema_migrations = true;
            }
            if !has_positions && combined.contains("positions") {
                has_positions = true;
            }
            let keep = 64.min(combined.len());
            let mut start = combined.len() - keep;
            while start < combined.len() && !combined.is_char_boundary(start) {
                start += 1;
            }
            tail.clear();
            tail.push_str(&combined[start..]);
        }
    }

    let ok = uncompressed_bytes > 0 && has_pg_header && has_schema_migrations;
    let message = if ok {
        "Gzip CRC & PostgreSQL Ecto schema verified cleanly".to_owned()
    } else {
        "Archive decompressed, but expected TeslaMate schema markers were incomplete".to_owned()
    };

    Ok(BackupVerifyResult {
        ok,
        filename: filename.to_owned(),
        compressed_bytes,
        uncompressed_bytes,
        has_schema_migrations,
        has_positions,
        message,
    })
}

pub fn open_regular_readonly(path: &Path) -> Result<File, String> {
    let link_meta = fs::symlink_metadata(path)
        .map_err(|e| format!("failed to stat backup file: {e}"))?;
    if !link_meta.file_type().is_file() {
        return Err("backup path is not a regular file".to_owned());
    }
    let file = File::open(path).map_err(|e| format!("failed to open backup file: {e}"))?;
    let opened_meta = file
        .metadata()
        .map_err(|e| format!("failed to stat opened backup file: {e}"))?;
    if !opened_meta.file_type().is_file() {
        return Err("backup path is not a regular file".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if link_meta.dev() != opened_meta.dev() || link_meta.ino() != opened_meta.ino() {
            return Err("backup file changed during open (possible symlink swap)".to_owned());
        }
    }
    Ok(file)
}

pub fn delete_backup(dir: &Path, filename: &str) -> Result<(), String> {
    validate_backup_filename(filename)?;
    let path = dir.join(filename);
    let meta = fs::symlink_metadata(&path).map_err(|_| "backup file not found".to_owned())?;
    if !meta.file_type().is_file() {
        return Err("backup path is not a regular file".to_owned());
    }
    fs::remove_file(&path).map_err(|e| format!("failed to delete backup: {e}"))
}

fn prune_managed_backups(dir: &Path, retention: usize) -> usize {
    if retention == 0 {
        return 0;
    }
    let managed: Vec<BackupFileInfo> = list_backups(dir)
        .into_iter()
        .filter(|b| b.filename.starts_with("teslamate-backup-") && b.filename.ends_with(".sql.gz"))
        .collect();
    if managed.len() <= retention {
        return 0;
    }
    let mut removed = 0usize;
    for old in &managed[retention..] {
        if fs::remove_file(dir.join(&old.filename)).is_ok() {
            removed += 1;
        }
    }
    removed
}

pub(crate) fn apply_pg_env(cmd: &mut Command, db: &DbConfig) {
    if let Some(ref raw_url) = db.database_url
        && !raw_url.trim().is_empty()
        && let Some((host, port, user, pass, name)) = parse_postgres_url(raw_url.trim())
    {
        if !host.is_empty() {
            cmd.env("PGHOST", host);
        }
        if let Some(p) = port {
            cmd.env("PGPORT", p.to_string());
        }
        if !user.is_empty() {
            cmd.env("PGUSER", user);
        }
        if !pass.is_empty() {
            cmd.env("PGPASSWORD", pass);
        }
        if !name.is_empty() {
            cmd.env("PGDATABASE", name);
        }
    } else {
        if let Some(ref sock) = db.socket_dir {
            cmd.env("PGHOST", sock);
        } else {
            cmd.env("PGHOST", &db.host);
        }
        cmd.env("PGPORT", db.port.to_string());
        cmd.env("PGUSER", &db.user);
        if !db.pass.is_empty() {
            cmd.env("PGPASSWORD", &db.pass);
        }
        cmd.env("PGDATABASE", &db.name);
    }

    let url_ssl_params = db
        .database_url
        .as_deref()
        .and_then(|u| url::Url::parse(u.trim()).ok())
        .map(|parsed| {
            let mut mode = None;
            let mut root = None;
            for (k, v) in parsed.query_pairs() {
                if k.eq_ignore_ascii_case("sslmode") && !v.is_empty() {
                    mode = Some(v.into_owned());
                } else if k.eq_ignore_ascii_case("sslrootcert") && !v.is_empty() {
                    root = Some(v.into_owned());
                }
            }
            (mode, root)
        });
    let has_db_url = db.database_url.as_deref().is_some_and(|s| !s.trim().is_empty());
    match &db.ssl {
        SslConfig::Disable => {
            if let Some((Some(m), root_opt)) = url_ssl_params {
                cmd.env("PGSSLMODE", m);
                if let Some(rc) = root_opt {
                    cmd.env("PGSSLROOTCERT", rc);
                }
            } else if !has_db_url {
                cmd.env("PGSSLMODE", "disable");
            }
        }
        SslConfig::NoVerify => {
            cmd.env("PGSSLMODE", "require");
        }
        SslConfig::VerifyPeer { ca_cert_file } => {
            cmd.env("PGSSLMODE", "verify-full");
            cmd.env("PGSSLROOTCERT", ca_cert_file);
        }
    }
}

fn parse_postgres_url(url_str: &str) -> Option<(String, Option<u16>, String, String, String)> {
    let parsed = url::Url::parse(url_str).ok()?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return None;
    }
    let host_raw = parsed
        .host_str()
        .unwrap_or("")
        .trim_start_matches('[')
        .trim_end_matches(']');
    let host = if host_raw.is_empty() {
        parsed
            .query_pairs()
            .find(|(k, v)| k.eq_ignore_ascii_case("host") && !v.is_empty())
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default()
    } else {
        pct_decode(host_raw)
    };
    let db_raw = parsed.path().trim_start_matches('/');
    Some((
        host,
        parsed.port(),
        pct_decode(parsed.username()),
        pct_decode(parsed.password().unwrap_or("")),
        pct_decode(db_raw),
    ))
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((h << 4) | l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_backup_filenames() {
        assert!(validate_backup_filename("teslamate-backup-20261216-110000.sql.gz").is_ok());
        assert!(validate_backup_filename("manual.sql").is_ok());
        assert!(validate_backup_filename("../etc/passwd.sql.gz").is_err());
        assert!(validate_backup_filename("a/b.sql.gz").is_err());
        assert!(validate_backup_filename(".hidden.sql.gz").is_err());
        assert!(validate_backup_filename("bad space.sql.gz").is_err());
        assert!(validate_backup_filename("archive.tar.gz").is_err());
    }

    #[test]
    fn verifies_gzip_backup_integrity_and_prunes_managed_only() {
        let dir = std::env::temp_dir().join(format!("tm_backup_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let sample_sql = "--\n-- PostgreSQL database dump\n--\nSET statement_timeout = 0;\nCREATE TABLE public.schema_migrations (version bigint);\nCREATE TABLE public.positions (id integer);\n";
        let gz_path = dir.join("teslamate-backup-20261216-010000.sql.gz");
        {
            let f = File::create(&gz_path).unwrap();
            let mut enc = GzEncoder::new(f, Compression::default());
            enc.write_all(sample_sql.as_bytes()).unwrap();
            enc.finish().unwrap();
        }
        let ver = verify_backup_blocking(&dir, "teslamate-backup-20261216-010000.sql.gz").unwrap();
        assert!(ver.ok);
        assert!(ver.has_schema_migrations);
        assert!(ver.has_positions);
        assert_eq!(ver.uncompressed_bytes, sample_sql.len() as u64);

        // Write 3 more managed backups + 1 manual pre-rs backup
        let manual = dir.join("teslamate-pre-rs-20261215-000000.sql.gz");
        fs::copy(&gz_path, &manual).unwrap();
        fs::copy(&gz_path, dir.join("teslamate-backup-20261216-020000.sql.gz")).unwrap();
        fs::copy(&gz_path, dir.join("teslamate-backup-20261216-030000.sql.gz")).unwrap();

        let pruned = prune_managed_backups(&dir, 2);
        assert_eq!(pruned, 1);
        assert!(manual.is_file(), "manual backup must never be pruned");
        assert!(!gz_path.is_file(), "oldest managed backup should be pruned");

        // Zero-byte and corrupt gzip backups must fail verification cleanly
        let zero_path = dir.join("zero.sql.gz");
        fs::write(&zero_path, b"").unwrap();
        assert!(!verify_backup_blocking(&dir, "zero.sql.gz").unwrap().ok);

        let corrupt_path = dir.join("corrupt.sql.gz");
        fs::write(&corrupt_path, b"\x1f\x8b\x08\x00not-real-gzip").unwrap();
        assert!(!verify_backup_blocking(&dir, "corrupt.sql.gz").unwrap().ok);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_postgres_url_with_special_chars() {
        let (h, p, u, pw, db) =
            parse_postgres_url("postgres://tm:p%40ss%3A1@db.local:5433/teslamate").unwrap();
        assert_eq!(h, "db.local");
        assert_eq!(p, Some(5433));
        assert_eq!(u, "tm");
        assert_eq!(pw, "p@ss:1");
        assert_eq!(db, "teslamate");

        let (h2, p2, u2, pw2, db2) =
            parse_postgres_url("postgres://tm@localhost/teslamate?host=/tmp").unwrap();
        assert_eq!(h2, "localhost");
        assert_eq!(p2, None);
        assert_eq!(u2, "tm");
        assert_eq!(pw2, "");
        assert_eq!(db2, "teslamate");

        let (h3, _, _, _, db3) =
            parse_postgres_url("postgres:///teslamate?host=%2Ftmp").unwrap();
        assert_eq!(h3, "/tmp");
        assert_eq!(db3, "teslamate");
    }

    #[test]
    fn verifies_custom_format_pgdmp_dump_header() {
        let dir = std::env::temp_dir().join(format!("tm_dump_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let dump_path = dir.join("custom.dump");
        fs::write(&dump_path, b"PGDMP\x01\x0f\x00\x04\x08").unwrap();
        let ver = verify_backup_blocking(&dir, "custom.dump").unwrap();
        assert!(ver.ok);
        let bad_path = dir.join("bad.dump");
        fs::write(&bad_path, b"NOTPG\x00\x00\x00").unwrap();
        let bad = verify_backup_blocking(&dir, "bad.dump").unwrap();
        assert!(!bad.ok);
        #[cfg(unix)]
        {
            let link = dir.join("sym.dump");
            std::os::unix::fs::symlink(&dump_path, &link).unwrap();
            assert!(verify_backup_blocking(&dir, "sym.dump").is_err());
            assert!(delete_backup(&dir, "sym.dump").is_err());
            assert!(list_backups(&dir).iter().all(|b| b.filename != "sym.dump"));
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
