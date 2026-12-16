//! Authenticated streaming LAN file transfer (Client ↔ Host).
//!
//! Security properties:
//! - Every `/api/files*` endpoint requires `Authorization: Bearer <file_token>`, where `file_token`
//!   is a 256-bit random per-session token issued inside `PairOk` and invalidated immediately on
//!   session disconnect, kick, or device revocation.
//! - Host → Client offers are addressed strictly by opaque random IDs registered locally via the
//!   mode-0600 Admin UDS or local CLI. Clients can never request arbitrary host paths.
//! - Client → Host uploads sanitize filenames rigorously (stripping path components, control chars,
//!   and reserved symbols), stream directly to a temporary `.part` file without buffering in RAM,
//!   enforce `MAX_FILE_UPLOAD_BYTES`, and atomically rename with collision avoidance.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::{Body, Bytes};
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::config::{random_hex, unix_now_secs};
use crate::hub::Hub;

pub const MAX_FILE_UPLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024; // 2 GiB
const MAX_RECORDS: usize = 60;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransferDirection {
    Incoming,
    Outgoing,
}

impl TransferDirection {
    fn as_str(self) -> &'static str {
        match self {
            Self::Incoming => "incoming",
            Self::Outgoing => "outgoing",
        }
    }
}

#[derive(Debug, Clone)]
struct TransferEntry {
    id: String,
    direction: TransferDirection,
    name: String,
    size: u64,
    mime: String,
    path: PathBuf,
    status: String,
    created_at: u64,
    device_name: String,
    active_offer: bool,
}

/// Safe LAN-facing offer view (never exposes host filesystem paths).
#[derive(Debug, Clone, Serialize)]
pub struct FileOfferView {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub created_at: u64,
    pub status: String,
}

/// Safe LAN-facing incoming file summary (never exposes host filesystem paths).
#[derive(Debug, Clone, Serialize)]
pub struct ReceivedFileClientView {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub created_at: u64,
}

/// Local admin UI transfer record (exposed ONLY on local Admin API).
#[derive(Debug, Clone, Serialize)]
pub struct TransferRecordView {
    pub id: String,
    pub direction: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub path: String,
    pub status: String,
    pub created_at: u64,
    pub device_name: String,
}

pub struct FileStore {
    entries: Mutex<VecDeque<TransferEntry>>,
    /// Serializes final unique filename reservation + rename to prevent TOCTOU races.
    dest_lock: Mutex<()>,
}

impl FileStore {
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(VecDeque::new()),
            dest_lock: Mutex::new(()),
        }
    }

    pub fn register_outgoing(
        &self,
        path: &Path,
        target_device: Option<&str>,
    ) -> anyhow::Result<FileOfferView> {
        let meta = std::fs::metadata(path)
            .map_err(|e| anyhow::anyhow!("无法读取文件 {}: {e}", path.display()))?;
        if !meta.is_file() {
            anyhow::bail!("仅支持发送单个文件（暂不支持直接发送文件夹）: {}", path.display());
        }
        let raw_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| anyhow::anyhow!("无效的文件名"))?;
        let name = sanitize_filename(raw_name);
        let size = meta.len();
        let mime = guess_mime_from_name(&name).to_string();
        let id = random_hex(8);
        let created_at = unix_now_secs();
        let canonical = crate::desktop::normalize_local_path(
            &std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()),
        );

        let entry = TransferEntry {
            id: id.clone(),
            direction: TransferDirection::Outgoing,
            name: name.clone(),
            size,
            mime: mime.clone(),
            path: canonical,
            status: "pending".into(),
            created_at,
            device_name: target_device.unwrap_or("手机").to_string(),
            active_offer: true,
        };

        let mut g = self.entries.lock().unwrap();
        g.push_front(entry);
        trim_records(&mut g);

        Ok(FileOfferView {
            id,
            name,
            size,
            mime,
            created_at,
            status: "pending".into(),
        })
    }

    pub fn record_incoming(
        &self,
        name: String,
        size: u64,
        mime: String,
        path: PathBuf,
        device_name: String,
    ) -> TransferRecordView {
        let id = random_hex(8);
        let created_at = unix_now_secs();
        let entry = TransferEntry {
            id: id.clone(),
            direction: TransferDirection::Incoming,
            name: name.clone(),
            size,
            mime: mime.clone(),
            path: path.clone(),
            status: "received".into(),
            created_at,
            device_name: device_name.clone(),
            active_offer: false,
        };
        let mut g = self.entries.lock().unwrap();
        g.push_front(entry);
        trim_records(&mut g);
        TransferRecordView {
            id,
            direction: "incoming".into(),
            name,
            size,
            mime,
            path: path.display().to_string(),
            status: "received".into(),
            created_at,
            device_name,
        }
    }

    pub fn get_offer_for_download(&self, id: &str) -> Option<(PathBuf, String, u64, String)> {
        let mut g = self.entries.lock().unwrap();
        let e = g
            .iter_mut()
            .find(|e| e.id == id && e.direction == TransferDirection::Outgoing && e.active_offer)?;
        if e.status == "pending" {
            e.status = "downloading".into();
        }
        Some((e.path.clone(), e.name.clone(), e.size, e.mime.clone()))
    }

    pub fn mark_offer_status(&self, id: &str, status: &str) -> bool {
        let mut g = self.entries.lock().unwrap();
        let Some(e) = g
            .iter_mut()
            .find(|e| e.id == id && e.direction == TransferDirection::Outgoing)
        else {
            return false;
        };
        match status {
            "downloaded" => {
                e.status = "downloaded".into();
                true
            }
            "dismissed" => {
                e.status = "dismissed".into();
                e.active_offer = false;
                true
            }
            _ => false,
        }
    }

    pub fn remove_entry(&self, id: &str) -> Option<bool> {
        let mut g = self.entries.lock().unwrap();
        let pos = g.iter().position(|e| e.id == id)?;
        let removed = g.remove(pos)?;
        Some(removed.active_offer)
    }

    /// Removes completed incoming/outgoing records while keeping unreceived pending offers intact.
    /// Returns IDs of any removed entries that were still active offers so the client can drop them.
    pub fn clear_completed(&self) -> Vec<String> {
        let mut g = self.entries.lock().unwrap();
        let mut removed_offer_ids = Vec::new();
        g.retain(|e| {
            let keep = e.direction == TransferDirection::Outgoing
                && e.active_offer
                && e.status != "downloaded";
            if !keep && e.active_offer {
                removed_offer_ids.push(e.id.clone());
            }
            keep
        });
        removed_offer_ids
    }

    pub fn list_active_offers(&self) -> Vec<FileOfferView> {
        let g = self.entries.lock().unwrap();
        g.iter()
            .filter(|e| e.direction == TransferDirection::Outgoing && e.active_offer)
            .map(|e| FileOfferView {
                id: e.id.clone(),
                name: e.name.clone(),
                size: e.size,
                mime: e.mime.clone(),
                created_at: e.created_at,
                status: e.status.clone(),
            })
            .collect()
    }

    pub fn list_received_client(&self) -> Vec<ReceivedFileClientView> {
        let g = self.entries.lock().unwrap();
        g.iter()
            .filter(|e| e.direction == TransferDirection::Incoming)
            .take(25)
            .map(|e| ReceivedFileClientView {
                id: e.id.clone(),
                name: e.name.clone(),
                size: e.size,
                mime: e.mime.clone(),
                created_at: e.created_at,
            })
            .collect()
    }

    pub fn path_for_transfer(&self, id: &str) -> Option<PathBuf> {
        let g = self.entries.lock().unwrap();
        g.iter().find(|e| e.id == id).map(|e| e.path.clone())
    }

    pub fn snapshot_admin(&self) -> Vec<TransferRecordView> {
        let g = self.entries.lock().unwrap();
        g.iter()
            .map(|e| TransferRecordView {
                id: e.id.clone(),
                direction: e.direction.as_str().to_string(),
                name: e.name.clone(),
                size: e.size,
                mime: e.mime.clone(),
                path: e.path.display().to_string(),
                status: e.status.clone(),
                created_at: e.created_at,
                device_name: e.device_name.clone(),
            })
            .collect()
    }

    fn commit_temp_file(&self, part_path: &Path, dir: &Path, safe_name: &str) -> std::io::Result<PathBuf> {
        let _guard = self.dest_lock.lock().unwrap();
        let dest = unique_dest_path(dir, safe_name);
        std::fs::rename(part_path, &dest)?;
        Ok(dest)
    }
}

fn trim_records(entries: &mut VecDeque<TransferEntry>) {
    while entries.len() > MAX_RECORDS {
        if let Some(pos) = entries
            .iter()
            .rposition(|e| !(e.direction == TransferDirection::Outgoing && e.active_offer && e.status == "pending"))
        {
            entries.remove(pos);
        } else {
            entries.pop_back();
        }
    }
}

// ---------------------------------------------------------------------------
// Authenticated LAN HTTP Handlers (`/api/files*`)
// ---------------------------------------------------------------------------

fn extract_bearer(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    raw.strip_prefix("Bearer ").map(str::trim).filter(|s| !s.is_empty())
}

fn unauthorized_response() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({
            "error": "unauthorized",
            "message": "文件传输未授权或连接已断开，请重新连接电脑"
        })),
    )
        .into_response()
}

pub async fn list_files(State(hub): State<Arc<Hub>>, headers: HeaderMap) -> Response {
    let Some(token) = extract_bearer(&headers) else {
        return unauthorized_response();
    };
    if hub.verify_file_token(token).is_none() {
        return unauthorized_response();
    }
    Json(serde_json::json!({
        "offers": hub.files.list_active_offers(),
        "received": hub.files.list_received_client(),
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct UploadQuery {
    name: Option<String>,
}

pub async fn upload_file(
    State(hub): State<Arc<Hub>>,
    headers: HeaderMap,
    Query(query): Query<UploadQuery>,
    body: Body,
) -> Response {
    let Some(token) = extract_bearer(&headers) else {
        return unauthorized_response();
    };
    let Some(device_name) = hub.verify_file_token(token) else {
        return unauthorized_response();
    };

    if let Some(cl) = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
    {
        if cl > MAX_FILE_UPLOAD_BYTES {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({
                    "error": "file_too_large",
                    "message": "文件超过 2 GB 传输上限"
                })),
            )
                .into_response();
        }
    }

    let raw_name = headers
        .get("x-palm-filename")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode_utf8)
        .or_else(|| query.name.map(|n| percent_decode_utf8(&n)))
        .unwrap_or_else(|| "palm-file".into());
    let safe_name = sanitize_filename(&raw_name);

    let header_mime = headers
        .get("x-palm-mime")
        .or_else(|| headers.get(header::CONTENT_TYPE))
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").trim().to_string())
        .filter(|s| !s.is_empty() && s != "application/octet-stream");
    let mime = header_mime.unwrap_or_else(|| guess_mime_from_name(&safe_name).to_string());

    let configured_dir = {
        let cfg = hub.cfg.read().unwrap();
        cfg.server.download_dir.clone()
    };
    let dest_dir = resolve_download_dir(&configured_dir);
    if let Err(e) = tokio::fs::create_dir_all(&dest_dir).await {
        tracing::warn!(dir = %dest_dir.display(), "failed to create download dir: {e}");
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "io_error",
                "message": format!("无法创建下载目录: {e}")
            })),
        )
            .into_response();
    }

    let part_path = dest_dir.join(format!(".palm-{}.part", random_hex(8)));
    let mut file = match tokio::fs::File::create(&part_path).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(path = %part_path.display(), "failed to create temp upload file: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "io_error",
                    "message": format!("无法写入文件: {e}")
                })),
            )
                .into_response();
        }
    };

    let mut total: u64 = 0;
    let mut stream = body.into_data_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                tracing::warn!("upload stream error: {e}");
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({
                        "error": "stream_error",
                        "message": "文件上传中断，请重试"
                    })),
                )
                    .into_response();
            }
        };
        total = total.saturating_add(chunk.len() as u64);
        if total > MAX_FILE_UPLOAD_BYTES {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({
                    "error": "file_too_large",
                    "message": "文件超过 2 GB 传输上限"
                })),
            )
                .into_response();
        }
        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            tracing::warn!("upload write failed: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "io_error",
                    "message": format!("写入磁盘失败: {e}")
                })),
            )
                .into_response();
        }
    }

    if let Err(e) = file.flush().await {
        drop(file);
        let _ = tokio::fs::remove_file(&part_path).await;
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "io_error",
                "message": format!("刷新文件失败: {e}")
            })),
        )
            .into_response();
    }
    drop(file);

    let final_path = match hub.files.commit_temp_file(&part_path, &dest_dir, &safe_name) {
        Ok(p) => p,
        Err(e) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({
                    "error": "io_error",
                    "message": format!("保存文件失败: {e}")
                })),
            )
                .into_response();
        }
    };

    let final_name = final_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&safe_name)
        .to_string();

    let rec = hub
        .files
        .record_incoming(final_name.clone(), total, mime.clone(), final_path.clone(), device_name.clone());
    hub.notify_admin();

    tracing::info!(
        device = %device_name,
        file = %final_name,
        size = %format_bytes_human(total),
        dest = %final_path.display(),
        "received file from client"
    );

    Json(serde_json::json!({
        "ok": true,
        "id": rec.id,
        "name": rec.name,
        "size": rec.size,
        "mime": rec.mime,
    }))
    .into_response()
}

pub async fn download_file(
    State(hub): State<Arc<Hub>>,
    AxumPath(id): AxumPath<String>,
    headers: HeaderMap,
) -> Response {
    let Some(token) = extract_bearer(&headers) else {
        return unauthorized_response();
    };
    if hub.verify_file_token(token).is_none() {
        return unauthorized_response();
    }

    let Some((path, name, _recorded_size, mime)) = hub.files.get_offer_for_download(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({
                "error": "not_found",
                "message": "文件不存在或已被电脑端取消"
            })),
        )
            .into_response();
    };

    let file = match tokio::fs::File::open(&path).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(path = %path.display(), "failed to open offered file: {e}");
            return (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({
                    "error": "file_missing",
                    "message": "电脑端原文件已移动或删除"
                })),
            )
                .into_response();
        }
    };

    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    hub.notify_admin();

    let stream = futures_util::stream::unfold(file, |mut f| async move {
        let mut buf = vec![0u8; STREAM_CHUNK_BYTES];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), f))
            }
            Err(e) => Some((Err(e), f)),
        }
    });

    let encoded_name = percent_encode_utf8(&name);
    let ascii_fallback: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ascii_fallback = if ascii_fallback.trim_matches('_').is_empty() {
        "palm-file".to_string()
    } else {
        ascii_fallback
    };

    let mut resp = Response::new(Body::from_stream(stream));
    let h = resp.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&len.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    let disposition = format!("attachment; filename=\"{ascii_fallback}\"; filename*=UTF-8''{encoded_name}");
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    if let Ok(v) = HeaderValue::from_str(&encoded_name) {
        h.insert("x-palm-filename", v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

// ---------------------------------------------------------------------------
// Path, Filename & Encoding Utilities
// ---------------------------------------------------------------------------

pub fn resolve_download_dir(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
            if let Some(home) = home_dir() {
                return home.join(rest);
            }
        } else if trimmed == "~" {
            if let Some(home) = home_dir() {
                return home;
            }
        }
        return PathBuf::from(trimmed);
    }
    default_download_dir()
}

pub fn default_download_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        if let Ok(xdg) = std::env::var("XDG_DOWNLOAD_DIR") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        if let Some(dir) = parse_linux_xdg_download_dir() {
            return dir;
        }
    }
    if let Some(home) = home_dir() {
        return home.join("Downloads");
    }
    std::env::temp_dir().join("PalmDownloads")
}

#[cfg(target_os = "linux")]
fn parse_linux_xdg_download_dir() -> Option<PathBuf> {
    let home = home_dir()?;
    let cfg_home = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let raw = std::fs::read_to_string(cfg_home.join("user-dirs.dirs")).ok()?;
    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(val) = trimmed.strip_prefix("XDG_DOWNLOAD_DIR=") {
            let unquoted = val.trim().trim_matches('"');
            if let Some(rest) = unquoted.strip_prefix("$HOME/") {
                return Some(home.join(rest));
            }
            if unquoted == "$HOME" {
                return Some(home);
            }
            if !unquoted.is_empty() && unquoted.starts_with('/') {
                return Some(PathBuf::from(unquoted));
            }
        }
    }
    None
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        if !profile.is_empty() {
            return Some(PathBuf::from(profile));
        }
    }
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

fn is_windows_reserved_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Strictly sanitizes an untrusted filename from a remote client so path traversal is impossible.
pub fn sanitize_filename(raw: &str) -> String {
    // Strip any path segments (both POSIX `/` and Windows `\`).
    let last_segment = raw
        .rsplit(|c| c == '/' || c == '\\')
        .find(|seg| !seg.is_empty())
        .unwrap_or("");

    let mut cleaned: String = last_segment
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();

    // Trim leading/trailing spaces, leading dots (prevent hidden/`.`/`..`), and trailing dots (invalid on Windows).
    cleaned = cleaned
        .trim()
        .trim_start_matches('.')
        .trim_end_matches(['.', ' '])
        .trim()
        .to_string();

    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return "palm-file".into();
    }

    // Prefix Windows reserved device names (CON, NUL, COM1, LPT1, etc.) so files save safely cross-platform.
    let base_stem = cleaned.split('.').next().unwrap_or("");
    if is_windows_reserved_name(base_stem) {
        cleaned = format!("_{cleaned}");
    }

    // Cap total length to 180 chars while preserving file extension.
    if cleaned.chars().count() > 180 {
        if let Some((stem, ext)) = split_stem_ext(&cleaned) {
            if ext.chars().count() <= 24 {
                let max_stem = 180usize.saturating_sub(ext.chars().count() + 1).max(1);
                let short_stem: String = stem.chars().take(max_stem).collect();
                cleaned = format!("{short_stem}.{ext}");
            } else {
                cleaned = cleaned.chars().take(180).collect();
            }
        } else {
            cleaned = cleaned.chars().take(180).collect();
        }
    }

    cleaned
}

fn split_stem_ext(name: &str) -> Option<(&str, &str)> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() {
        None
    } else {
        Some((stem, ext))
    }
}

pub fn unique_dest_path(dir: &Path, safe_name: &str) -> PathBuf {
    let first = dir.join(safe_name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match split_stem_ext(safe_name) {
        Some((s, e)) => (s, Some(e)),
        None => (safe_name, None),
    };
    for n in 1..=9999u32 {
        let candidate_name = match ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let cand = dir.join(candidate_name);
        if !cand.exists() {
            return cand;
        }
    }
    let suffix = random_hex(4);
    let fallback = match ext {
        Some(e) => format!("{stem}-{suffix}.{e}"),
        None => format!("{stem}-{suffix}"),
    };
    dir.join(fallback)
}

pub fn percent_encode_utf8(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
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

pub fn guess_mime_from_name(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" | "heif" => "image/heic",
        "svg" => "image/svg+xml",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "mkv" => "video/x-matroska",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "apk" => "application/vnd.android.package-archive",
        "dmg" => "application/x-apple-diskimage",
        _ => "application/octet-stream",
    }
}

pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Parses a path from interactive CLI input (strips matching quotes & POSIX shell backslash escapes).
pub fn parse_cli_file_path(raw: &str) -> String {
    let s = raw.trim();
    if s.len() >= 2
        && ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\'')))
    {
        return s[1..s.len() - 1].to_string();
    }
    #[cfg(unix)]
    {
        // Unescape macOS/Linux terminal drag-and-drop backslash-escaped spaces/chars.
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                    continue;
                }
            }
            out.push(c);
        }
        return out;
    }
    #[cfg(not(unix))]
    {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_blocks_traversal_and_preserves_unicode() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(r"C:\Users\me\secret\doc.pdf"), "doc.pdf");
        assert_eq!(sanitize_filename("..."), "palm-file");
        assert_eq!(sanitize_filename(".hidden"), "hidden");
        assert_eq!(sanitize_filename("旅行照片 2026:01?.jpg"), "旅行照片 2026_01_.jpg");
        assert_eq!(sanitize_filename("a\0b\nc.txt"), "abc.txt");
    }

    #[test]
    fn percent_encoding_roundtrips_utf8() {
        let orig = "项目报告 (终版) 100%.pdf";
        let enc = percent_encode_utf8(orig);
        assert!(!enc.contains(' '));
        assert!(enc.is_ascii());
        assert_eq!(percent_decode_utf8(&enc), orig);
    }

    #[test]
    fn unique_dest_avoids_overwrite() {
        let dir = std::env::temp_dir().join(format!("palm-file-uniq-{}", random_hex(4)));
        std::fs::create_dir_all(&dir).unwrap();
        let p0 = unique_dest_path(&dir, "report.pdf");
        assert_eq!(p0.file_name().unwrap(), "report.pdf");
        std::fs::write(&p0, b"1").unwrap();
        let p1 = unique_dest_path(&dir, "report.pdf");
        assert_eq!(p1.file_name().unwrap(), "report (1).pdf");
        std::fs::write(&p1, b"2").unwrap();
        let p2 = unique_dest_path(&dir, "report.pdf");
        assert_eq!(p2.file_name().unwrap(), "report (2).pdf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cli_path_parser_handles_quotes_and_escapes() {
        assert_eq!(parse_cli_file_path("'/tmp/my file.pdf'"), "/tmp/my file.pdf");
        assert_eq!(parse_cli_file_path("\"/tmp/a b.zip\""), "/tmp/a b.zip");
        #[cfg(unix)]
        assert_eq!(parse_cli_file_path(r"/tmp/my\ file\ 1.png"), "/tmp/my file 1.png");
    }
}
