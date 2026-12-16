//! Central runtime state (`Hub`) coordinating WS sessions, input backend, mDNS, and admin SSE.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use palm_input::InputBackend;
use palm_protocol::{HostPrefs, MediaState, ServerMessage};
use serde::Serialize;
use tokio::sync::{broadcast, mpsc, oneshot};

#[derive(Debug, Clone, Copy)]
pub enum UdpEvent {
    Move { dx: f64, dy: f64, is_burst: bool },
    Stop,
}

pub struct UdpSession {
    pub conn_id: u64,
    pub token: u64,
    pub initialized: bool,
    pub last_seq: u32,
    pub last_x_q4: i32,
    pub last_y_q4: i32,
    pub tx: mpsc::UnboundedSender<UdpEvent>,
}

pub struct ActiveClaim {
    pub kick_rx: oneshot::Receiver<&'static str>,
    pub rtt_ms: Arc<AtomicU32>,
    pub udp_token: u64,
    pub udp_rx: mpsc::UnboundedReceiver<UdpEvent>,
    pub file_token: String,
}

pub struct FileAuthSession {
    pub conn_id: u64,
    pub token: String,
    pub device_name: String,
}

use crate::config::{random_hex, unix_now_secs, Config};
use crate::files::{resolve_download_dir, FileOfferView, FileStore, TransferRecordView};
use crate::network::{
    enumerate_lan_ips, pair_uri, primary_lan_ip, web_pair_url, LanInterface, MdnsHandle,
};
use crate::security::{ct_eq, PendingPairView, Security};

pub struct ActiveSession {
    pub conn_id: u64,
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub connected_at: u64,
    pub rtt_ms: Arc<AtomicU32>,
    pub kick_tx: Option<oneshot::Sender<&'static str>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActiveSessionView {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub connected_at: u64,
    pub rtt_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PairedDeviceView {
    pub device_id: String,
    pub name: String,
    pub platform: String,
    pub added_at: u64,
    pub last_seen_at: u64,
    pub connected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdminSnapshot {
    pub version: &'static str,
    pub protocol: u8,
    pub os: &'static str,
    pub server_id: String,
    pub server_name: String,
    pub port: u16,
    pub trusted: bool,
    pub paused: bool,
    pub clipboard_enabled: bool,
    pub download_dir: String,
    pub update_channel: String,
    pub auto_check_updates: bool,
    pub update_source: String,
    pub autostart: bool,
    pub share_installed: bool,
    pub has_web_pwa: bool,
    pub update_in_progress: bool,
    pub prefs: HostPrefs,
    pub lan_ips: Vec<LanInterface>,
    pub pair_uri: String,
    pub web_url: String,
    pub active: Option<ActiveSessionView>,
    pub pending_pairs: Vec<PendingPairView>,
    pub devices: Vec<PairedDeviceView>,
    pub transfers: Vec<TransferRecordView>,
}

pub struct Hub {
    pub version: &'static str,
    pub os: &'static str,
    pub port: u16,
    pub cfg_path: PathBuf,
    pub cfg: RwLock<Config>,
    pub security: Security,
    pub backend: tokio::sync::Mutex<Box<dyn InputBackend>>,
    pub mdns: Mutex<Option<MdnsHandle>>,
    pub active: tokio::sync::Mutex<Option<ActiveSession>>,
    /// Active authenticated UDP pointer channel (zero HoL blocking on Wi-Fi).
    pub udp: Mutex<Option<UdpSession>>,
    /// Active authenticated HTTP file transfer session token (cleared on disconnect/revoke).
    pub file_auth: RwLock<Option<FileAuthSession>>,
    /// Bidirectional LAN file transfer registry (recent incoming + offered outgoing files).
    pub files: FileStore,
    /// Bound UDP port (0 if UDP unavailable / disabled in tests).
    pub udp_port: AtomicU16,
    pub has_active: AtomicBool,
    pub trusted: AtomicBool,
    pub paused: AtomicBool,
    pub update_busy: AtomicBool,
    /// Number of active native modal dialogs (e.g. file/folder pickers) suppressing tray popover auto-hide.
    pub dialog_active: AtomicUsize,
    pub conn_seq: AtomicU64,
    /// Authenticated local loopback console URL (`http://127.0.0.1:<port>/?token=...`) when active.
    pub admin_url: RwLock<Option<String>>,
    /// Monotonic baseline + temporary pointer-motion suppression deadline (ms since `started_at`)
    /// used right after `display_sleep` so residual finger jitter never immediately re-wakes monitors.
    pub started_at: Instant,
    pub pointer_suppress_until_ms: AtomicU64,
    pub media: RwLock<MediaState>,
    /// Notifies local admin SSE subscribers whenever state changes.
    pub admin_tx: broadcast::Sender<()>,
    /// Pushes live `HostStatus` frames to the active WS client.
    pub host_status_tx: broadcast::Sender<ServerMessage>,
    /// Pushes live `MediaState` frames to the active WS client when playback/volume/mute changes.
    pub media_tx: broadcast::Sender<MediaState>,
    /// Pushes live `FileOffer` / `FileRemoved` frames to the active WS client.
    pub file_tx: broadcast::Sender<ServerMessage>,
    /// Signals graceful process shutdown from admin IPC.
    pub shutdown_tx: broadcast::Sender<()>,
}

impl Hub {
    pub fn new(
        cfg: Config,
        cfg_path: PathBuf,
        port: u16,
        backend: Box<dyn InputBackend>,
        mdns: Option<MdnsHandle>,
    ) -> Arc<Self> {
        let trusted = backend.trusted();
        let (admin_tx, _) = broadcast::channel(64);
        let (host_status_tx, _) = broadcast::channel(32);
        let (media_tx, _) = broadcast::channel(32);
        let (file_tx, _) = broadcast::channel(32);
        let (shutdown_tx, _) = broadcast::channel(4);
        let security = Security::new(cfg_path.clone());
        security.rotate_token();

        Arc::new(Self {
            version: env!("CARGO_PKG_VERSION"),
            os: current_os(),
            port,
            cfg_path,
            cfg: RwLock::new(cfg),
            security,
            backend: tokio::sync::Mutex::new(backend),
            mdns: Mutex::new(mdns),
            active: tokio::sync::Mutex::new(None),
            udp: Mutex::new(None),
            file_auth: RwLock::new(None),
            files: FileStore::new(),
            udp_port: AtomicU16::new(0),
            has_active: AtomicBool::new(false),
            trusted: AtomicBool::new(trusted),
            paused: AtomicBool::new(false),
            update_busy: AtomicBool::new(false),
            dialog_active: AtomicUsize::new(0),
            conn_seq: AtomicU64::new(1),
            admin_url: RwLock::new(None),
            started_at: Instant::now(),
            pointer_suppress_until_ms: AtomicU64::new(0),
            media: RwLock::new(palm_input::query_media_state()),
            admin_tx,
            host_status_tx,
            media_tx,
            file_tx,
            shutdown_tx,
        })
    }

    /// Temporarily suppresses pointer/scroll injection (e.g., right after `display_sleep`)
    /// so finger-lift jitter does not immediately re-wake a sleeping monitor.
    pub fn suppress_pointer_for(&self, duration: Duration) {
        let now_ms = self.started_at.elapsed().as_millis() as u64;
        let until = now_ms.saturating_add(duration.as_millis() as u64).max(1);
        self.pointer_suppress_until_ms.store(until, Ordering::Relaxed);
    }

    pub fn clear_pointer_suppress(&self) {
        self.pointer_suppress_until_ms.store(0, Ordering::Relaxed);
    }

    pub fn is_pointer_suppressed(&self) -> bool {
        let until = self.pointer_suppress_until_ms.load(Ordering::Relaxed);
        if until == 0 {
            return false;
        }
        let now_ms = self.started_at.elapsed().as_millis() as u64;
        if now_ms < until {
            true
        } else {
            self.pointer_suppress_until_ms.store(0, Ordering::Relaxed);
            false
        }
    }

    /// Re-queries host audio playback / volume / mute state and broadcasts if changed.
    pub fn refresh_media(&self) -> MediaState {
        self.apply_media_state(palm_input::query_media_state())
    }

    /// Non-blocking media refresh safe for async periodic loops (runs external Linux probes off-thread).
    pub async fn refresh_media_async(self: &Arc<Self>) -> MediaState {
        let next = tokio::task::spawn_blocking(palm_input::query_media_state)
            .await
            .unwrap_or_default();
        self.apply_media_state(next)
    }

    fn apply_media_state(&self, next: MediaState) -> MediaState {
        let changed = {
            let mut guard = self.media.write().unwrap();
            if *guard != next {
                *guard = next.clone();
                true
            } else {
                false
            }
        };
        if changed {
            let _ = self.media_tx.send(next.clone());
        }
        next
    }

    pub fn next_conn_id(&self) -> u64 {
        self.conn_seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn notify_admin(&self) {
        let _ = self.admin_tx.send(());
    }

    pub fn broadcast_host_status(&self) {
        let cfg = self.cfg.read().unwrap().clone();
        let msg = ServerMessage::HostStatus {
            trusted: self.trusted.load(Ordering::Relaxed),
            paused: self.paused.load(Ordering::Relaxed),
            server_name: cfg.server.name,
            clipboard_enabled: cfg.server.clipboard_enabled,
            prefs: cfg.prefs,
        };
        let _ = self.host_status_tx.send(msg);
        self.notify_admin();
    }

    /// Claim active control session.
    /// - If the SAME `device_id` already holds control (e.g. phone woke from sleep / fast reconnect),
    ///   gracefully kick the stale socket and immediately hand over control (zero 15s `busy` lockout!).
    /// - If a DIFFERENT device holds control, reject with `Err(current_name)`.
    pub async fn claim_active(
        &self,
        conn_id: u64,
        device_id: String,
        device_name: String,
        platform: String,
    ) -> Result<ActiveClaim, String> {
        let mut guard = self.active.lock().await;
        if let Some(existing) = guard.as_mut() {
            if existing.device_id == device_id {
                if let Some(tx) = existing.kick_tx.take() {
                    let _ = tx.send("replaced");
                }
                tracing::info!(
                    old_conn = existing.conn_id,
                    new_conn = conn_id,
                    %device_id,
                    "same device seamlessly replaced previous active session"
                );
            } else {
                return Err(existing.device_name.clone());
            }
        }
        let (kick_tx, kick_rx) = oneshot::channel();
        let (udp_tx, udp_rx) = mpsc::unbounded_channel();
        let mut udp_token: u64 = rand::random();
        if udp_token == 0 {
            udp_token = 1;
        }
        let file_token = random_hex(32);
        let rtt_ms = Arc::new(AtomicU32::new(0));
        *guard = Some(ActiveSession {
            conn_id,
            device_id,
            device_name: device_name.clone(),
            platform,
            connected_at: unix_now_secs(),
            rtt_ms: Arc::clone(&rtt_ms),
            kick_tx: Some(kick_tx),
        });
        {
            let mut u = self.udp.lock().unwrap();
            *u = Some(UdpSession {
                conn_id,
                token: udp_token,
                initialized: false,
                last_seq: 0,
                last_x_q4: 0,
                last_y_q4: 0,
                tx: udp_tx,
            });
        }
        {
            let mut fa = self.file_auth.write().unwrap();
            *fa = Some(FileAuthSession {
                conn_id,
                token: file_token.clone(),
                device_name,
            });
        }
        drop(guard);
        self.has_active.store(true, Ordering::Relaxed);
        self.notify_admin();
        Ok(ActiveClaim {
            kick_rx,
            rtt_ms,
            udp_token,
            udp_rx,
            file_token,
        })
    }

    pub async fn release_active(&self, conn_id: u64) {
        let released = {
            let mut guard = self.active.lock().await;
            if guard.as_ref().map(|s| s.conn_id) == Some(conn_id) {
                *guard = None;
                self.has_active.store(false, Ordering::Relaxed);
                true
            } else {
                false
            }
        };
        if released {
            {
                let mut u = self.udp.lock().unwrap();
                if u.as_ref().map(|s| s.conn_id) == Some(conn_id) {
                    *u = None;
                }
            }
            {
                let mut fa = self.file_auth.write().unwrap();
                if fa.as_ref().map(|s| s.conn_id) == Some(conn_id) {
                    *fa = None;
                }
            }
            let _ = self.backend.lock().await.release_all();
            self.notify_admin();
        }
    }

    /// Kick active session (if matching optional `only_device_id`, or any active session if `None`).
    pub async fn kick_active(&self, only_device_id: Option<&str>, reason: &'static str) -> bool {
        let kicked = {
            let mut guard = self.active.lock().await;
            let matches = match (&*guard, only_device_id) {
                (Some(s), Some(target)) => s.device_id == target,
                (Some(_), None) => true,
                (None, _) => false,
            };
            if matches {
                if let Some(mut s) = guard.take() {
                    self.has_active.store(false, Ordering::Relaxed);
                    if let Some(tx) = s.kick_tx.take() {
                        let _ = tx.send(reason);
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            }
        };
        if kicked {
            *self.udp.lock().unwrap() = None;
            *self.file_auth.write().unwrap() = None;
            let _ = self.backend.lock().await.release_all();
            self.notify_admin();
        }
        kicked
    }

    /// Constant-time check for the per-session HTTP file transfer bearer token.
    pub fn verify_file_token(&self, token: &str) -> Option<String> {
        let guard = self.file_auth.read().unwrap();
        let sess = guard.as_ref()?;
        if ct_eq(sess.token.as_bytes(), token.as_bytes()) {
            Some(sess.device_name.clone())
        } else {
            None
        }
    }

    /// Register a local host file to send to the connected client and push a live `FileOffer` over WS.
    pub fn offer_file_to_client(&self, path: &std::path::Path) -> anyhow::Result<FileOfferView> {
        let target_device = self
            .file_auth
            .read()
            .unwrap()
            .as_ref()
            .map(|s| s.device_name.clone());
        let offer = self.files.register_outgoing(path, target_device.as_deref())?;
        let _ = self.file_tx.send(ServerMessage::FileOffer {
            id: offer.id.clone(),
            name: offer.name.clone(),
            size: offer.size,
            mime: offer.mime.clone(),
            created_at: offer.created_at,
        });
        self.notify_admin();
        Ok(offer)
    }

    pub fn remove_transfer(&self, id: &str) -> bool {
        if let Some(was_offer) = self.files.remove_entry(id) {
            if was_offer {
                let _ = self
                    .file_tx
                    .send(ServerMessage::FileRemoved { id: id.to_string() });
            }
            self.notify_admin();
            true
        } else {
            false
        }
    }

    pub fn clear_completed_transfers(&self) {
        let removed_offers = self.files.clear_completed();
        for id in removed_offers {
            let _ = self.file_tx.send(ServerMessage::FileRemoved { id });
        }
        self.notify_admin();
    }

    pub async fn snapshot(&self, override_ip: Option<&str>) -> AdminSnapshot {
        let cfg = self.cfg.read().unwrap().clone();
        let lan_ips = enumerate_lan_ips();
        let ip = override_ip
            .map(str::to_owned)
            .or_else(|| lan_ips.first().map(|x| x.ip.clone()))
            .unwrap_or_else(primary_lan_ip);
        let token = self.security.current_or_rotate_token();
        let uri = pair_uri(&ip, self.port, &token, &cfg.server.id, &cfg.server.name);
        let web_url = web_pair_url(&ip, self.port, &token);

        let active_guard = self.active.lock().await;
        let active_dev_id = active_guard.as_ref().map(|a| a.device_id.clone());
        let active = active_guard.as_ref().map(|a| ActiveSessionView {
            device_id: a.device_id.clone(),
            device_name: a.device_name.clone(),
            platform: a.platform.clone(),
            connected_at: a.connected_at,
            rtt_ms: a.rtt_ms.load(Ordering::Relaxed),
        });
        drop(active_guard);

        let devices = cfg
            .devices
            .iter()
            .map(|d| PairedDeviceView {
                device_id: d.device_id.clone(),
                name: d.name.clone(),
                platform: d.platform.clone(),
                added_at: d.added_at,
                last_seen_at: d.last_seen_at,
                connected: active_dev_id.as_deref() == Some(d.device_id.as_str()),
            })
            .collect();

        let download_dir = resolve_download_dir(&cfg.server.download_dir)
            .display()
            .to_string();

        AdminSnapshot {
            version: self.version,
            protocol: palm_protocol::PROTOCOL_VERSION,
            os: self.os,
            server_id: cfg.server.id,
            server_name: cfg.server.name,
            port: self.port,
            trusted: self.trusted.load(Ordering::Relaxed),
            paused: self.paused.load(Ordering::Relaxed),
            clipboard_enabled: cfg.server.clipboard_enabled,
            download_dir,
            update_channel: cfg.server.update_channel,
            auto_check_updates: cfg.server.auto_check_updates,
            update_source: cfg.server.update_source,
            autostart: crate::desktop::is_autostart_enabled(),
            share_installed: crate::desktop::is_share_entry_installed(),
            has_web_pwa: crate::web_assets::HAS_WEB_PWA,
            update_in_progress: self.update_busy.load(Ordering::Relaxed),
            prefs: cfg.prefs,
            lan_ips,
            pair_uri: uri,
            web_url,
            active,
            pending_pairs: self.security.list_pending(),
            devices,
            transfers: self.files.snapshot_admin(),
        }
    }
}

fn current_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        "linux" => "linux",
        _ => "unknown",
    }
}
