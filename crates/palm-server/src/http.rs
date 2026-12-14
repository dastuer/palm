//! Public LAN HTTP router — strictly minimal surface area.
//!
//! Exposes ONLY:
//! - `GET /`                 : clean landing/status page (no admin controls, no tokens)
//! - `GET /health`           : non-sensitive discovery probe
//! - `GET /ws`               : Protocol v2 WebSocket endpoint
//! - `GET /api/files`        : active-session authenticated file offer list
//! - `POST /api/files/upload`: active-session authenticated streaming file upload (up to 2 GB)
//! - `GET /api/files/{id}`   : active-session authenticated streaming file download
//!
//! All admin/pairing/device-management APIs live exclusively on the local Unix Domain Socket (`admin.rs`).

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;

use crate::hub::Hub;

const LANDING_HTML: &str = r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Palm v2</title>
<style>
  :root { color-scheme: dark light; }
  body {
    margin: 0; min-height: 100dvh; display: grid; place-items: center;
    font: 15px/1.6 -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif;
    background: #0b0c0e; color: #eceef2; padding: 24px; box-sizing: border-box;
  }
  @media (prefers-color-scheme: light) {
    body { background: #f2f4f7; color: #111827; }
    .card { background: #ffffff; border-color: rgba(15,23,42,.08); }
    .dim { color: #64748b; }
  }
  .card {
    max-width: 380px; width: 100%; padding: 28px 24px; border-radius: 20px;
    background: #14161b; border: 1px solid rgba(255,255,255,.07); text-align: center;
  }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 600; }
  .dim { color: #8c95a6; font-size: 14px; margin: 0; }
  .pill {
    display: inline-block; margin-top: 16px; padding: 5px 12px; border-radius: 999px;
    background: rgba(59,130,246,.14); color: #3b82f6; font-size: 12px; font-weight: 500;
  }
</style>
</head>
<body>
  <div class="card">
    <h1>Palm 服务运行中</h1>
    <p class="dim">请打开手机端 Palm App，在局域网列表中点击此电脑或扫描电脑菜单栏中的二维码配对连接。</p>
    <span class="pill">Protocol v2 · Local LAN Only</span>
  </div>
</body>
</html>
"#;

async fn landing() -> Response {
    Html(LANDING_HTML).into_response()
}

async fn health(State(hub): State<Arc<Hub>>) -> Response {
    let cfg = hub.cfg.read().unwrap();
    axum::Json(serde_json::json!({
        "service": "palm",
        "protocol": palm_protocol::PROTOCOL_VERSION,
        "version": hub.version,
        "os": hub.os,
        "server_id": cfg.server.id,
        "server_name": cfg.server.name,
    }))
    .into_response()
}

pub fn public_router(hub: Arc<Hub>) -> Router {
    let upload_route = Router::new()
        .route("/api/files/upload", post(crate::files::upload_file))
        .layer(DefaultBodyLimit::disable());

    Router::new()
        .route("/", get(landing))
        .route("/health", get(health))
        .route("/ws", get(crate::ws::ws_upgrade))
        .route("/api/files", get(crate::files::list_files))
        .route("/api/files/{id}", get(crate::files::download_file))
        .merge(upload_route)
        .with_state(hub)
}
