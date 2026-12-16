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

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources(&out_dir);
    }
}

/// Generate and link a native Windows `.ico` (multi-size 16..128px), `VERSIONINFO`, and
/// Per-Monitor V2 DPI / Common-Controls v6 manifest into `palm-server.exe`.
fn embed_windows_resources(out_dir: &Path) {
    let ver = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "2.3.0".into());
    let (maj, min, pat) = parse_semver_triple(&ver);

    let ico_path = out_dir.join("palm.ico");
    let manifest_path = out_dir.join("palm-server.manifest");
    let rc_path = out_dir.join("palm-server.rc");

    if let Err(e) = fs::write(&ico_path, build_palm_ico()) {
        println!("cargo:warning=failed to write Windows icon: {e}");
        return;
    }

    let manifest = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{maj}.{min}.{pat}.0" processorArchitecture="*" name="io.palm.server" type="win32"/>
  <description>Palm Wireless Trackpad &amp; File Transfer Server</description>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
      <supportedOS Id="{{1f676c76-80e1-4239-95bb-83d0f6d0da78}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
    </windowsSettings>
  </application>
</assembly>
"#
    );
    if let Err(e) = fs::write(&manifest_path, manifest) {
        println!("cargo:warning=failed to write Windows manifest: {e}");
        return;
    }

    let rc = format!(
        r#"1 ICON "palm.ico"
1 24 "palm-server.manifest"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Palm\0"
            VALUE "FileDescription", "Palm Wireless Trackpad & File Transfer Server\0"
            VALUE "FileVersion", "{ver}\0"
            VALUE "InternalName", "palm-server.exe\0"
            VALUE "OriginalFilename", "palm-server.exe\0"
            VALUE "ProductName", "Palm\0"
            VALUE "ProductVersion", "{ver}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    if let Err(e) = fs::write(&rc_path, rc) {
        println!("cargo:warning=failed to write Windows rc file: {e}");
        return;
    }

    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if target_env == "msvc" {
        let res_path = out_dir.join("palm-server.res");
        let ok = std::process::Command::new("rc.exe")
            .current_dir(out_dir)
            .args(["/nologo", "/fo"])
            .arg(&res_path)
            .arg(&rc_path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok && res_path.is_file() {
            println!("cargo:rustc-link-arg-bin=palm-server={}", res_path.display());
        } else {
            println!("cargo:warning=rc.exe unavailable; building Windows binary without embedded icon/manifest");
        }
        return;
    }

    let obj_path = out_dir.join("palm-server-res.o");
    let windres_candidates: &[&str] = if target_arch == "aarch64" {
        &["aarch64-w64-mingw32-windres", "llvm-windres", "windres"]
    } else if target_arch == "x86" {
        &["i686-w64-mingw32-windres", "llvm-windres", "windres"]
    } else {
        &["x86_64-w64-mingw32-windres", "llvm-windres", "windres"]
    };
    let target_fmt = match target_arch.as_str() {
        "x86" => "pe-i386",
        "aarch64" => "pe-arm64",
        _ => "pe-x86-64",
    };

    for tool in windres_candidates {
        let mut cmd = std::process::Command::new(tool);
        cmd.current_dir(out_dir)
            .args(["-O", "coff", "-F", target_fmt, "-i"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&obj_path);
        if let Ok(status) = cmd.status() {
            if status.success() && obj_path.is_file() {
                println!("cargo:rustc-link-arg-bin=palm-server={}", obj_path.display());
                return;
            }
        }
    }
    println!("cargo:warning=windres unavailable; building Windows binary without embedded icon/manifest");
}

fn parse_semver_triple(ver: &str) -> (u16, u16, u16) {
    let core = ver.split(['-', '+']).next().unwrap_or(ver);
    let mut it = core.split('.');
    let maj = it.next().and_then(|s| s.parse().ok()).unwrap_or(2);
    let min = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let pat = it.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    (maj, min, pat)
}

fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Render a supersampled 32bpp straight-BGRA DIB matching Palm's dark metallic trackpad + blue ripple icon.
fn render_ico_dib(size: u32) -> Vec<u8> {
    let s = size as f32;
    let xor_bytes = (size * size * 4) as usize;
    let mask_stride = ((size + 31) / 32 * 4) as usize;
    let mask_bytes = mask_stride * size as usize;

    let mut out = Vec::with_capacity(40 + xor_bytes + mask_bytes);
    // BITMAPINFOHEADER (40 bytes, biHeight = 2 * size for ICO XOR + AND masks)
    out.extend_from_slice(&40u32.to_le_bytes()); // biSize
    out.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    out.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight
    out.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    out.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    out.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    out.extend_from_slice(&((xor_bytes + mask_bytes) as u32).to_le_bytes()); // biSizeImage
    out.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    out.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    out.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    let mut and_mask = vec![0u8; mask_bytes];
    let hw = s * 0.44;
    let hh = s * 0.41;
    let rad = s * 0.14;
    let border_w = (s * 0.038).max(1.0);
    let touch_cx = s * 0.53;
    let touch_cy = s * 0.455;
    let glow_r = s * 0.27;
    let ring_r = s * 0.175;
    let ring_w = (s * 0.028).max(0.75);
    let dot_r = s * 0.095;
    let div_y = s * 0.72;
    let div_hw = hw * 0.72;
    let div_hh = (s * 0.016).max(0.55);

    // ICO DIBs are stored bottom-up (row = size - 1 down to 0).
    for row in 0..size {
        let y = size - 1 - row;
        for x in 0..size {
            let mut acc_r = 0.0f32;
            let mut acc_g = 0.0f32;
            let mut acc_b = 0.0f32;
            let mut acc_a = 0.0f32;
            for sy in 0..2 {
                for sx in 0..2 {
                    let fx = x as f32 + (sx as f32 + 0.5) * 0.5;
                    let fy = y as f32 + (sy as f32 + 0.5) * 0.5;
                    let sd = sd_rounded_box(fx, fy, s * 0.5, s * 0.5, hw, hh, rad);
                    let a = (0.5 - sd).clamp(0.0, 1.0);
                    if a <= 0.0 {
                        continue;
                    }
                    // Sleek dark metallic gradient matching Palm.app
                    let grad = 1.0 - (fy / s).clamp(0.0, 1.0);
                    let mut r = 20.0 + grad * 20.0;
                    let mut g = 24.0 + grad * 23.0;
                    let mut b = 34.0 + grad * 28.0;

                    // Crisp inner highlight rim
                    if sd > -border_w {
                        let rim = ((sd + border_w) / border_w).clamp(0.0, 1.0);
                        r += 32.0 * rim;
                        g += 38.0 * rim;
                        b += 48.0 * rim;
                    }

                    // Bottom click divider line
                    if (fy - div_y).abs() < div_hh && (fx - s * 0.5).abs() < div_hw {
                        r += 28.0;
                        g += 33.0;
                        b += 44.0;
                    }

                    // Blue fingertip touch ripple & core dot (#60A5FA / #3B82F6)
                    let d = (fx - touch_cx).hypot(fy - touch_cy);
                    if d < glow_r {
                        let glow = (1.0 - d / glow_r).powi(2) * 0.48;
                        r = r * (1.0 - glow) + 59.0 * glow;
                        g = g * (1.0 - glow) + 130.0 * glow;
                        b = b * (1.0 - glow) + 246.0 * glow;
                    }
                    let ring_dist = (d - ring_r).abs();
                    if ring_dist < ring_w {
                        let rb = (1.0 - ring_dist / ring_w) * 0.55;
                        r = r * (1.0 - rb) + 147.0 * rb;
                        g = g * (1.0 - rb) + 197.0 * rb;
                        b = b * (1.0 - rb) + 253.0 * rb;
                    }
                    if d < dot_r + 0.8 {
                        let db = (dot_r + 0.4 - d).clamp(0.0, 1.0);
                        r = r * (1.0 - db) + 96.0 * db;
                        g = g * (1.0 - db) + 165.0 * db;
                        b = b * (1.0 - db) + 250.0 * db;
                    }

                    acc_r += r * a;
                    acc_g += g * a;
                    acc_b += b * a;
                    acc_a += a;
                }
            }
            let alpha = (acc_a * 0.25).clamp(0.0, 1.0);
            let a_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            if a_u8 == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
                and_mask[row as usize * mask_stride + (x as usize / 8)] |= 0x80 >> (x & 7);
            } else {
                // Straight (un-premultiplied) BGRA for ICO format
                let r_u8 = (acc_r / acc_a).round().clamp(0.0, 255.0) as u8;
                let g_u8 = (acc_g / acc_a).round().clamp(0.0, 255.0) as u8;
                let b_u8 = (acc_b / acc_a).round().clamp(0.0, 255.0) as u8;
                out.extend_from_slice(&[b_u8, g_u8, r_u8, a_u8]);
            }
        }
    }

    out.extend_from_slice(&and_mask);
    out
}

fn build_palm_ico() -> Vec<u8> {
    let sizes: &[u32] = &[16, 24, 32, 48, 64, 128];
    let images: Vec<(u32, Vec<u8>)> = sizes.iter().map(|&sz| (sz, render_ico_dib(sz))).collect();

    let count = images.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR header (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (count as u32) * 16;
    for (sz, data) in &images {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim); // bWidth
        ico.push(dim); // bHeight
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes()); // dwBytesInRes
        ico.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += data.len() as u32;
    }
    for (_, data) in images {
        ico.extend_from_slice(&data);
    }
    ico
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
