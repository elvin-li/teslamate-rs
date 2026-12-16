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

fn content_type_for(path: &str) -> &'static str {
    if path.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if path.ends_with(".js") || path.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if path.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if path.ends_with(".json") || path.ends_with(".webmanifest") {
        "application/manifest+json; charset=utf-8"
    } else if path.ends_with(".svg") {
        "image/svg+xml"
    } else if path.ends_with(".png") {
        "image/png"
    } else {
        "application/octet-stream"
    }
}

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let dist_dir = Path::new(&manifest_dir).join("../../web/dist");
    println!("cargo:rerun-if-changed={}", dist_dir.display());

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
         \x20   pub br: &'static [u8],\n\
         \x20   pub raw: &'static [u8],\n\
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
        let raw_path = br_dir.join("0.raw");
        fs::write(&br_path, &br_buf).unwrap();
        fs::write(&raw_path, placeholder).unwrap();
        total_br_bytes += br_buf.len();
        table.push_str(&format!(
            "    EmbeddedAsset {{ path: \"/index.html\", content_type: \"text/html; charset=utf-8\", etag: \"\\\"placeholder\\\"\", immutable: false, br: include_bytes!({:?}), raw: include_bytes!({:?}) }},\n",
            br_path.to_string_lossy(),
            raw_path.to_string_lossy()
        ));
    } else {
        for (idx, (web_path, disk_path)) in files.iter().enumerate() {
            println!("cargo:rerun-if-changed={}", disk_path.display());
            let raw = fs::read(disk_path).unwrap();
            let mut br_buf = Vec::new();
            {
                let mut comp = brotli::CompressorWriter::new(&mut br_buf, 4096, 11, 22);
                comp.write_all(&raw).unwrap();
            }
            let mut hasher = Sha256::new();
            hasher.update(&br_buf);
            let digest = hasher.finalize();
            let etag = format!(
                "\"{}\"",
                digest[..8]
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );

            let br_path = br_dir.join(format!("{idx}.br"));
            let raw_path = br_dir.join(format!("{idx}.raw"));
            fs::write(&br_path, &br_buf).unwrap();
            fs::write(&raw_path, &raw).unwrap();
            total_br_bytes += br_buf.len();

            let immutable = web_path.starts_with("/assets/");
            let ctype = content_type_for(web_path);
            table.push_str(&format!(
                "    EmbeddedAsset {{ path: {:?}, content_type: {:?}, etag: {:?}, immutable: {}, br: include_bytes!({:?}), raw: include_bytes!({:?}) }},\n",
                web_path,
                ctype,
                etag,
                immutable,
                br_path.to_string_lossy(),
                raw_path.to_string_lossy()
            ));
        }
    }

    table.push_str("];\n\n");
    table.push_str(&format!(
        "pub const TOTAL_BROTLI_BYTES: usize = {total_br_bytes};\n"
    ));

    fs::write(out_dir.join("embedded_assets.rs"), table).unwrap();

    // Embed official Grafana JSON definitions from tracked dashboards_builtin/
    let dash_dir = Path::new(&manifest_dir).join("../../dashboards_builtin");
    println!("cargo:rerun-if-changed={}", dash_dir.display());
    let mut dash_files = Vec::new();
    collect_files(&dash_dir, &dash_dir, &mut dash_files);
    dash_files.retain(|(rel, _)| rel.ends_with(".json"));
    dash_files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut dash_rs = String::from("pub static BUILTIN_DASHBOARDS: &[(&str, &str)] = &[\n");
    for (rel, disk_path) in dash_files {
        println!("cargo:rerun-if-changed={}", disk_path.display());
        let rel_trimmed = rel.trim_start_matches('/');
        dash_rs.push_str(&format!(
            "    ({:?}, include_str!({:?})),\n",
            rel_trimmed,
            disk_path.to_string_lossy()
        ));
    }
    dash_rs.push_str("];\n");
    fs::write(out_dir.join("embedded_dashboards.rs"), dash_rs).unwrap();
}
