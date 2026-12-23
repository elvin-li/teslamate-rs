use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn collect_files(root: &Path, cur: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(cur) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(root, &path, out);
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.push((format!("/{rel}"), path));
        }
    }
}

fn is_precompressed(path: &str) -> bool {
    path.ends_with(".webp")
        || path.ends_with(".png")
        || path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".gif")
        || path.ends_with(".woff2")
        || path.ends_with(".avif")
}

fn content_type_for(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".js") || path.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".webmanifest") {
        "application/manifest+json; charset=utf-8"
    } else if path.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".webp") {
        "image/webp"
    } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
        "image/jpeg"
    } else if path.ends_with(".png") {
        "image/png"
    } else {
        "application/octet-stream"
    }
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let web_dir = Path::new(&manifest_dir).join("../../web");
    let dist_dir = web_dir.join("dist");
    println!("cargo:rerun-if-changed={}", dist_dir.display());
    println!("cargo:rerun-if-changed={}", web_dir.join("src").display());
    println!("cargo:rerun-if-changed={}", web_dir.join("public").display());
    println!("cargo:rerun-if-changed={}", web_dir.join("index.html").display());

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let br_dir = out_dir.join("web_br");
    let _ = fs::remove_dir_all(&br_dir);
    fs::create_dir_all(&br_dir).unwrap();

    let mut files = Vec::new();
    collect_files(&dist_dir, &dist_dir, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut total_br_bytes: usize = 0;
    let mut table = String::from(
        "pub struct EmbeddedAsset {\n\
         \x20   pub path: &'static str,\n\
         \x20   pub content_type: &'static str,\n\
         \x20   pub etag: &'static str,\n\
         \x20   pub immutable: bool,\n\
         \x20   pub compressed: bool,\n\
         \x20   pub data: &'static [u8],\n\
         }\n\n\
         pub static ASSETS: &[EmbeddedAsset] = &[\n",
    );

    if files.is_empty() {
        // Fallback placeholder if web/dist hasn't been built yet
        let placeholder = b"<!doctype html><html><body>TeslaMate-RS (web/dist not built)</body></html>";
        let mut br_buf = Vec::new();
        {
            let mut comp = brotli::CompressorWriter::new(&mut br_buf, 4096, 11, 22);
            comp.write_all(placeholder).unwrap();
        }
        let br_path = br_dir.join("0.br");
        fs::write(&br_path, &br_buf).unwrap();
        total_br_bytes += br_buf.len();
        table.push_str(&format!(
            "    EmbeddedAsset {{ path: \"/index.html\", content_type: \"text/html; charset=utf-8\", etag: \"\\\"placeholder\\\"\", immutable: false, compressed: true, data: include_bytes!({:?}) }},\n",
            br_path.to_string_lossy()
        ));
    } else {
        for (idx, (web_path, disk_path)) in files.iter().enumerate() {
            println!("cargo:rerun-if-changed={}", disk_path.display());
            let raw = fs::read(disk_path).unwrap();
            let precompressed = is_precompressed(web_path);
            let (stored, ext) = if precompressed {
                (raw, "bin")
            } else {
                let mut br_buf = Vec::new();
                {
                    let mut comp = brotli::CompressorWriter::new(&mut br_buf, 4096, 11, 22);
                    comp.write_all(&raw).unwrap();
                }
                (br_buf, "br")
            };
            let mut hasher = Sha256::new();
            hasher.update(&stored);
            let digest = hasher.finalize();
            let etag = format!(
                "\"{}\"",
                digest[..8]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );

            let out_path = br_dir.join(format!("{idx}.{ext}"));
            fs::write(&out_path, &stored).unwrap();
            total_br_bytes += stored.len();

            let immutable = web_path.starts_with("/assets/");
            let ctype = content_type_for(web_path);
            table.push_str(&format!(
                "    EmbeddedAsset {{ path: {:?}, content_type: {:?}, etag: {:?}, immutable: {}, compressed: {}, data: include_bytes!({:?}) }},\n",
                web_path,
                ctype,
                etag,
                immutable,
                !precompressed,
                out_path.to_string_lossy()
            ));
        }
    }

    table.push_str("];\n\n");
    table.push_str(&format!(
        "pub const TOTAL_BROTLI_BYTES: usize = {total_br_bytes};\n"
    ));

    fs::write(out_dir.join("embedded_assets.rs"), table).unwrap();

    // Brotli-compress built-in Grafana JSON definitions from dashboards_builtin/
    let dash_dir = Path::new(&manifest_dir).join("../../dashboards_builtin");
    println!("cargo:rerun-if-changed={}", dash_dir.display());
    let dash_br_dir = out_dir.join("dash_br");
    let _ = fs::remove_dir_all(&dash_br_dir);
    fs::create_dir_all(&dash_br_dir).unwrap();

    let mut dash_files = Vec::new();
    collect_files(&dash_dir, &dash_dir, &mut dash_files);
    dash_files.retain(|(rel, _)| rel.ends_with(".json"));
    dash_files.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !dash_files.is_empty(),
        "dashboards_builtin/ must contain built-in Grafana JSON files (ensure Dockerfile copies dashboards_builtin/)"
    );

    let mut dash_rs = String::from(
        "pub struct BuiltinDashboardMeta {\n\
         \x20   pub uid: &'static str,\n\
         \x20   pub title: &'static str,\n\
         \x20   pub folder: &'static str,\n\
         \x20   pub tags: &'static [&'static str],\n\
         \x20   pub panel_count: usize,\n\
         \x20   pub br: &'static [u8],\n\
         }\n\n\
         pub static BUILTIN_DASHBOARDS: &[BuiltinDashboardMeta] = &[\n",
    );
    for (idx, (rel, disk_path)) in dash_files.into_iter().enumerate() {
        println!("cargo:rerun-if-changed={}", disk_path.display());
        let raw = fs::read(&disk_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&raw)
            .unwrap_or_else(|e| panic!("invalid JSON in {}: {e}", disk_path.display()));
        let rel_trimmed = rel.trim_start_matches('/');
        let folder = if rel_trimmed.starts_with("internal/") {
            "Internal"
        } else if rel_trimmed.starts_with("reports/") {
            "Reports"
        } else {
            "General"
        };
        let uid = parsed
            .get("uid")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| panic!("missing uid in {}", disk_path.display()));
        let title = parsed
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(uid);
        let tags: Vec<&str> = parsed
            .get("tags")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        let mut panel_count = 0usize;
        if let Some(panels) = parsed.get("panels").and_then(|v| v.as_array()) {
            for p in panels {
                panel_count += 1;
                if p.get("type").and_then(|v| v.as_str()) == Some("row")
                    && let Some(children) = p.get("panels").and_then(|v| v.as_array())
                {
                    panel_count += children.len();
                }
            }
        }

        let mut br_buf = Vec::new();
        {
            let mut comp = brotli::CompressorWriter::new(&mut br_buf, 4096, 9, 22);
            comp.write_all(&raw).unwrap();
        }
        let br_path = dash_br_dir.join(format!("{idx}.json.br"));
        fs::write(&br_path, &br_buf).unwrap();
        dash_rs.push_str(&format!(
            "    BuiltinDashboardMeta {{ uid: {:?}, title: {:?}, folder: {:?}, tags: &{:?}, panel_count: {}, br: include_bytes!({:?}) }},\n",
            uid,
            title,
            folder,
            tags,
            panel_count,
            br_path.to_string_lossy()
        ));
    }
    dash_rs.push_str("];\n");
    fs::write(out_dir.join("embedded_dashboards.rs"), dash_rs).unwrap();
}
