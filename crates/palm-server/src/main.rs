//! Palm v2 Server daemon entry point.
//!
//! Runs standalone on Windows / Linux (with native Windows system tray + WebView2 tray popover,
//! authenticated `127.0.0.1` Local Admin Console, desktop notifications, and optional terminal
//! helper) or supervised by the native macOS SwiftUI MenuBar app via mode-0600 Unix Domain Socket.

#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod admin;
mod config;
mod console_ui;
mod desktop;
mod files;
mod http;
mod hub;
mod network;
mod security;
#[cfg(target_os = "windows")]
mod tray_win;
mod udp;
mod update;
mod web_assets;
#[cfg(target_os = "windows")]
mod webview2_win;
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
use crate::config::{default_config_path, random_hex, Config};
use crate::hub::Hub;
use crate::network::{pair_uri, primary_lan_ip, print_terminal_qr, web_pair_url, MdnsHandle};
use crate::update::{
    check_for_updates, download_and_apply_update, format_terminal_report, UpdateChannel,
    UpdateCheckResult,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Args {
    port: Option<u16>,
    no_mdns: bool,
    headless: bool,
    terminal: bool,
    open_console: bool,
    no_tray: bool,
    wait_bind: bool,
    check_update: bool,
    apply_update: bool,
    install_share: bool,
    uninstall_share: bool,
    autostart: Option<bool>,
    send_files: Vec<PathBuf>,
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
        terminal: false,
        open_console: false,
        no_tray: false,
        wait_bind: false,
        check_update: false,
        apply_update: false,
        install_share: false,
        uninstall_share: false,
        autostart: None,
        send_files: Vec::new(),
        channel: None,
        update_source: None,
        config: None,
        socket: None,
    };
    let mut it = std::env::args().skip(1);
    let mut collecting_send = false;
    while let Some(a) = it.next() {
        if collecting_send {
            if a.starts_with('-') && a != "--" {
                collecting_send = false;
            } else if a == "--" {
                continue;
            } else {
                args.send_files.push(PathBuf::from(a));
                continue;
            }
        }
        match a.as_str() {
            "-p" | "--port" => args.port = it.next().and_then(|v| v.parse().ok()),
            "--no-mdns" => args.no_mdns = true,
            "--headless" => args.headless = true,
            "--terminal" => args.terminal = true,
            "--open-console" => args.open_console = true,
            "--no-tray" => args.no_tray = true,
            "--wait-bind" => args.wait_bind = true,
            "--check-update" => args.check_update = true,
            "--apply-update" => args.apply_update = true,
            "--install-share" => args.install_share = true,
            "--uninstall-share" => args.uninstall_share = true,
            "--autostart" => {
                if let Some(v) = it.next() {
                    match v.to_ascii_lowercase().as_str() {
                        "on" | "true" | "1" | "enable" => args.autostart = Some(true),
                        "off" | "false" | "0" | "disable" => args.autostart = Some(false),
                        _ => {
                            eprintln!("--autostart expects `on` or `off`");
                            std::process::exit(2);
                        }
                    }
                } else {
                    eprintln!("--autostart requires `on` or `off`");
                    std::process::exit(2);
                }
            }
            "--send" => {
                collecting_send = true;
                if let Some(p) = it.next() {
                    args.send_files.push(PathBuf::from(p));
                }
            }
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
                     --headless             Suppress terminal QR banner & stdin prompt\n  \
                     --terminal             Enable interactive terminal QR & CLI commands on Windows\n  \
                     --open-console         Open tray popover (Windows) or browser console on startup\n  \
                     --no-tray              Disable Windows system tray icon & popover\n  \
                     --send FILE [FILE...]  Push file(s) to connected phone via running Palm daemon\n  \
                     --install-share        Register file manager right-click / share entry\n  \
                     --uninstall-share      Remove file manager right-click / share entry\n  \
                     --autostart on|off     Enable or disable launch at login (Windows / Linux)\n  \
                     --check-update         Check for updates once and exit\n  \
                     --apply-update         Download, verify, and apply update (Windows / Linux)\n  \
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

#[cfg(target_os = "windows")]
fn attach_parent_console_if_needed() -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    };
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            return true;
        }
        AttachConsole(ATTACH_PARENT_PROCESS) != 0
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    let has_console = attach_parent_console_if_needed();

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

    if let Some(enabled) = args.autostart {
        if let Err(e) = desktop::set_autostart(enabled) {
            eprintln!("❌ 设置开机自启动失败: {e}");
            std::process::exit(1);
        }
        println!(
            "✅ {}",
            if enabled {
                "已开启开机自动启动"
            } else {
                "已关闭开机自动启动"
            }
        );
        return Ok(());
    }

    if args.install_share {
        match desktop::install_share_entry() {
            Ok(msg) => {
                println!("✅ {msg}");
                return Ok(());
            }
            Err(e) => {
                eprintln!("❌ 注册文件管理器共享入口失败: {e}");
                std::process::exit(1);
            }
        }
    }

    if args.uninstall_share {
        if let Err(e) = desktop::uninstall_share_entry() {
            eprintln!("❌ 移除文件管理器共享入口失败: {e}");
            std::process::exit(1);
        }
        println!("✅ 已移除文件管理器共享入口");
        return Ok(());
    }

    if !args.send_files.is_empty() {
        let res = send_files_to_running_daemon(
            &cfg_path,
            #[cfg(unix)]
            &socket_path,
            &args.send_files,
        )
        .await;
        if let Err(e) = res {
            eprintln!("❌ 发送文件失败: {e}");
            #[cfg(target_os = "windows")]
            if !has_console {
                desktop::show_windows_message("Palm 发送文件失败", &e.to_string(), true);
            }
            std::process::exit(1);
        }
        return Ok(());
    }

    let mut cfg = Config::load_or_create(&cfg_path)?;
    if let Some(ch) = args.channel.as_deref() {
        cfg.server.update_channel = UpdateChannel::parse(ch).as_str().to_string();
    }
    if let Some(src) = args.update_source.as_deref() {
        cfg.server.update_source = src.trim().to_string();
    }

    if args.check_update || args.apply_update {
        let ch = UpdateChannel::parse(&cfg.server.update_channel);
        match check_for_updates(VERSION, ch, &cfg.server.update_source).await {
            Ok(res) => {
                println!("{}", format_terminal_report(&res));
                if args.apply_update {
                    if let UpdateCheckResult::UpdateAvailable { info, .. } = res {
                        match download_and_apply_update(info, VERSION).await {
                            Ok(msg) => println!("✅ {msg}"),
                            Err(e) => {
                                eprintln!("❌ 自动更新失败: {e}");
                                std::process::exit(1);
                            }
                        }
                    }
                }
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
    // During UAC admin handoff (`--wait-bind`), wait briefly for the previous process to exit.
    let listener = {
        let max_tries = if args.wait_bind { 30 } else { 1 };
        let mut attempt = 0u32;
        loop {
            match tokio::net::TcpListener::bind(("0.0.0.0", port)).await {
                Ok(l) => break l,
                Err(e)
                    if e.kind() == std::io::ErrorKind::AddrInUse && attempt + 1 < max_tries =>
                {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
                Err(e) => {
                    #[cfg(target_os = "windows")]
                    if e.kind() == std::io::ErrorKind::AddrInUse
                        && !args.no_tray
                        && tray_win::focus_existing_popover()
                    {
                        tracing::info!(
                            "existing Palm instance already running; raised tray popover"
                        );
                        return Ok(());
                    }
                    return Err(e.into());
                }
            }
        }
    };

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

    // 1) Local owner-only Unix Domain Socket admin server (macOS MenuBar app & Linux CLI/IPC)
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

    // 2) Authenticated 127.0.0.1 loopback Local Admin Console (always on Windows/Linux; optional on macOS)
    let enable_loopback_console = !cfg!(target_os = "macos") || !args.headless || args.open_console;
    let mut loopback_console_url: Option<String> = None;
    let mut wrote_session_file = false;
    if enable_loopback_console {
        let admin_token = random_hex(32);
        match admin::serve_loopback(hub.clone(), admin_token.clone()).await {
            Ok(admin_port) => {
                let url = format!("http://127.0.0.1:{admin_port}/?token={admin_token}");
                *hub.admin_url.write().unwrap() = Some(url.clone());
                loopback_console_url = Some(url.clone());
                let sess = desktop::AdminSessionFile {
                    port: admin_port,
                    token: admin_token,
                    pid: std::process::id(),
                };
                if let Err(e) = desktop::write_admin_session(&cfg_path, &sess) {
                    tracing::warn!("failed to write admin-session.json: {e}");
                } else {
                    wrote_session_file = true;
                }
                let tray_handles_open_console = cfg!(target_os = "windows") && !args.no_tray;
                if args.open_console && !tray_handles_open_console {
                    let _ = desktop::open_url_in_browser(&url);
                }
            }
            Err(e) => {
                tracing::warn!("local admin loopback console unavailable: {e}");
            }
        }
    }

    // 3) Native Windows system tray, floating WebView2 popover & balloon notifications.
    //    Interactive double-click launches automatically pop open the tray card so Windows 11
    //    users don't hunt for the icon inside the `^` overflow tray; `--headless` autostart stays silent.
    #[cfg(target_os = "windows")]
    if !args.no_tray {
        let open_popover_on_startup = args.open_console || (!args.headless && !args.terminal);
        tray_win::spawn_windows_tray(hub.clone(), open_popover_on_startup);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = args.no_tray;

    // 4) Linux native desktop notifications (`notify-send`) for pairing requests & received files
    #[cfg(target_os = "linux")]
    spawn_linux_notifier(hub.clone());

    let show_terminal_ui = if cfg!(target_os = "windows") {
        !args.headless && (args.terminal || args.no_tray)
    } else {
        !args.headless
    };
    if show_terminal_ui {
        let ip = primary_lan_ip();
        let token = hub.security.current_or_rotate_token();
        let uri = pair_uri(&ip, port, &token, &cfg.server.id, &cfg.server.name);
        let web = web_pair_url(&ip, port, &token);
        let ch = UpdateChannel::parse(&cfg.server.update_channel);
        println!(
            "\nPalm Server v{VERSION} (Protocol v{})",
            palm_protocol::PROTOCOL_VERSION
        );
        println!("  电脑名称: {} ({})", cfg.server.name, std::env::consts::OS);
        println!("  局域网地址: {ip}:{port}");
        if let Some(console_url) = &loopback_console_url {
            println!("  本地控制面板: {console_url}");
        }
        if web_assets::HAS_WEB_PWA {
            println!("  网页应急触控: {web}");
        }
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
        #[cfg(target_os = "linux")]
        println!(
            "  输入后端: {}",
            if trusted {
                "已就绪"
            } else {
                "未就绪（Wayland 请执行 `sudo usermod -aG input $USER` 后重新登录，或检查 DISPLAY）"
            }
        );
        #[cfg(target_os = "windows")]
        let _ = trusted;
        #[cfg(unix)]
        println!("  管理通道: {}", socket_path.display());
        println!("\n使用 Palm App 扫码配对（或打开 App 自动发现后在此终端按 y 确认，输入 console 打开图形控制面板）：\n");
        print_terminal_qr(&uri);
        println!("  {uri}");
        println!(
            "  常用指令: console 图形面板 | y/n 审批配对 | send <文件> | qr/web 二维码 | status | devices | pause | update | help\n"
        );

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

    // 5) Live input permission watcher (pushes updates instantly when granted)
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

    // 6) Live audio/media/volume/mute watcher (active only while a client is connected; 0% idle CPU)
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
                            hub_media.refresh_media_async().await;
                        }
                    }
                }
            }
        });
    }

    // 6b) Network interface watcher: refreshes mDNS & admin IP list automatically when Wi-Fi
    //     connects after login autostart, switches networks, or resumes from sleep.
    {
        let hub_net = hub.clone();
        let mut shutdown_rx = hub.shutdown_tx.subscribe();
        tokio::spawn(async move {
            let mut last_ips: Vec<String> = crate::network::enumerate_lan_ips()
                .into_iter()
                .map(|x| x.ip)
                .collect();
            let mut interval = tokio::time::interval(Duration::from_secs(10));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            // Skip immediate first tick (already initialized at startup).
            interval.tick().await;
            loop {
                tokio::select! {
                    _ = shutdown_rx.recv() => break,
                    _ = interval.tick() => {
                        let cur_ips = tokio::task::spawn_blocking(|| {
                            crate::network::enumerate_lan_ips()
                                .into_iter()
                                .map(|x| x.ip)
                                .collect::<Vec<String>>()
                        })
                        .await
                        .unwrap_or_default();
                        if cur_ips != last_ips {
                            tracing::info!(old = ?last_ips, new = ?cur_ips, "LAN interfaces changed; refreshing mDNS");
                            last_ips = cur_ips;
                            let (id, name) = {
                                let cfg = hub_net.cfg.read().unwrap();
                                (cfg.server.id.clone(), cfg.server.name.clone())
                            };
                            if let Ok(mut mdns) = hub_net.mdns.lock()
                                && let Some(handle) = mdns.as_mut()
                                && let Err(e) = handle.update(&id, &name, hub_net.port, hub_net.os)
                            {
                                tracing::warn!("failed to refresh mDNS after network change: {e}");
                            }
                            hub_net.notify_admin();
                        }
                    }
                }
            }
        });
    }

    // 7) OS signal handler -> graceful shutdown
    {
        let shutdown_tx = hub.shutdown_tx.clone();
        tokio::spawn(async move {
            wait_shutdown_signal().await;
            let _ = shutdown_tx.send(());
        });
    }

    // 8) Public LAN HTTP/WS accept loop with TCP_NODELAY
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

    // Cleanly release inputs and remove socket/session files on exit.
    let _ = hub.backend.lock().await.release_all();
    #[cfg(unix)]
    let _ = std::fs::remove_file(&socket_path);
    if wrote_session_file {
        desktop::remove_admin_session(&cfg_path);
    }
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

#[cfg(target_os = "linux")]
fn spawn_linux_notifier(hub: Arc<Hub>) {
    tokio::spawn(async move {
        let mut admin_rx = hub.admin_tx.subscribe();
        let mut shutdown_rx = hub.shutdown_tx.subscribe();
        let mut seen_pairs: HashSet<String> = HashSet::new();
        let mut seen_incoming: HashSet<String> = hub
            .files
            .snapshot_admin()
            .into_iter()
            .filter(|t| t.direction == "incoming")
            .map(|t| t.id)
            .collect();

        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => break,
                res = admin_rx.recv() => {
                    if matches!(res, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                        break;
                    }
                    let pending = hub.security.list_pending();
                    let active_ids: HashSet<String> =
                        pending.iter().map(|p| p.request_id.clone()).collect();
                    seen_pairs.retain(|id| active_ids.contains(id));
                    for p in pending {
                        if seen_pairs.insert(p.request_id.clone()) {
                            let code = if p.code.len() == 6 {
                                format!("{} {}", &p.code[..3], &p.code[3..])
                            } else {
                                p.code.clone()
                            };
                            desktop::send_desktop_notification(
                                &format!("Palm 配对请求：{}", p.device_name),
                                &format!("验证码：{code}。请在控制面板或终端输入 y 允许连接。"),
                            );
                        }
                    }
                    for tf in hub.files.snapshot_admin() {
                        if tf.direction == "incoming" && seen_incoming.insert(tf.id.clone()) {
                            desktop::send_desktop_notification(
                                "Palm 收到手机发来的文件",
                                &format!("{}（来自 {}）已保存到下载目录", tf.name, tf.device_name),
                            );
                        }
                    }
                }
            }
        }
    });
}

/// Interactive terminal helper for standalone Windows / Linux / CLI runs.
fn spawn_terminal_pair_helper(hub: Arc<Hub>) {
    let hub_watch = hub.clone();
    tokio::spawn(async move {
        let mut admin_rx = hub_watch.admin_tx.subscribe();
        let mut shutdown_rx = hub_watch.shutdown_tx.subscribe();
        let mut announced: HashSet<String> = HashSet::new();
        let mut announced_files: HashSet<String> = hub_watch
            .files
            .snapshot_admin()
            .into_iter()
            .filter(|t| t.direction == "incoming")
            .map(|t| t.id)
            .collect();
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
                    for tf in hub_watch.files.snapshot_admin() {
                        if tf.direction == "incoming" && announced_files.insert(tf.id.clone()) {
                            println!(
                                "\n📥 收到来自「{}」的文件: {} ({})\n   保存位置: {}\n",
                                tf.device_name,
                                tf.name,
                                crate::files::format_bytes_human(tf.size),
                                tf.path
                            );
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
                let raw = line.trim();
                if raw.is_empty() {
                    continue;
                }
                // Preserve original case in arguments (critical for case-sensitive Linux file paths!).
                let (verb_raw, arg_raw) = match raw.find(char::is_whitespace) {
                    Some(idx) => (&raw[..idx], raw[idx..].trim()),
                    None => (raw, ""),
                };
                let verb = verb_raw.to_ascii_lowercase();
                let arg_lower = arg_raw.to_ascii_lowercase();

                match verb.as_str() {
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
                    "console" | "ui" | "open" => {
                        if let Some(url) = hub.admin_url.read().unwrap().clone() {
                            match desktop::open_url_in_browser(&url) {
                                Ok(()) => println!("🌐 已在浏览器打开本地控制面板: {url}"),
                                Err(e) => println!("无法自动打开浏览器 ({e})，请手动访问:\n  {url}"),
                            }
                        } else {
                            println!("当前未启用本地控制面板。");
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
                        println!("\n新的 App 配对二维码（{ip}:{}）：\n", hub.port);
                        print_terminal_qr(&uri);
                        println!("  {uri}\n");
                        hub.notify_admin();
                    }
                    "web" | "pwa" => {
                        let token = hub.security.current_or_rotate_token();
                        let ip = primary_lan_ip();
                        let url = web_pair_url(&ip, hub.port, &token);
                        println!("\n零安装 Web PWA 应急触控二维码（{ip}:{}）：\n", hub.port);
                        print_terminal_qr(&url);
                        println!("  {url}\n");
                    }
                    "status" => {
                        let hub_s = hub.clone();
                        rt_handle.spawn(async move {
                            let snap = hub_s.snapshot(None).await;
                            println!("\nPalm v{} ({}) — {}", snap.version, snap.os, snap.server_name);
                            println!(
                                "  状态: {} | 暂停: {} | 剪贴板: {} | 已配对: {} 台",
                                if snap.trusted { "正常" } else { "缺少权限" },
                                if snap.paused { "是" } else { "否" },
                                if snap.clipboard_enabled { "开" } else { "关" },
                                snap.devices.len()
                            );
                            if let Some(a) = snap.active {
                                println!("  当前连接: {} ({}) {}ms", a.device_name, a.platform, a.rtt_ms);
                            } else {
                                println!("  当前连接: 无");
                            }
                            println!("  保存目录: {}\n", snap.download_dir);
                        });
                    }
                    "devices" => {
                        let hub_d = hub.clone();
                        rt_handle.spawn(async move {
                            let snap = hub_d.snapshot(None).await;
                            if snap.devices.is_empty() {
                                println!("暂无已配对设备。");
                            } else {
                                println!("\n已配对设备（输入 `revoke <序号>` 可吊销）：");
                                for (i, d) in snap.devices.iter().enumerate() {
                                    println!(
                                        "  [{}] {} ({}) id={} {}",
                                        i + 1,
                                        d.name,
                                        d.platform,
                                        d.device_id,
                                        if d.connected { "[在线]" } else { "" }
                                    );
                                }
                                println!();
                            }
                        });
                    }
                    "revoke" => {
                        if arg_raw.is_empty() {
                            println!("用法: revoke <序号或device_id>（先输入 devices 查看列表）");
                        } else {
                            let target = arg_raw.to_string();
                            let hub_r = hub.clone();
                            rt_handle.spawn(async move {
                                let dev_id = {
                                    let cfg = hub_r.cfg.read().unwrap();
                                    if let Ok(idx) = target.parse::<usize>() {
                                        idx.checked_sub(1)
                                            .and_then(|i| cfg.devices.get(i))
                                            .map(|d| d.device_id.clone())
                                    } else {
                                        cfg.devices
                                            .iter()
                                            .find(|d| d.device_id == target)
                                            .map(|d| d.device_id.clone())
                                    }
                                };
                                let Some(dev_id) = dev_id else {
                                    println!("未找到对应设备「{target}」。");
                                    return;
                                };
                                let removed = {
                                    let mut cfg = hub_r.cfg.write().unwrap();
                                    hub_r.security.revoke_device(&mut cfg, &dev_id)
                                };
                                if removed {
                                    hub_r.kick_active(Some(&dev_id), "revoked").await;
                                    hub_r.notify_admin();
                                    println!("✅ 已吊销设备 {dev_id} 并断开其连接。");
                                }
                            });
                        }
                    }
                    "disconnect" => {
                        let hub_k = hub.clone();
                        rt_handle.spawn(async move {
                            if hub_k.kick_active(None, "disconnected").await {
                                println!("✅ 已断开当前手机连接。");
                            } else {
                                println!("当前没有已连接的手机。");
                            }
                        });
                    }
                    "pause" | "resume" => {
                        let paused = verb == "pause";
                        hub.paused.store(paused, Ordering::Relaxed);
                        if paused {
                            let hub_p = hub.clone();
                            rt_handle.spawn(async move {
                                let _ = hub_p.backend.lock().await.release_all();
                            });
                        }
                        hub.broadcast_host_status();
                        println!("{}", if paused { "⏸️  已暂停接收手机输入。" } else { "▶️  已恢复接收手机输入。" });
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
                                Ok(res) => {
                                    println!("{}\n", format_terminal_report(&res));
                                    if matches!(res, UpdateCheckResult::UpdateAvailable { .. })
                                        && !cfg!(target_os = "macos")
                                    {
                                        println!("   输入 `upgrade` 可直接自动下载并替换重启。\n");
                                    }
                                }
                                Err(e) => println!("❌ 检查更新失败: {e}\n"),
                            }
                        });
                    }
                    "upgrade" => {
                        let hub_u = hub.clone();
                        rt_handle.spawn(async move {
                            let (ch, src) = {
                                let cfg = hub_u.cfg.read().unwrap();
                                (
                                    UpdateChannel::parse(&cfg.server.update_channel),
                                    cfg.server.update_source.clone(),
                                )
                            };
                            println!("正在检查并下载更新（渠道：{}）...", ch.label_zh());
                            match check_for_updates(VERSION, ch, &src).await {
                                Ok(UpdateCheckResult::UpdateAvailable { info, .. }) => {
                                    match download_and_apply_update(info, VERSION).await {
                                        Ok(msg) => {
                                            println!("✅ {msg}");
                                            let _ = hub_u.shutdown_tx.send(());
                                        }
                                        Err(e) => println!("❌ 自动更新失败: {e}"),
                                    }
                                }
                                Ok(res) => println!("{}", format_terminal_report(&res)),
                                Err(e) => println!("❌ 检查更新失败: {e}"),
                            }
                        });
                    }
                    "channel" => {
                        if arg_lower.is_empty() {
                            let ch = {
                                let cfg = hub.cfg.read().unwrap();
                                UpdateChannel::parse(&cfg.server.update_channel)
                            };
                            println!(
                                "当前更新渠道: {} ({})  用法: channel stable | channel beta",
                                ch.label_zh(),
                                ch.as_str()
                            );
                        } else if matches!(arg_lower.as_str(), "stable" | "beta" | "preview") {
                            let next = UpdateChannel::parse(&arg_lower);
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
                            println!("未知渠道「{arg_raw}」，可选: stable（稳定版）或 beta（预览版）");
                        }
                    }
                    "autostart" => match arg_lower.as_str() {
                        "on" | "true" | "1" => match desktop::set_autostart(true) {
                            Ok(()) => {
                                hub.notify_admin();
                                println!("✅ 已开启开机自动启动。");
                            }
                            Err(e) => println!("❌ {e}"),
                        },
                        "off" | "false" | "0" => match desktop::set_autostart(false) {
                            Ok(()) => {
                                hub.notify_admin();
                                println!("✅ 已关闭开机自动启动。");
                            }
                            Err(e) => println!("❌ {e}"),
                        },
                        _ => println!(
                            "当前开机自启: {}  用法: autostart on | autostart off",
                            if desktop::is_autostart_enabled() { "已开启" } else { "未开启" }
                        ),
                    },
                    "share" => match arg_lower.as_str() {
                        "on" | "install" => match desktop::install_share_entry() {
                            Ok(msg) => {
                                hub.notify_admin();
                                println!("✅ {msg}");
                            }
                            Err(e) => println!("❌ {e}"),
                        },
                        "off" | "uninstall" => match desktop::uninstall_share_entry() {
                            Ok(()) => {
                                hub.notify_admin();
                                println!("✅ 已移除文件管理器右键共享入口。");
                            }
                            Err(e) => println!("❌ {e}"),
                        },
                        _ => println!(
                            "右键共享入口: {}  用法: share on | share off",
                            if desktop::is_share_entry_installed() { "已注册" } else { "未注册" }
                        ),
                    },
                    "send" => {
                        let cleaned = crate::files::parse_cli_file_path(arg_raw);
                        if cleaned.is_empty() {
                            println!("用法: send <文件路径>（可直接把文件拖入终端窗口）");
                        } else {
                            match hub.offer_file_to_client(std::path::Path::new(&cleaned)) {
                                Ok(offer) => {
                                    println!(
                                        "📤 已推送文件到手机: {} ({})",
                                        offer.name,
                                        crate::files::format_bytes_human(offer.size)
                                    );
                                    if !hub.has_active.load(Ordering::Relaxed) {
                                        println!("   提示：手机连接后可在「文件互传」面板中直接下载此文件。");
                                    }
                                }
                                Err(e) => println!("❌ 发送文件失败: {e}"),
                            }
                        }
                    }
                    "quit" | "exit" => {
                        let _ = hub.shutdown_tx.send(());
                        break;
                    }
                    _ => {
                        println!(
                            "可用指令:\n  \
                             console / ui      在浏览器打开本地图形控制面板\n  \
                             y / n             允许或拒绝待确认的手机配对请求\n  \
                             qr / web          打印 App 配对二维码或 Web PWA 应急触控二维码\n  \
                             send <文件路径>   推送文件给手机（支持直接拖入路径）\n  \
                             status / devices  查看运行状态或已配对设备\n  \
                             revoke <序号>     吊销设备并立即断开\n  \
                             disconnect        断开当前连接的手机\n  \
                             pause / resume    暂停或恢复接收手机输入\n  \
                             autostart on|off  开关开机自动启动\n  \
                             share on|off      注册或移除文件管理器右键发送入口\n  \
                             update / upgrade  检查更新 / 自动下载替换并重启\n  \
                             channel stable|beta 切换更新渠道\n  \
                             quit              退出服务"
                        );
                    }
                }
            }
        });
}

async fn send_files_to_running_daemon(
    cfg_path: &std::path::Path,
    #[cfg(unix)] socket_path: &std::path::Path,
    files: &[PathBuf],
) -> anyhow::Result<()> {
    let mut abs_paths = Vec::with_capacity(files.len());
    for p in files {
        let abs = std::fs::canonicalize(p)
            .map_err(|e| anyhow::anyhow!("无法访问文件 {}: {e}", p.display()))?;
        let norm = desktop::normalize_local_path(&abs);
        abs_paths.push(norm.display().to_string());
    }
    let body = serde_json::to_vec(&serde_json::json!({ "paths": abs_paths }))?;

    #[cfg(unix)]
    if socket_path.exists() {
        if let Ok(ok) = post_files_via_uds(socket_path, &body).await {
            if ok {
                println!("📤 已推送 {} 个文件到手机", abs_paths.len());
                return Ok(());
            }
        }
    }

    if let Some(sess) = desktop::read_admin_session(cfg_path) {
        post_files_via_loopback(sess.port, &sess.token, &body).await?;
        println!("📤 已推送 {} 个文件到手机", abs_paths.len());
        return Ok(());
    }

    anyhow::bail!("未检测到运行中的 Palm 服务（请先启动 Palm）")
}

#[cfg(unix)]
async fn post_files_via_uds(socket_path: &std::path::Path, body: &[u8]) -> anyhow::Result<bool> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let req = format!(
        "POST /admin/files/send HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = tokio::net::UnixStream::connect(socket_path).await?;
    stream.write_all(req.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    parse_admin_http_response(&raw)?;
    Ok(true)
}

async fn post_files_via_loopback(port: u16, token: &str, body: &[u8]) -> anyhow::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let req = format!(
        "POST /admin/files/send HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|_| anyhow::anyhow!("未检测到运行中的 Palm 服务（请先启动 Palm）"))?;
    stream.write_all(req.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    parse_admin_http_response(&raw)
}

fn parse_admin_http_response(raw: &[u8]) -> anyhow::Result<()> {
    let text = String::from_utf8_lossy(raw);
    let status_line = text.lines().next().unwrap_or("");
    let body_part = text.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
    if !status_line.contains(" 200 ") {
        let msg = serde_json::from_str::<serde_json::Value>(body_part)
            .ok()
            .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_owned))
            .unwrap_or_else(|| status_line.to_string());
        anyhow::bail!("{msg}");
    }
    Ok(())
}
