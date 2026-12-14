//! Local Unix Domain Socket (0600) Admin API for the macOS native MenuBar companion app.
//!
//! Because this router ONLY binds to a mode-0600 owner-only Unix socket (never TCP/LAN),
//! LAN peers cannot invoke pair approval, QR rotation, config updates, or device revocation.

use std::convert::Infallible;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use serde::Deserialize;

use crate::hub::Hub;
use crate::network::{pair_uri, primary_lan_ip, render_qr_svg};
use crate::update::{check_for_updates, UpdateChannel};

#[derive(Deserialize)]
struct StatusQuery {
    ip: Option<String>,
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
    g4_up: Option<String>,
    g4_down: Option<String>,
    g4_left: Option<String>,
    g4_right: Option<String>,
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

async fn rotate_pair(State(hub): State<Arc<Hub>>, Query(q): Query<StatusQuery>) -> Response {
    let token = hub.security.rotate_token();
    let (id, name) = {
        let cfg = hub.cfg.read().unwrap();
        (cfg.server.id.clone(), cfg.server.name.clone())
    };
    let ip = q.ip.unwrap_or_else(primary_lan_ip);
    let uri = pair_uri(&ip, hub.port, &token, &id, &name);
    let qr_svg = render_qr_svg(&uri);
    hub.notify_admin();
    Json(serde_json::json!({
        "pair_uri": uri,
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
        Some(dev) => Json(serde_json::json!({ "ok": true, "device_id": dev.device_id })).into_response(),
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
        if let Some(v) = patch.g4_up {
            cfg.prefs.g4_up = v;
        }
        if let Some(v) = patch.g4_down {
            cfg.prefs.g4_down = v;
        }
        if let Some(v) = patch.g4_left {
            cfg.prefs.g4_left = v;
        }
        if let Some(v) = patch.g4_right {
            cfg.prefs.g4_right = v;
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
        (cfg.server.update_channel.clone(), cfg.server.update_source.clone())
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

pub fn admin_router(hub: Arc<Hub>) -> Router {
    Router::new()
        .route("/admin/status", get(get_status))
        .route("/admin/events", get(sse_events))
        .route("/admin/pair/rotate", post(rotate_pair))
        .route("/admin/pair/approve", post(approve_pair))
        .route("/admin/pair/reject", post(reject_pair))
        .route("/admin/pause", post(set_pause))
        .route("/admin/disconnect", post(disconnect_active))
        .route("/admin/devices/{device_id}/revoke", post(revoke_device))
        .route("/admin/config", post(update_config))
        .route("/admin/trust/request", post(request_trust))
        .route("/admin/update/check", get(admin_check_update))
        .route("/admin/files/send", post(send_files))
        .route("/admin/files/{id}/remove", post(remove_transfer))
        .route("/admin/files/clear", post(clear_transfers))
        .route("/admin/shutdown", post(shutdown))
        .with_state(hub)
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
                        let req = req.map(axum::body::Body::new);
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
