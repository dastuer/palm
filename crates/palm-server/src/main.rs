//! Palm v2 Server daemon entry point.
//!
//! Runs either standalone in a terminal or supervised by the native macOS SwiftUI MenuBar app.

mod admin;
mod config;
mod http;
mod hub;
mod network;
mod security;
mod udp;
mod ws;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::config::{default_config_path, default_socket_path, Config};
use crate::hub::Hub;
use crate::network::{pair_uri, primary_lan_ip, print_terminal_qr, MdnsHandle};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Args {
    port: Option<u16>,
    no_mdns: bool,
    headless: bool,
    config: Option<PathBuf>,
    socket: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut args = Args {
        port: None,
        no_mdns: false,
        headless: false,
        config: None,
        socket: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-p" | "--port" => args.port = it.next().and_then(|v| v.parse().ok()),
            "--no-mdns" => args.no_mdns = true,
            "--headless" => args.headless = true,
            "--config" => args.config = it.next().map(PathBuf::from),
            "--socket" => args.socket = it.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!(
                    "palm-server {VERSION} (Protocol v{})\n\n\
                     Usage: palm-server [OPTIONS]\n\n\
                     Options:\n  \
                     -p, --port N       LAN HTTP/WS port (default: config or 8787)\n  \
                     --no-mdns          Disable _palm._tcp mDNS broadcast\n  \
                     --headless         Suppress terminal QR banner (for macOS MenuBar host)\n  \
                     --config PATH      Config file path\n  \
                     --socket PATH      Local admin Unix socket path\n  \
                     -V, --version      Print version",
                    palm_protocol::PROTOCOL_VERSION
                );
                std::process::exit(0);
            }
            "-V" | "--version" => {
                println!("palm-server {VERSION}");
                std::process::exit(0);
            }
            other => {
                eprintln!("unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }
    args
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,palm_server=info,palm_input=info".into()),
        )
        .with_target(false)
        .init();

    let args = parse_args();
    let cfg_path = args.config.unwrap_or_else(default_config_path);
    let socket_path = args.socket.unwrap_or_else(default_socket_path);
    let cfg = Config::load_or_create(&cfg_path)?;
    let port = args.port.unwrap_or(cfg.server.port);

    let backend = palm_input::create_backend();
    let trusted = backend.trusted();

    let mdns = if args.no_mdns {
        None
    } else {
        match MdnsHandle::start(
            &cfg.server.id,
            &cfg.server.name,
            port,
            std::env::consts::OS,
        ) {
            Ok(h) => Some(h),
            Err(e) => {
                tracing::warn!("mDNS broadcast unavailable (QR/manual connect still works): {e}");
                None
            }
        }
    };

    let hub = Hub::new(cfg.clone(), cfg_path.clone(), port, backend, mdns);

    // Bind public LAN TCP socket first so duplicate instances fail fast cleanly.
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;

    // Bind same-port UDP socket for zero-HoL authenticated pointer fast-path.
    match tokio::net::UdpSocket::bind(("0.0.0.0", port)).await {
        Ok(udp_sock) => {
            hub.udp_port.store(port, Ordering::Relaxed);
            let hub_udp = hub.clone();
            tokio::spawn(async move {
                udp::serve_udp(udp_sock, hub_udp).await;
            });
            tracing::info!(port, "UDP pointer fast-path ready");
        }
        Err(e) => {
            tracing::warn!(port, "UDP fast-path unavailable (falling back to WS TCP): {e}");
        }
    }

    if !args.headless {
        let ip = primary_lan_ip();
        let token = hub.security.current_or_rotate_token();
        let uri = pair_uri(&ip, port, &token, &cfg.server.id, &cfg.server.name);
        println!("\nPalm Server v{VERSION} (Protocol v{})", palm_protocol::PROTOCOL_VERSION);
        println!("  电脑名称: {}", cfg.server.name);
        println!("  局域网地址: {ip}:{port}");
        println!("  输入权限: {}", if trusted { "已授权" } else { "未授权（请在系统设置 → 隐私与安全性 → 辅助功能中勾选）" });
        println!("  管理通道: {}", socket_path.display());
        println!("\n使用 Palm App 扫码配对（或打开 App 自动发现）：\n");
        print_terminal_qr(&uri);
        println!("  {uri}\n");
    }

    // 1) Local owner-only Unix Domain Socket admin server
    #[cfg(unix)]
    {
        let hub_uds = hub.clone();
        let sock = socket_path.clone();
        tokio::spawn(async move {
            if let Err(e) = admin::serve_unix(&sock, hub_uds).await {
                tracing::error!("admin UDS server failed: {e}");
            }
        });
    }

    // 2) Live Accessibility permission watcher (pushes updates instantly when granted)
    {
        let hub_watch = hub.clone();
        let mut shutdown_rx = hub.shutdown_tx.subscribe();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(1500));
            loop {
                tokio::select! {
                    _ = shutdown_rx.recv() => break,
                    _ = interval.tick() => {
                        let now_trusted = palm_input::is_trusted_fast();
                        let prev = hub_watch.trusted.swap(now_trusted, Ordering::Relaxed);
                        if prev != now_trusted {
                            tracing::info!(trusted = now_trusted, "input permission state changed");
                            hub_watch.broadcast_host_status();
                        }
                    }
                }
            }
        });
    }

    // 3) Live CoreAudio media/volume/mute watcher (active only while a client is connected; 0% idle CPU)
    {
        let hub_media = hub.clone();
        let mut shutdown_rx = hub.shutdown_tx.subscribe();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(500));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = shutdown_rx.recv() => break,
                    _ = interval.tick() => {
                        if hub_media.has_active.load(Ordering::Relaxed) {
                            hub_media.refresh_media();
                        }
                    }
                }
            }
        });
    }

    // 3) OS signal handler -> graceful shutdown
    {
        let shutdown_tx = hub.shutdown_tx.clone();
        tokio::spawn(async move {
            wait_shutdown_signal().await;
            let _ = shutdown_tx.send(());
        });
    }

    // 4) Public LAN HTTP/WS accept loop with TCP_NODELAY
    let router = http::public_router(hub.clone());
    let mut shutdown_rx = hub.shutdown_tx.subscribe();
    tracing::info!(port, "palm-server listening");

    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => {
                tracing::info!("shutting down palm-server");
                break;
            }
            accepted = listener.accept() => {
                let Ok((stream, _addr)) = accepted else { continue };
                let _ = stream.set_nodelay(true);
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
                        .with_upgrades()
                        .await
                    {
                        tracing::debug!("lan connection ended: {e}");
                    }
                });
            }
        }
    }

    // Cleanly release inputs and remove socket file on exit.
    let _ = hub.backend.lock().await.release_all();
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket_path);
    Ok(())
}

async fn wait_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut sig) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sig.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}
