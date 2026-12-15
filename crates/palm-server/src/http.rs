//! Public LAN HTTP router — strictly minimal surface area.
//!
//! Exposes ONLY:
//! - `GET /` & static PWA assets : embedded Web PWA v2 zero-install client (or clean fallback landing page)
//! - `GET /health`               : non-sensitive discovery probe
//! - `GET /ws`                   : Protocol v2 WebSocket endpoint
//! - `GET /api/files`            : active-session authenticated file offer list
//! - `POST /api/files/upload`    : active-session authenticated streaming file upload (up to 2 GB)
//! - `GET /api/files/{id}`       : active-session authenticated streaming file download
//!
//! All admin/pairing/device-management APIs live exclusively on the local Unix Domain Socket
//! or authenticated `127.0.0.1` loopback console (`admin.rs`), NEVER on the LAN router.

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::{header, HeaderValue, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;

use crate::hub::Hub;
use crate::web_assets;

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
    background: #0A0B0E; color: #F1F3F7; padding: 24px; box-sizing: border-box;
  }
  @media (prefers-color-scheme: light) {
    body { background: #EEF0F4; color: #111827; }
    .card { background: #FFFFFF; border-color: rgba(15,23,42,.09); }
    .dim { color: #5B6475; }
  }
  .card {
    max-width: 380px; width: 100%; padding: 28px 24px; border-radius: 20px;
    background: #161920; border: 1px solid rgba(255,255,255,.08); text-align: center;
  }
  h1 { margin: 0 0 6px; font-size: 20px; font-weight: 600; }
  .dim { color: #9AA3B5; font-size: 14px; margin: 0; }
  .pill {
    display: inline-block; margin-top: 16px; padding: 5px 12px; border-radius: 999px;
    background: rgba(59,130,246,.15); color: #3B82F6; font-size: 12px; font-weight: 500;
  }
</style>
</head>
<body>
  <div class="card">
    <h1>Palm 服务运行中</h1>
    <p class="dim">请打开手机端 Palm App，在局域网列表中点击此电脑或扫描电脑控制面板中的二维码配对连接。</p>
    <span class="pill">Protocol v2 · Local LAN Only</span>
  </div>
</body>
</html>
"#;

fn serve_embedded(path: &str) -> Option<Response> {
    let (bytes, mime, cache) = web_assets::lookup(path)?;
    let mut resp = Response::new(axum::body::Body::from(bytes));
    let headers = resp.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(mime));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Some(resp)
}

async fn landing() -> Response {
    if let Some(resp) = serve_embedded("/index.html") {
        return resp;
    }
    Html(LANDING_HTML).into_response()
}

async fn static_fallback(uri: Uri) -> Response {
    let path = uri.path();
    // Never mask API or admin probes with SPA fallback.
    if path.starts_with("/api/") || path.starts_with("/admin/") || path == "/ws" {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(resp) = serve_embedded(path) {
        return resp;
    }
    StatusCode::NOT_FOUND.into_response()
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
        "web_pwa": web_assets::HAS_WEB_PWA,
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
        .fallback(get(static_fallback))
        .with_state(hub)
}
