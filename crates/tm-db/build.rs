use std::env;
use std::fs;
use std::path::Path;

fn main() {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR").unwrap();
    let migrations_dir = Path::new(&manifest_dir).join("../../migrations_ecto");
    println!("cargo:rerun-if-changed={}", migrations_dir.display());

    let mut entries: Vec<(i64, String, String)> = Vec::new();
    if let Ok(read_dir) = fs::read_dir(&migrations_dir) {
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("sql") {
                let fname = path.file_name().unwrap().to_string_lossy().to_string();
                println!("cargo:rerun-if-changed={}", path.display());
                if let Some((ver_str, _)) = fname.split_once('_')
                    && let Ok(ver) = ver_str.parse::<i64>()
                {
                    let abs = fs::canonicalize(&path).unwrap();
                    entries.push((ver, fname, abs.to_string_lossy().to_string()));
                }
            }
        }
    }
    entries.sort_by_key(|(v, _, _)| *v);

    let out_dir = env::var("OUT_DIR").unwrap();
    let dest = Path::new(&out_dir).join("ecto_migrations.rs");
    let mut code = String::from("pub static MIGRATIONS: &[(i64, &str, &str)] = &[\n");
    for (ver, name, abs_path) in entries {
        code.push_str(&format!(
            "    ({}, {:?}, include_str!({:?})),\n",
            ver, name, abs_path
        ));
    }
    code.push_str("];\n");
    fs::write(dest, code).unwrap();
}
