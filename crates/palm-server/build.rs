//! Embed built Web PWA v2 assets (`web/dist/`) into `palm-server` when present.
//!
//! If `web/dist/index.html` has not been built yet (e.g. a clean Rust-only checkout),
//! compiles cleanly with `HAS_WEB_PWA = false` and falls back to the built-in landing page.

use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let web_dist = manifest_dir.join("../../web/dist");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let out_file = out_dir.join("web_assets_gen.rs");

    println!("cargo:rerun-if-changed={}", web_dist.display());
    println!("cargo:rerun-if-changed={}", web_dist.join("index.html").display());

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    if web_dist.join("index.html").is_file() {
        collect_files(&web_dist, &web_dist, &mut files);
        files.sort_by(|a, b| a.0.cmp(&b.0));
    }

    let mut code = String::new();
    code.push_str(&format!(
        "pub const HAS_WEB_PWA: bool = {};\n\n",
        !files.is_empty()
    ));
    code.push_str(
        "pub fn lookup(path: &str) -> Option<(&'static [u8], &'static str, &'static str)> {\n",
    );
    code.push_str("    match path {\n");
    for (rel, abs) in &files {
        println!("cargo:rerun-if-changed={}", abs.display());
        let url_path = format!("/{rel}");
        let mime = guess_mime(rel);
        let cache = cache_control(rel);
        let abs_canonical = fs::canonicalize(abs).unwrap_or_else(|_| abs.clone());
        let abs_str = abs_canonical.to_string_lossy().replace('\\', "/");
        code.push_str(&format!(
            "        {url_path:?} => Some((include_bytes!({abs_str:?}), {mime:?}, {cache:?})),\n"
        ));
    }
    code.push_str("        _ => None,\n");
    code.push_str("    }\n");
    code.push_str("}\n");

    fs::write(&out_file, code).expect("failed to write web_assets_gen.rs");
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            println!("cargo:rerun-if-changed={}", path.display());
            collect_files(root, &path, out);
        } else if path.is_file() {
            if let Ok(rel) = path.strip_prefix(root) {
                let rel_str = rel.to_string_lossy().replace('\\', "/");
                if !rel_str.ends_with(".map") && !rel_str.starts_with('.') {
                    out.push((rel_str, path));
                }
            }
        }
    }
}

fn guess_mime(rel: &str) -> &'static str {
    let lower = rel.to_ascii_lowercase();
    if lower.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if lower.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if lower.ends_with(".webmanifest") || lower.ends_with(".json") {
        "application/manifest+json; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".ico") {
        "image/x-icon"
    } else if lower.ends_with(".woff2") {
        "font/woff2"
    } else {
        "application/octet-stream"
    }
}

fn cache_control(rel: &str) -> &'static str {
    if rel.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else if rel == "index.html" || rel == "sw.js" || rel == "manifest.webmanifest" {
        "no-cache"
    } else {
        "public, max-age=86400"
    }
}
