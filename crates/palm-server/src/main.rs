//! Palm v2 Server daemon entry point.
//!
//! Runs either standalone in a terminal or supervised by the native macOS SwiftUI MenuBar app.

#[cfg(unix)]
mod admin;
mod config;
mod http;
mod hub;
mod network;
mod security;
mod udp;
mod update;
mod ws;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[cfg(unix)]
use crate::config::default_socket_path;
use crate::config::{default_config_path, Config};
use crate::hub::Hub;
use crate::network::{pair_uri, primary_lan_ip, print_terminal_qr, MdnsHandle};
use crate::update::{check_for_updates, format_terminal_report, UpdateChannel, UpdateCheckResult};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Args {
    port: Option<u16>,
    no_mdns: bool,
    headless: bool,
    check_update: bool,
    channel: Option<String>,
    update_source: Option<String>,
    config: Option<PathBuf>,
    socket: Option<PathBuf>,
}

fn parse_args() -> Args {
    let mut args = Args {
        port: None,
        no_mdns: false,
        headless: false,
        check_update: false,
        channel: None,
        update_source: None,
        config: None,
        socket: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "-p" | "--port" => args.port = it.next().and_then(|v| v.parse().ok()),
            "--no-mdns" => args.no_mdns = true,
            "--headless" => args.headless = true,
            "--check-update" => args.check_update = true,
            "--channel" => args.channel = it.next(),
            "--update-source" => args.update_source = it.next(),
            "--config" => args.config = it.next().map(PathBuf::from),
            "--socket" => args.socket = it.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!(
                    "palm-server {VERSION} (Protocol v{})\n\n\
                     Usage: palm-server [OPTIONS]\n\n\
                     Options:\n  \
                     -p, --port N           LAN HTTP/WS port (default: config or 8787)\n  \
                     --no-mdns              Disable _palm._tcp mDNS broadcast\n  \
                     --headless             Suppress terminal QR banner (for macOS MenuBar host)\n  \
                     --check-update         Check for updates once and exit\n  \
                     --channel stable|beta  Override update channel (stable or beta)\n  \
                     --update-source URL    Custom manifest JSON URL or GitHub mirror prefix\n  \
                     --config PATH          Config file path\n  \
                     --socket PATH          Local admin Unix socket path\n  \
                     -V, --version          Print version",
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
    #[cfg(unix)]
    let socket_path = args.socket.unwrap_or_else(default_socket_path);
    #[cfg(not(unix))]
    let _ = &args.socket;
    let mut cfg = Config::load_or_create(&cfg_path)?;
    if let Some(ch) = args.channel.as_deref() {
        cfg.server.update_channel = UpdateChannel::parse(ch).as_str().to_string();
    }
    if let Some(src) = args.update_source.as_deref() {
        cfg.server.update_source = src.trim().to_string();
    }

    if args.check_update {
        let ch = UpdateChannel::parse(&cfg.server.update_channel);
        match check_for_updates(VERSION, ch, &cfg.server.update_source).await {
            Ok(res) => {
                println!("{}", format_terminal_report(&res));
                return Ok(());
            }
            Err(e) => {
                eprintln!("❌ 检查更新失败: {e}");
                std::process::exit(1);
            }
        }
    }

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
        let ch = UpdateChannel::parse(&cfg.server.update_channel);
        println!("\nPalm Server v{VERSION} (Protocol v{})", palm_protocol::PROTOCOL_VERSION);
        println!("  电脑名称: {} ({})", cfg.server.name, std::env::consts::OS);
        println!("  局域网地址: {ip}:{port}");
        println!("  配置文件: {}", cfg_path.display());
        println!("  更新渠道: {} ({})", ch.label_zh(), ch.as_str());
        #[cfg(target_os = "macos")]
        println!(
            "  输入权限: {}",
            if trusted {
                "已授权"
            } else {
                "未授权（请在系统设置 → 隐私与安全性 → 辅助功能中勾选）"
            }
        );
        #[cfg(target_os = "windows")]
        let _ = trusted;
        #[cfg(target_os = "linux")]
        let _ = trusted;
        #[cfg(unix)]
        println!("  管理通道: {}", socket_path.display());
        println!("\n使用 Palm App 扫码配对（或打开 App 自动发现后在此终端按 y 确认）：\n");
        print_terminal_qr(&uri);
        println!("  {uri}");
        println!("  终端指令: y 同意配对 | n 拒绝配对 | qr 刷新二维码 | update 检查更新 | channel stable/beta\n");

        spawn_terminal_pair_helper(hub.clone());

        if cfg.server.auto_check_updates {
            let src = cfg.server.update_source.clone();
            tokio::spawn(async move {
                if let Ok(res @ UpdateCheckResult::UpdateAvailable { .. }) =
                    check_for_updates(VERSION, ch, &src).await
                {
                    println!("\n{}\n", format_terminal_report(&res));
                }
            });
        }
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

/// Interactive terminal helper for standalone Windows / Linux / CLI runs:
/// - Announces incoming LAN pairing requests with their 6-digit verification code.
/// - Accepts `y` (approve), `n` (reject), and `qr` (rotate & print QR) from stdin.
fn spawn_terminal_pair_helper(hub: Arc<Hub>) {
    let hub_watch = hub.clone();
    tokio::spawn(async move {
        let mut admin_rx = hub_watch.admin_tx.subscribe();
        let mut shutdown_rx = hub_watch.shutdown_tx.subscribe();
        let mut announced: HashSet<String> = HashSet::new();
        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => break,
                res = admin_rx.recv() => {
                    if matches!(res, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                        break;
                    }
                    let pending = hub_watch.security.list_pending();
                    let active_ids: HashSet<String> =
                        pending.iter().map(|p| p.request_id.clone()).collect();
                    announced.retain(|id| active_ids.contains(id));
                    for p in pending {
                        if announced.insert(p.request_id.clone()) {
                            let code = if p.code.len() == 6 {
                                format!("{} {}", &p.code[..3], &p.code[3..])
                            } else {
                                p.code.clone()
                            };
                            println!(
                                "\n🔔 收到配对请求: 「{}」({})  验证码: [{}]",
                                p.device_name, p.platform, code
                            );
                            println!("   输入 y 回车允许连接，输入 n 回车拒绝（或在手机上输入此验证码）\n");
                        }
                    }
                }
            }
        }
    });

    let rt_handle = tokio::runtime::Handle::current();
    let _ = std::thread::Builder::new()
        .name("palm-tty".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                let Ok(line) = line else { break };
                let cmd = line.trim().to_ascii_lowercase();
                if cmd.is_empty() {
                    continue;
                }
                match cmd.as_str() {
                    "y" | "yes" => {
                        let pending = hub.security.list_pending();
                        if let Some(req) = pending.into_iter().max_by_key(|p| p.expires_in_secs) {
                            let approved = {
                                let mut cfg = hub.cfg.write().unwrap();
                                hub.security.approve_request(&mut cfg, &req.request_id)
                            };
                            hub.notify_admin();
                            if let Some(dev) = approved {
                                println!("✅ 已允许「{}」配对并连接。", dev.name);
                            } else {
                                println!("⚠️  配对请求已过期。");
                            }
                        } else {
                            println!("当前没有待确认的配对请求。");
                        }
                    }
                    "n" | "no" => {
                        let pending = hub.security.list_pending();
                        if let Some(req) = pending.into_iter().max_by_key(|p| p.expires_in_secs) {
                            let ok = hub.security.reject_request(&req.request_id);
                            hub.notify_admin();
                            if ok {
                                println!("❌ 已拒绝「{}」的配对请求。", req.device_name);
                            }
                        } else {
                            println!("当前没有待确认的配对请求。");
                        }
                    }
                    "qr" => {
                        let token = hub.security.rotate_token();
                        let ip = primary_lan_ip();
                        let (id, name) = {
                            let cfg = hub.cfg.read().unwrap();
                            (cfg.server.id.clone(), cfg.server.name.clone())
                        };
                        let uri = pair_uri(&ip, hub.port, &token, &id, &name);
                        println!("\n新的配对二维码（{ip}:{}）：\n", hub.port);
                        print_terminal_qr(&uri);
                        println!("  {uri}\n");
                        hub.notify_admin();
                    }
                    "u" | "update" => {
                        let (ch, src) = {
                            let cfg = hub.cfg.read().unwrap();
                            (
                                UpdateChannel::parse(&cfg.server.update_channel),
                                cfg.server.update_source.clone(),
                            )
                        };
                        println!("正在检查更新（渠道：{}）...", ch.label_zh());
                        rt_handle.spawn(async move {
                            match check_for_updates(VERSION, ch, &src).await {
                                Ok(res) => println!("{}\n", format_terminal_report(&res)),
                                Err(e) => println!("❌ 检查更新失败: {e}\n"),
                            }
                        });
                    }
                    s if s == "channel" || s.starts_with("channel ") => {
                        let arg = s.strip_prefix("channel").unwrap_or("").trim();
                        if arg.is_empty() {
                            let ch = {
                                let cfg = hub.cfg.read().unwrap();
                                UpdateChannel::parse(&cfg.server.update_channel)
                            };
                            println!(
                                "当前更新渠道: {} ({})  用法: channel stable | channel beta",
                                ch.label_zh(),
                                ch.as_str()
                            );
                        } else if matches!(arg, "stable" | "beta" | "preview") {
                            let next = UpdateChannel::parse(arg);
                            let saved = {
                                let mut cfg = hub.cfg.write().unwrap();
                                cfg.server.update_channel = next.as_str().to_string();
                                cfg.save(&hub.cfg_path)
                            };
                            hub.notify_admin();
                            match saved {
                                Ok(()) => println!(
                                    "✅ 已切换更新渠道为 {} ({})，输入 update 立即检查更新。",
                                    next.label_zh(),
                                    next.as_str()
                                ),
                                Err(e) => println!("⚠️  保存配置失败: {e}"),
                            }
                        } else {
                            println!("未知渠道「{arg}」，可选: stable（稳定版）或 beta（预览版）");
                        }
                    }
                    _ => {
                        println!("可用指令: y 同意配对 | n 拒绝配对 | qr 刷新二维码 | update 检查更新 | channel stable/beta");
                    }
                }
            }
        });
}
