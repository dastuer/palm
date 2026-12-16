//! Local Admin API for native macOS MenuBar app (mode-0600 UDS) and Windows / Linux
//! Local Admin Console (authenticated `127.0.0.1` loopback with 256-bit per-run token).
//!
//! Neither transport ever binds to LAN interfaces (`0.0.0.0`), so LAN peers can NEVER
//! invoke pair approval, QR rotation, config updates, file offers, or device revocation.

use std::convert::Infallible;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{Stream, StreamExt};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use crate::config::random_hex;
use crate::console_ui;
use crate::desktop;
use crate::files::{
    percent_decode_utf8, resolve_download_dir, sanitize_filename, MAX_FILE_UPLOAD_BYTES,
};
use crate::hub::Hub;
use crate::network::{pair_uri, primary_lan_ip, render_qr_svg, web_pair_url};
use crate::security::ct_eq;
use crate::update::{
    check_for_updates, download_and_apply_update, UpdateChannel, UpdateCheckResult,
};

#[derive(Deserialize)]
struct StatusQuery {
    ip: Option<String>,
}

#[derive(Deserialize)]
struct QrQuery {
    ip: Option<String>,
    mode: Option<String>,
}

#[derive(Deserialize)]
struct PairRequestAction {
    request_id: String,
}

#[derive(Deserialize)]
struct PauseReq {
    paused: bool,
}

#[derive(Deserialize)]
struct ToggleReq {
    enabled: bool,
}

#[derive(Deserialize)]
struct ConfigPatch {
    server_name: Option<String>,
    port: Option<u16>,
    clipboard_enabled: Option<bool>,
    download_dir: Option<String>,
    update_channel: Option<String>,
    auto_check_updates: Option<bool>,
    update_source: Option<String>,
    natural_scroll: Option<bool>,
    g3_up: Option<String>,
    g3_down: Option<String>,
    g3_left: Option<String>,
    g3_right: Option<String>,
}

#[derive(Deserialize)]
struct SendFilesReq {
    paths: Vec<String>,
}

async fn get_status(State(hub): State<Arc<Hub>>, Query(q): Query<StatusQuery>) -> Response {
    let snap = hub.snapshot(q.ip.as_deref()).await;
    Json(snap).into_response()
}

async fn sse_events(
    State(hub): State<Arc<Hub>>,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let rx = hub.admin_tx.subscribe();
    let stream = futures_util::stream::unfold((hub, rx, true), |(hub, mut rx, first)| async move {
        if !first {
            // Wait for next broadcast or periodic refresh (to update RTT in UI when active).
            let _ = tokio::time::timeout(Duration::from_secs(3), rx.recv()).await;
        }
        let snap = hub.snapshot(None).await;
        let data = serde_json::to_string(&snap).unwrap_or_default();
        let ev = Event::default().event("status").data(data);
        Some((Ok(ev), (hub, rx, false)))
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

async fn qr_svg(State(hub): State<Arc<Hub>>, Query(q): Query<QrQuery>) -> Response {
    let token = hub.security.current_or_rotate_token();
    let (id, name) = {
        let cfg = hub.cfg.read().unwrap();
        (cfg.server.id.clone(), cfg.server.name.clone())
    };
    let ip = q
        .ip
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(primary_lan_ip);
    let content = if q.mode.as_deref() == Some("web") {
        web_pair_url(&ip, hub.port, &token)
    } else {
        pair_uri(&ip, hub.port, &token, &id, &name)
    };
    let svg = render_qr_svg(&content);
    let mut resp = Response::new(Body::from(svg));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml; charset=utf-8"),
    );
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

async fn rotate_pair(State(hub): State<Arc<Hub>>, Query(q): Query<StatusQuery>) -> Response {
    let token = hub.security.rotate_token();
    let (id, name) = {
        let cfg = hub.cfg.read().unwrap();
        (cfg.server.id.clone(), cfg.server.name.clone())
    };
    let ip = q.ip.unwrap_or_else(primary_lan_ip);
    let uri = pair_uri(&ip, hub.port, &token, &id, &name);
    let web = web_pair_url(&ip, hub.port, &token);
    let qr_svg = render_qr_svg(&uri);
    hub.notify_admin();
    Json(serde_json::json!({
        "pair_uri": uri,
        "web_url": web,
        "qr_svg": qr_svg,
    }))
    .into_response()
}

async fn approve_pair(
    State(hub): State<Arc<Hub>>,
    Json(body): Json<PairRequestAction>,
) -> Response {
    let approved = {
        let mut cfg = hub.cfg.write().unwrap();
        hub.security.approve_request(&mut cfg, &body.request_id)
    };
    hub.notify_admin();
    match approved {
        Some(dev) => {
            Json(serde_json::json!({ "ok": true, "device_id": dev.device_id })).into_response()
        }
        None => (StatusCode::NOT_FOUND, "pair request not found or expired").into_response(),
    }
}

async fn reject_pair(
    State(hub): State<Arc<Hub>>,
    Json(body): Json<PairRequestAction>,
) -> Response {
    let ok = hub.security.reject_request(&body.request_id);
    hub.notify_admin();
    if ok {
        Json(serde_json::json!({ "ok": true })).into_response()
    } else {
        (StatusCode::NOT_FOUND, "pair request not found").into_response()
    }
}

async fn set_pause(State(hub): State<Arc<Hub>>, Json(body): Json<PauseReq>) -> Response {
    hub.paused.store(body.paused, Ordering::Relaxed);
    if body.paused {
        let _ = hub.backend.lock().await.release_all();
    }
    hub.broadcast_host_status();
    Json(serde_json::json!({ "ok": true, "paused": body.paused })).into_response()
}

async fn disconnect_active(State(hub): State<Arc<Hub>>) -> Response {
    let kicked = hub.kick_active(None, "disconnected").await;
    Json(serde_json::json!({ "ok": true, "disconnected": kicked })).into_response()
}

async fn revoke_device(
    State(hub): State<Arc<Hub>>,
    AxumPath(device_id): AxumPath<String>,
) -> Response {
    let removed = {
        let mut cfg = hub.cfg.write().unwrap();
        hub.security.revoke_device(&mut cfg, &device_id)
    };
    if removed {
        // Immediately disconnect active session & release all held inputs!
        hub.kick_active(Some(&device_id), "revoked").await;
        hub.notify_admin();
        Json(serde_json::json!({ "ok": true })).into_response()
    } else {
        (StatusCode::NOT_FOUND, "device not found").into_response()
    }
}

async fn update_config(State(hub): State<Arc<Hub>>, Json(patch): Json<ConfigPatch>) -> Response {
    let mut restart_needed = false;
    let mut name_changed = false;
    let (server_id, server_name) = {
        let mut cfg = hub.cfg.write().unwrap();
        if let Some(name) = patch.server_name {
            let trimmed = name.trim();
            if !trimmed.is_empty() && trimmed.chars().count() <= 40 && trimmed != cfg.server.name {
                cfg.server.name = trimmed.to_string();
                name_changed = true;
            }
        }
        if let Some(port) = patch.port {
            if (1024..=65535).contains(&port) && port != cfg.server.port {
                cfg.server.port = port;
                restart_needed = true;
            }
        }
        if let Some(v) = patch.clipboard_enabled {
            cfg.server.clipboard_enabled = v;
        }
        if let Some(dir) = patch.download_dir {
            let trimmed = dir.trim();
            if trimmed.len() <= 1024 {
                cfg.server.download_dir = trimmed.to_string();
            }
        }
        if let Some(ch) = patch.update_channel {
            cfg.server.update_channel = UpdateChannel::parse(&ch).as_str().to_string();
        }
        if let Some(v) = patch.auto_check_updates {
            cfg.server.auto_check_updates = v;
        }
        if let Some(src) = patch.update_source {
            let trimmed = src.trim();
            if trimmed.len() <= 512 {
                cfg.server.update_source = trimmed.to_string();
            }
        }
        if let Some(v) = patch.natural_scroll {
            cfg.prefs.natural_scroll = v;
        }
        if let Some(v) = patch.g3_up {
            cfg.prefs.g3_up = v;
        }
        if let Some(v) = patch.g3_down {
            cfg.prefs.g3_down = v;
        }
        if let Some(v) = patch.g3_left {
            cfg.prefs.g3_left = v;
        }
        if let Some(v) = patch.g3_right {
            cfg.prefs.g3_right = v;
        }
        if let Err(e) = cfg.save(&hub.cfg_path) {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
        (cfg.server.id.clone(), cfg.server.name.clone())
    };

    if name_changed {
        if let Ok(mut mdns) = hub.mdns.lock() {
            if let Some(handle) = mdns.as_mut() {
                if let Err(e) = handle.update(&server_id, &server_name, hub.port, hub.os) {
                    tracing::warn!("failed to refresh mDNS after rename: {e}");
                }
            }
        }
    }

    hub.broadcast_host_status();
    Json(serde_json::json!({ "ok": true, "restart_needed": restart_needed })).into_response()
}

struct DialogGuard(Arc<Hub>);

impl DialogGuard {
    fn enter(hub: &Arc<Hub>) -> Self {
        hub.dialog_active.fetch_add(1, Ordering::Relaxed);
        Self(hub.clone())
    }
}

impl Drop for DialogGuard {
    fn drop(&mut self) {
        self.0.dialog_active.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn pick_download_dir(State(hub): State<Arc<Hub>>) -> Response {
    let _guard = DialogGuard::enter(&hub);
    match tokio::task::spawn_blocking(desktop::pick_folder_native).await {
        Ok(Ok(Some(dir))) => {
            let dir_str = dir.display().to_string();
            let saved = {
                let mut cfg = hub.cfg.write().unwrap();
                cfg.server.download_dir = dir_str.clone();
                cfg.save(&hub.cfg_path)
            };
            if let Err(e) = saved {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response();
            }
            hub.notify_admin();
            Json(serde_json::json!({ "ok": true, "download_dir": dir_str })).into_response()
        }
        Ok(Ok(None)) => Json(serde_json::json!({ "ok": true, "cancelled": true })).into_response(),
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn request_trust(State(hub): State<Arc<Hub>>) -> Response {
    let trusted = hub.backend.lock().await.request_trust();
    hub.trusted.store(trusted, Ordering::Relaxed);
    hub.broadcast_host_status();
    Json(serde_json::json!({ "trusted": trusted })).into_response()
}

#[derive(Deserialize)]
struct UpdateCheckQuery {
    channel: Option<String>,
    source: Option<String>,
}

async fn admin_check_update(
    State(hub): State<Arc<Hub>>,
    Query(q): Query<UpdateCheckQuery>,
) -> Response {
    let (cfg_channel, cfg_source) = {
        let cfg = hub.cfg.read().unwrap();
        (
            cfg.server.update_channel.clone(),
            cfg.server.update_source.clone(),
        )
    };
    let channel = UpdateChannel::parse(q.channel.as_deref().unwrap_or(&cfg_channel));
    let source = q.source.unwrap_or(cfg_source);
    match check_for_updates(hub.version, channel, &source).await {
        Ok(res) => Json(res).into_response(),
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn admin_apply_update(State(hub): State<Arc<Hub>>) -> Response {
    if hub
        .update_busy
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return (
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "更新任务正在进行中" })),
        )
            .into_response();
    }
    hub.notify_admin();

    let (ch, src) = {
        let cfg = hub.cfg.read().unwrap();
        (
            UpdateChannel::parse(&cfg.server.update_channel),
            cfg.server.update_source.clone(),
        )
    };
    let checked = match check_for_updates(hub.version, ch, &src).await {
        Ok(r) => r,
        Err(e) => {
            hub.update_busy.store(false, Ordering::SeqCst);
            hub.notify_admin();
            return (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let info = match checked {
        UpdateCheckResult::UpdateAvailable { info, .. } => info,
        UpdateCheckResult::UpToDate { current, .. } => {
            hub.update_busy.store(false, Ordering::SeqCst);
            hub.notify_admin();
            return Json(serde_json::json!({
                "ok": true,
                "message": format!("当前已是最新版本 v{current}")
            }))
            .into_response();
        }
    };

    match download_and_apply_update(info, hub.version).await {
        Ok(msg) => {
            let shutdown_tx = hub.shutdown_tx.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(350)).await;
                let _ = shutdown_tx.send(());
            });
            Json(serde_json::json!({ "ok": true, "message": msg })).into_response()
        }
        Err(e) => {
            hub.update_busy.store(false, Ordering::SeqCst);
            hub.notify_admin();
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

async fn send_files(State(hub): State<Arc<Hub>>, Json(body): Json<SendFilesReq>) -> Response {
    if body.paths.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "未选择任何文件" })),
        )
            .into_response();
    }
    let mut offers = Vec::new();
    let mut errors = Vec::new();
    for raw in body.paths.iter().take(50) {
        let p = Path::new(raw);
        match hub.offer_file_to_client(p) {
            Ok(offer) => offers.push(offer),
            Err(e) => errors.push(e.to_string()),
        }
    }
    if offers.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": errors.first().cloned().unwrap_or_else(|| "没有可发送的文件".into())
            })),
        )
            .into_response();
    }
    Json(serde_json::json!({
        "ok": true,
        "offers": offers,
        "skipped": errors,
    }))
    .into_response()
}

async fn pick_and_send_files(State(hub): State<Arc<Hub>>) -> Response {
    let _guard = DialogGuard::enter(&hub);
    match tokio::task::spawn_blocking(desktop::pick_files_native).await {
        Ok(Ok(paths)) => {
            let mut offers = Vec::new();
            let mut errors = Vec::new();
            for p in paths.iter().take(50) {
                match hub.offer_file_to_client(p) {
                    Ok(o) => offers.push(o),
                    Err(e) => errors.push(e.to_string()),
                }
            }
            Json(serde_json::json!({
                "ok": true,
                "count": offers.len(),
                "offers": offers,
                "skipped": errors,
            }))
            .into_response()
        }
        Ok(Err(e)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Streams a local file dragged into the Local Admin Console browser window into a temporary
/// outbox file and registers it as an outgoing offer for the connected phone.
async fn upload_local_outbox(
    State(hub): State<Arc<Hub>>,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let raw_name = headers
        .get("x-palm-filename")
        .and_then(|v| v.to_str().ok())
        .map(percent_decode_utf8)
        .unwrap_or_else(|| "file".into());
    let safe_name = sanitize_filename(&raw_name);
    let outbox_dir = std::env::temp_dir()
        .join("palm-outbox")
        .join(random_hex(6));
    if let Err(e) = tokio::fs::create_dir_all(&outbox_dir).await {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("创建暂存目录失败: {e}") })),
        )
            .into_response();
    }
    let dest = outbox_dir.join(&safe_name);
    let mut file = match tokio::fs::File::create(&dest).await {
        Ok(f) => f,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("创建暂存文件失败: {e}") })),
            )
                .into_response();
        }
    };

    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_dir_all(&outbox_dir).await;
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": format!("读取上传数据中断: {e}") })),
                )
                    .into_response();
            }
        };
        written = written.saturating_add(bytes.len() as u64);
        if written > MAX_FILE_UPLOAD_BYTES {
            drop(file);
            let _ = tokio::fs::remove_dir_all(&outbox_dir).await;
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({ "error": "单个文件不能超过 2 GB" })),
            )
                .into_response();
        }
        if let Err(e) = file.write_all(&bytes).await {
            drop(file);
            let _ = tokio::fs::remove_dir_all(&outbox_dir).await;
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": format!("写入暂存文件失败: {e}") })),
            )
                .into_response();
        }
    }
    if let Err(e) = file.flush().await {
        drop(file);
        let _ = tokio::fs::remove_dir_all(&outbox_dir).await;
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": format!("刷新文件失败: {e}") })),
        )
            .into_response();
    }
    drop(file);

    match hub.offer_file_to_client(&dest) {
        Ok(offer) => Json(serde_json::json!({ "ok": true, "offer": offer })).into_response(),
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&outbox_dir).await;
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    }
}

async fn open_transfer_file(
    State(hub): State<Arc<Hub>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(path) = hub.files.path_for_transfer(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "文件记录不存在" })),
        )
            .into_response();
    };
    match desktop::open_path(&path) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn reveal_transfer_file(
    State(hub): State<Arc<Hub>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let Some(path) = hub.files.path_for_transfer(&id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "文件记录不存在" })),
        )
            .into_response();
    };
    match desktop::reveal_in_file_manager(&path) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn open_download_dir(State(hub): State<Arc<Hub>>) -> Response {
    let dir = {
        let cfg = hub.cfg.read().unwrap();
        resolve_download_dir(&cfg.server.download_dir)
    };
    let _ = std::fs::create_dir_all(&dir);
    match desktop::open_path(&dir) {
        Ok(()) => Json(serde_json::json!({ "ok": true })).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn set_autostart(State(hub): State<Arc<Hub>>, Json(body): Json<ToggleReq>) -> Response {
    match desktop::set_autostart(body.enabled) {
        Ok(()) => {
            hub.notify_admin();
            Json(serde_json::json!({ "ok": true, "enabled": desktop::is_autostart_enabled() }))
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn set_share_entry(State(hub): State<Arc<Hub>>, Json(body): Json<ToggleReq>) -> Response {
    let res = if body.enabled {
        desktop::install_share_entry()
    } else {
        desktop::uninstall_share_entry().map(|()| "已移除文件管理器右键共享入口".to_string())
    };
    match res {
        Ok(msg) => {
            hub.notify_admin();
            Json(serde_json::json!({
                "ok": true,
                "enabled": desktop::is_share_entry_installed(),
                "message": msg
            }))
            .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

async fn remove_transfer(
    State(hub): State<Arc<Hub>>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    let ok = hub.remove_transfer(&id);
    Json(serde_json::json!({ "ok": ok })).into_response()
}

async fn clear_transfers(State(hub): State<Arc<Hub>>) -> Response {
    hub.clear_completed_transfers();
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn shutdown(State(hub): State<Arc<Hub>>) -> Response {
    let _ = hub.shutdown_tx.send(());
    Json(serde_json::json!({ "ok": true })).into_response()
}

async fn console_index() -> Response {
    let mut resp = Html(console_ui::CONSOLE_HTML).into_response();
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

pub fn admin_router(hub: Arc<Hub>) -> Router {
    let local_upload = Router::new()
        .route("/admin/files/upload-local", post(upload_local_outbox))
        .layer(DefaultBodyLimit::disable());

    Router::new()
        .route("/admin/status", get(get_status))
        .route("/admin/events", get(sse_events))
        .route("/admin/qr.svg", get(qr_svg))
        .route("/admin/pair/rotate", post(rotate_pair))
        .route("/admin/pair/approve", post(approve_pair))
        .route("/admin/pair/reject", post(reject_pair))
        .route("/admin/pause", post(set_pause))
        .route("/admin/disconnect", post(disconnect_active))
        .route("/admin/devices/{device_id}/revoke", post(revoke_device))
        .route("/admin/config", post(update_config))
        .route("/admin/config/pick-dir", post(pick_download_dir))
        .route("/admin/trust/request", post(request_trust))
        .route("/admin/update/check", get(admin_check_update))
        .route("/admin/update/apply", post(admin_apply_update))
        .route("/admin/files/send", post(send_files))
        .route("/admin/files/pick", post(pick_and_send_files))
        .route("/admin/files/open-dir", post(open_download_dir))
        .route("/admin/files/{id}/open", post(open_transfer_file))
        .route("/admin/files/{id}/reveal", post(reveal_transfer_file))
        .route("/admin/files/{id}/remove", post(remove_transfer))
        .route("/admin/files/clear", post(clear_transfers))
        .route("/admin/system/autostart", post(set_autostart))
        .route("/admin/system/share-entry", post(set_share_entry))
        .route("/admin/shutdown", post(shutdown))
        .merge(local_upload)
        .with_state(hub)
}

#[derive(Clone)]
struct LoopbackAuth {
    token: Arc<String>,
}

fn is_loopback_host(host: &str) -> bool {
    let bare = host.split(':').next().unwrap_or("");
    bare == "127.0.0.1" || bare.eq_ignore_ascii_case("localhost")
}

fn is_loopback_origin(origin: &str) -> bool {
    origin.starts_with("http://127.0.0.1:")
        || origin == "http://127.0.0.1"
        || origin.starts_with("http://localhost:")
        || origin == "http://localhost"
}

fn extract_query_token(query: &str) -> Option<&str> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == "token" && !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

fn has_popover_query(query: &str) -> bool {
    query
        .split('&')
        .any(|pair| pair == "popover=1" || pair == "popover=true")
}

fn extract_theme_query(query: &str) -> Option<&'static str> {
    for pair in query.split('&') {
        if pair == "theme=dark" {
            return Some("dark");
        }
        if pair == "theme=light" {
            return Some("light");
        }
    }
    None
}

fn has_valid_cookie(headers: &HeaderMap, expected: &str) -> bool {
    for val in headers.get_all(header::COOKIE) {
        let Ok(raw) = val.to_str() else { continue };
        for part in raw.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k.trim() == "palm_admin" && ct_eq(v.trim().as_bytes(), expected.as_bytes()) {
                    return true;
                }
            }
        }
    }
    false
}

fn has_valid_bearer(headers: &HeaderMap, expected: &str) -> bool {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(|tok| ct_eq(tok.trim().as_bytes(), expected.as_bytes()))
        .unwrap_or(false)
}

async fn loopback_auth_middleware(
    State(auth): State<LoopbackAuth>,
    req: Request,
    next: Next,
) -> Response {
    // 1. Block DNS rebinding via Host header check.
    if let Some(host) = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()) {
        if !is_loopback_host(host) {
            return (StatusCode::FORBIDDEN, "invalid host").into_response();
        }
    }
    // 2. Block cross-site browser requests via Origin header check.
    if let Some(origin) = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if !is_loopback_origin(origin) {
            return (StatusCode::FORBIDDEN, "cross-origin admin access denied").into_response();
        }
    }

    // 3. Initial browser / WebView2 handoff: `GET /?token=<secret>` exchanges token for an HttpOnly
    //    cookie and redirects to `/` (or `/?popover=1` for tray popover mode) so the secret never
    //    lingers in the URL bar or history.
    if req.uri().path() == "/" {
        if let Some(q) = req.uri().query() {
            if let Some(tok) = extract_query_token(q) {
                if ct_eq(tok.as_bytes(), auth.token.as_bytes()) {
                    let target = if has_popover_query(q) {
                        match extract_theme_query(q) {
                            Some("dark") => "/?popover=1&theme=dark",
                            Some("light") => "/?popover=1&theme=light",
                            _ => "/?popover=1",
                        }
                    } else {
                        "/"
                    };
                    let mut resp = StatusCode::SEE_OTHER.into_response();
                    resp.headers_mut()
                        .insert(header::LOCATION, HeaderValue::from_static(target));
                    if let Ok(cookie) = HeaderValue::from_str(&format!(
                        "palm_admin={}; HttpOnly; SameSite=Strict; Path=/",
                        auth.token
                    )) {
                        resp.headers_mut().insert(header::SET_COOKIE, cookie);
                    }
                    return resp;
                }
                return (StatusCode::UNAUTHORIZED, "invalid admin token").into_response();
            }
        }
    }

    if has_valid_bearer(req.headers(), &auth.token) || has_valid_cookie(req.headers(), &auth.token)
    {
        return next.run(req).await;
    }

    (
        StatusCode::UNAUTHORIZED,
        "unauthorized: open Palm Local Console from the Palm tray or terminal link",
    )
        .into_response()
}

/// Bind an authenticated `127.0.0.1` loopback admin server serving both `/admin/*` APIs
/// and the self-contained Local Admin Console UI at `/`.
pub async fn serve_loopback(hub: Arc<Hub>, token: String) -> anyhow::Result<u16> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();

    let auth = LoopbackAuth {
        token: Arc::new(token),
    };
    let router = admin_router(hub.clone())
        .route("/", get(console_index))
        .layer(middleware::from_fn_with_state(
            auth,
            loopback_auth_middleware,
        ));

    let mut shutdown_rx = hub.shutdown_tx.subscribe();
    tracing::info!(port, "local loopback admin console ready (127.0.0.1 only)");

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => break,
                accepted = listener.accept() => {
                    let Ok((stream, _)) = accepted else { continue };
                    let _ = stream.set_nodelay(true);
                    let tower_svc = router.clone();
                    tokio::spawn(async move {
                        use hyper::service::service_fn;
                        use hyper_util::rt::TokioIo;
                        use tower::Service as _;

                        let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                            let req = req.map(Body::new);
                            tower_svc.clone().call(req)
                        });
                        if let Err(e) = hyper::server::conn::http1::Builder::new()
                            .serve_connection(TokioIo::new(stream), svc)
                            .await
                        {
                            tracing::debug!("admin loopback conn ended: {e}");
                        }
                    });
                }
            }
        }
    });

    Ok(port)
}

#[cfg(unix)]
pub async fn serve_unix(socket_path: &Path, hub: Arc<Hub>) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if let Some(parent) = socket_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if socket_path.exists() {
        let _ = std::fs::remove_file(socket_path);
    }

    let listener = tokio::net::UnixListener::bind(socket_path)?;
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;
    tracing::info!(path = %socket_path.display(), "admin Unix socket ready (mode 0600)");

    let router = admin_router(hub.clone());
    let mut shutdown_rx = hub.shutdown_tx.subscribe();

    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => break,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let tower_svc = router.clone();
                tokio::spawn(async move {
                    use hyper::service::service_fn;
                    use hyper_util::rt::TokioIo;
                    use tower::Service as _;

                    let svc = service_fn(move |req: hyper::Request<hyper::body::Incoming>| {
                        let req = req.map(Body::new);
                        tower_svc.clone().call(req)
                    });
                    if let Err(e) = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), svc)
                        .await
                    {
                        tracing::debug!("admin uds conn ended: {e}");
                    }
                });
            }
        }
    }
    let _ = std::fs::remove_file(socket_path);
    Ok(())
}
