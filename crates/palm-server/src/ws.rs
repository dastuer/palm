//! WebSocket v2 session state machine:
//! - Strict phase isolation: unauthenticated clients can ONLY send Hello / Pair* / Ping
//! - Zero double-scaling: binary Q4 deltas go straight to backend with sub-pixel precision
//! - Seamless same-device takeover & instant kick on host revoke/disconnect
//! - Guaranteed `backend.release_all()` on disconnect

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::Response;
use futures_util::{Sink, SinkExt, StreamExt};
use palm_input::parse_key;
use palm_protocol::{
    from_q4, ClientMessage, GestureDir, MediaAction, ModifierState, PointerEvent, ServerMessage,
    PROTOCOL_VERSION,
};
use tokio::sync::{mpsc, oneshot};

use crate::hub::{Hub, UdpEvent};
use crate::security::{
    sanitize_name, PairDecision, HEARTBEAT_TIMEOUT, MAX_FRAME_LEN, MAX_UNAUTH_FRAME_LEN,
    PENDING_PAIR_TIMEOUT, RATE_LIMIT_EVENTS_PER_SEC,
};

const PACER_TICK: Duration = Duration::from_millis(8); // 120Hz micro-smoother & blackout coasting tick
const PACER_IMMEDIATE_MIN_GAP: Duration = Duration::from_millis(5);
const PACER_BURST_MIN_PX: f64 = 16.0;
/// Suppress residual finger jitter briefly right after `display_sleep` so monitors stay dark.
const DISPLAY_SLEEP_POINTER_COOLDOWN: Duration = Duration::from_millis(900);
const PACER_MIN_SLICE_CAP_PX: f64 = 32.0;
const COAST_TRIGGER_DELAY: Duration = Duration::from_millis(18);
const COAST_MIN_SPEED_PX_PER_SEC: f64 = 350.0;
const COAST_MAX_STEPS: u8 = 9; // ~72ms max bounded coast across a Mac AWDL off-channel blackout
const COAST_MAX_DISTANCE_PX: f64 = 48.0;

#[inline]
fn deduct_coasted_axis(d: f64, coasted: &mut f64) -> f64 {
    if d * *coasted > 0.0 {
        let absorb = d.abs().min(coasted.abs());
        *coasted -= absorb.copysign(*coasted);
        if coasted.abs() < 1e-4 {
            *coasted = 0.0;
        }
        d - absorb.copysign(d)
    } else if d.abs() > 0.1 {
        // Direction reversed: forgive residual coast instead of snapping backward.
        *coasted = 0.0;
        d
    } else {
        d
    }
}

/// Zero-lag burst-only pacer with bounded velocity-damped blackout coasting:
/// - Steady single frames (`!had_backlog && !is_burst && gap >= 5ms`): 100% immediate, 0ms added lag.
/// - Wi-Fi recovery bursts (`had_backlog || is_burst`): smoothly drained at 120Hz with bounded per-frame
///   steps (`<= 28px`) so accumulated frames never teleport the cursor in 1 jump.
/// - Brief Wi-Fi off-channel blackouts (e.g. macOS AWDL 85ms hop every 440ms): during steady high-speed
///   sweeps (`>= 350 px/s`, `>= 3` consistent frames), gently coasts with rapid exponential decay so the
///   cursor stays visually fluid; recovered packets deduct the exact coasted distance (0 drift, 0 snap-back).
/// - Finger lift (`stop_motion`) cancels coasting immediately (~4ms via `UDP_STOP`) with 0 snap-back.
struct MovePacer {
    rem_x: f64,
    rem_y: f64,
    vx: f64,
    vy: f64,
    recent_speed: f64,
    steady_frames: u8,
    coasted_x: f64,
    coasted_y: f64,
    coast_vx: f64,
    coast_vy: f64,
    coast_steps: u8,
    last_real_rx: Option<Instant>,
    last_post: Option<Instant>,
    next_tick: Option<tokio::time::Instant>,
}

impl MovePacer {
    fn new() -> Self {
        Self {
            rem_x: 0.0,
            rem_y: 0.0,
            vx: 0.0,
            vy: 0.0,
            recent_speed: 0.0,
            steady_frames: 0,
            coasted_x: 0.0,
            coasted_y: 0.0,
            coast_vx: 0.0,
            coast_vy: 0.0,
            coast_steps: 0,
            last_real_rx: None,
            last_post: None,
            next_tick: None,
        }
    }

    fn has_pending(&self) -> bool {
        self.rem_x.abs() > 1e-4 || self.rem_y.abs() > 1e-4
    }

    fn arm_coast_watch(&mut self) {
        if self.steady_frames >= 3 && self.vx.hypot(self.vy) >= COAST_MIN_SPEED_PX_PER_SEC {
            self.next_tick = Some(tokio::time::Instant::now() + COAST_TRIGGER_DELAY);
        } else {
            self.next_tick = None;
        }
    }

    fn push(&mut self, dx: f64, dy: f64, is_burst: bool) -> Option<(f64, f64)> {
        self.push_at(dx, dy, is_burst, Instant::now())
    }

    fn push_at(&mut self, dx: f64, dy: f64, is_burst: bool, now: Instant) -> Option<(f64, f64)> {
        let rx_gap = self.last_real_rx.map(|t| now.duration_since(t));
        self.last_real_rx = Some(now);
        self.coast_steps = 0;

        // Deduct any advance already coasted during a blackout (same-sign only -> 0 snap-back).
        let net_dx = deduct_coasted_axis(dx, &mut self.coasted_x);
        let net_dy = deduct_coasted_axis(dy, &mut self.coasted_y);

        // Update steady velocity ONLY from clean single-frame arrivals (never from <4ms burst dumps).
        if !is_burst {
            if let Some(gap) = rx_gap {
                if gap >= Duration::from_millis(4) && gap <= Duration::from_millis(26) {
                    let dt = gap.as_secs_f64();
                    let inst_vx = dx / dt;
                    let inst_vy = dy / dt;
                    let prev_spd = self.vx.hypot(self.vy);
                    let cur_spd = inst_vx.hypot(inst_vy);
                    let same_dir = prev_spd > 50.0
                        && cur_spd > 50.0
                        && (self.vx * inst_vx + self.vy * inst_vy) / (prev_spd * cur_spd) > 0.75;
                    if same_dir {
                        self.steady_frames = self.steady_frames.saturating_add(1).min(10);
                        self.vx = self.vx * 0.45 + inst_vx * 0.55;
                        self.vy = self.vy * 0.45 + inst_vy * 0.55;
                    } else {
                        self.steady_frames = 1;
                        self.vx = inst_vx;
                        self.vy = inst_vy;
                    }
                    self.recent_speed = self.vx.hypot(self.vy);
                } else if gap > Duration::from_millis(26) {
                    // Returned from blackout or started a new stroke: rebuild steady confidence cleanly.
                    self.steady_frames = 0;
                    self.vx = 0.0;
                    self.vy = 0.0;
                }
            }
        } else {
            self.steady_frames = 0;
            self.vx = 0.0;
            self.vy = 0.0;
        }

        let had_backlog = self.has_pending();
        self.rem_x += net_dx;
        self.rem_y += net_dy;

        if !self.has_pending() {
            // Entire frame was absorbed by already-coasted advance; don't leave a stale coast timer.
            self.arm_coast_watch();
            return None;
        }

        let can_emit_now = self
            .last_post
            .map(|t| now.duration_since(t) >= PACER_IMMEDIATE_MIN_GAP)
            .unwrap_or(true);

        if can_emit_now {
            let mag = self.rem_x.hypot(self.rem_y);
            if !had_backlog && (!is_burst || mag <= PACER_BURST_MIN_PX) {
                // Normal frame (even a big intentional flick!): 100% immediate, 0ms added latency!
                let out = (self.rem_x, self.rem_y);
                self.rem_x = 0.0;
                self.rem_y = 0.0;
                self.last_post = Some(now);
                self.arm_coast_watch();
                return Some(out);
            }
            // Genuine Wi-Fi burst or queued backlog: NEVER dump all at once — glide smoothly at 120Hz,
            // scaling slice size with recent finger speed so fast flicks NEVER rubber-band.
            let step = self.take_slice(0.55);
            self.last_post = Some(now);
            if self.has_pending() {
                self.next_tick = Some(tokio::time::Instant::now() + PACER_TICK);
            } else {
                self.arm_coast_watch();
            }
            return Some(step);
        }

        // Arrived <5ms after last post (back-to-back burst): schedule next 8ms tick if not already soon.
        let elapsed = self
            .last_post
            .map(|t| now.duration_since(t))
            .unwrap_or(Duration::ZERO);
        let wait = PACER_TICK
            .saturating_sub(elapsed)
            .max(Duration::from_millis(2));
        let soon = tokio::time::Instant::now() + wait;
        if self.next_tick.map(|t| t > soon).unwrap_or(true) {
            self.next_tick = Some(soon);
        }
        None
    }

    fn tick(&mut self) -> Option<(f64, f64)> {
        self.tick_at(Instant::now())
    }

    fn tick_at(&mut self, now: Instant) -> Option<(f64, f64)> {
        // 1) Drain queued Wi-Fi burst backlog first.
        if self.has_pending() {
            let step = self.take_slice(0.58);
            self.last_post = Some(now);
            if self.has_pending() {
                self.next_tick = Some(tokio::time::Instant::now() + PACER_TICK);
            } else {
                self.arm_coast_watch();
            }
            return Some(step);
        }

        // 2) Bounded velocity-damped blackout coasting during steady high-speed sweeps.
        if self.steady_frames < 3 || self.coast_steps >= COAST_MAX_STEPS {
            self.next_tick = None;
            return None;
        }
        if self.coast_steps == 0 {
            self.coast_vx = self.vx * 0.72;
            self.coast_vy = self.vy * 0.72;
        } else {
            self.coast_vx *= 0.80;
            self.coast_vy *= 0.80;
        }
        let spd = self.coast_vx.hypot(self.coast_vy);
        if spd < 110.0 {
            self.steady_frames = 0;
            self.next_tick = None;
            return None;
        }
        let dt = PACER_TICK.as_secs_f64();
        let sx = self.coast_vx * dt;
        let sy = self.coast_vy * dt;
        if (self.coasted_x + sx).hypot(self.coasted_y + sy) > COAST_MAX_DISTANCE_PX {
            self.next_tick = None;
            return None;
        }
        self.coasted_x += sx;
        self.coasted_y += sy;
        self.coast_steps += 1;
        self.last_post = Some(now);
        self.next_tick = if self.coast_steps < COAST_MAX_STEPS {
            Some(tokio::time::Instant::now() + PACER_TICK)
        } else {
            None
        };
        Some((sx, sy))
    }

    fn take_slice(&mut self, alpha: f64) -> (f64, f64) {
        let mag = self.rem_x.hypot(self.rem_y);
        if mag <= 4.0 {
            let out = (self.rem_x, self.rem_y);
            self.rem_x = 0.0;
            self.rem_y = 0.0;
            out
        } else {
            let speed_cap = (self.recent_speed * 0.016).max(PACER_MIN_SLICE_CAP_PX);
            let frac = alpha.min(speed_cap / mag).max(0.25);
            let sx = self.rem_x * frac;
            let sy = self.rem_y * frac;
            self.rem_x -= sx;
            self.rem_y -= sy;
            (sx, sy)
        }
    }

    /// Called on `UDP_STOP` (finger lifted): immediately halts blackout coasting with 0 snap-back,
    /// and flushes any residual burst backlog immediately so fast flicks stop crisply on finger lift.
    fn stop_motion(&mut self) -> Option<(f64, f64)> {
        self.vx = 0.0;
        self.vy = 0.0;
        self.recent_speed = 0.0;
        self.coast_vx = 0.0;
        self.coast_vy = 0.0;
        self.steady_frames = 0;
        self.coast_steps = 0;
        self.coasted_x = 0.0;
        self.coasted_y = 0.0;
        self.next_tick = None;
        if !self.has_pending() {
            return None;
        }
        let out = (self.rem_x, self.rem_y);
        self.rem_x = 0.0;
        self.rem_y = 0.0;
        self.last_post = Some(Instant::now());
        Some(out)
    }

    fn drain_all(&mut self) -> Option<(f64, f64)> {
        self.stop_motion()
    }

    fn clear(&mut self) {
        self.rem_x = 0.0;
        self.rem_y = 0.0;
        let _ = self.stop_motion();
    }
}

struct RateLimiter {
    window_start: Instant,
    count: u32,
}

impl RateLimiter {
    fn new() -> Self {
        Self {
            window_start: Instant::now(),
            count: 0,
        }
    }

    fn allow(&mut self) -> bool {
        if self.window_start.elapsed() >= Duration::from_secs(1) {
            self.window_start = Instant::now();
            self.count = 0;
        }
        self.count += 1;
        self.count <= RATE_LIMIT_EVENTS_PER_SEC
    }
}

struct PeerInfo {
    device_id: String,
    device_name: String,
    platform: String,
}

enum Stage {
    AwaitingHello(Instant),
    PendingPair {
        peer: PeerInfo,
        since: Instant,
        pending_req_id: Option<String>,
        decision_rx: Option<oneshot::Receiver<PairDecision>>,
    },
    Active {
        rtt_ms: Arc<AtomicU32>,
        kick_rx: oneshot::Receiver<&'static str>,
        udp_rx: mpsc::UnboundedReceiver<UdpEvent>,
    },
}

pub async fn ws_upgrade(ws: WebSocketUpgrade, State(hub): State<Arc<Hub>>) -> Response {
    let conn_id = hub.next_conn_id();
    ws.max_message_size(MAX_FRAME_LEN)
        .on_upgrade(move |socket| run_session(socket, hub, conn_id))
}

async fn send_msg(tx: &mut (impl Sink<Message> + Unpin), msg: &ServerMessage) {
    if let Ok(json) = serde_json::to_string(msg) {
        let _ = tx.send(Message::Text(json.into())).await;
    }
}

pub async fn run_session(socket: WebSocket, hub: Arc<Hub>, conn_id: u64) {
    let (mut tx, mut rx) = socket.split();
    let mut stage = Stage::AwaitingHello(Instant::now());
    let mut rate = RateLimiter::new();
    let mut last_activity = Instant::now();
    let mut untrusted_warned = false;
    let mut pacer = MovePacer::new();
    let mut host_status_rx = hub.host_status_tx.subscribe();
    let mut media_rx = hub.media_tx.subscribe();
    let mut file_rx = hub.file_tx.subscribe();
    let mut watchdog = tokio::time::interval(Duration::from_secs(1));
    watchdog.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    tracing::info!(conn = conn_id, "ws connected");

    let mut close_error: Option<ServerMessage> = None;

    enum StageSignal {
        Kicked(Result<&'static str, oneshot::error::RecvError>),
        PairDecision(Result<PairDecision, oneshot::error::RecvError>),
        Udp(UdpEvent),
    }

    let reason = loop {
        // Combine mutually-exclusive PendingPair / Active channel waits into one mutable borrow.
        let stage_signal = async {
            match &mut stage {
                Stage::Active { kick_rx, udp_rx, .. } => {
                    tokio::select! {
                        biased;
                        kick = &mut *kick_rx => StageSignal::Kicked(kick),
                        ev = udp_rx.recv() => match ev {
                            Some(u) => StageSignal::Udp(u),
                            None => std::future::pending().await,
                        },
                    }
                }
                Stage::PendingPair {
                    decision_rx: Some(rx),
                    ..
                } => StageSignal::PairDecision(rx.await),
                _ => std::future::pending().await,
            }
        };

        tokio::select! {
            biased;

            // 1) Host revoked/disconnected/replaced, UDP fast-path move/stop, OR Mac user clicked Allow/Reject.
            sig = stage_signal => {
                match sig {
                    StageSignal::Udp(UdpEvent::Move { dx, dy, is_burst }) => {
                        last_activity = Instant::now();
                        if !hub.paused.load(Ordering::Relaxed)
                            && hub.trusted.load(Ordering::Relaxed)
                            && !hub.is_pointer_suppressed()
                        {
                            if let Some((mx, my)) = pacer.push(dx, dy, is_burst) {
                                if let Err(e) = hub.backend.lock().await.move_rel(mx, my) {
                                    tracing::warn!("udp pointer move failed: {e}");
                                }
                            }
                        } else {
                            pacer.clear();
                        }
                    }
                    StageSignal::Udp(UdpEvent::Stop) => {
                        last_activity = Instant::now();
                        if !hub.paused.load(Ordering::Relaxed)
                            && hub.trusted.load(Ordering::Relaxed)
                            && !hub.is_pointer_suppressed()
                        {
                            if let Some((mx, my)) = pacer.stop_motion() {
                                if let Err(e) = hub.backend.lock().await.move_rel(mx, my) {
                                    tracing::warn!("udp stop flush failed: {e}");
                                }
                            }
                        } else {
                            pacer.clear();
                        }
                    }
                    StageSignal::Kicked(kick) => {
                        let code = kick.unwrap_or("disconnected");
                        let msg = match code {
                            "revoked" => "此设备已被电脑端移除配对",
                            "replaced" => "同一设备建立了新连接",
                            _ => "电脑端已断开连接",
                        };
                        close_error = Some(ServerMessage::Error {
                            code: code.into(),
                            message: msg.into(),
                        });
                        break format!("kicked: {code}");
                    }
                    StageSignal::PairDecision(decision) => {
                        if let Stage::PendingPair { peer, pending_req_id, decision_rx, .. } = &mut stage {
                            *decision_rx = None;
                            *pending_req_id = None;
                            let peer_clone = PeerInfo {
                                device_id: peer.device_id.clone(),
                                device_name: peer.device_name.clone(),
                                platform: peer.platform.clone(),
                            };
                            match decision {
                                Ok(PairDecision::Approved { cred }) => {
                                    if let Some(close) = promote_to_active(&hub, &mut tx, &mut stage, conn_id, peer_clone, cred, &mut close_error).await {
                                        break close;
                                    }
                                }
                                Ok(PairDecision::Rejected(code)) => {
                                    let message = match code {
                                        "rejected_by_host" => "电脑端拒绝了配对请求",
                                        "expired" => "配对请求已过期，请重试",
                                        _ => "配对失败",
                                    };
                                    send_msg(&mut tx, &ServerMessage::PairErr {
                                        code: code.into(),
                                        message: message.into(),
                                        retry_after_secs: None,
                                    }).await;
                                }
                                Err(_) => {}
                            }
                            hub.notify_admin();
                        }
                    }
                }
            }

            // 2) 120Hz micro-smoother tick for pacing Wi-Fi TCP burst pointer deltas.
            _ = async {
                match pacer.next_tick {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => {
                if matches!(stage, Stage::Active { .. })
                    && !hub.paused.load(Ordering::Relaxed)
                    && hub.trusted.load(Ordering::Relaxed)
                    && !hub.is_pointer_suppressed()
                {
                    if let Some((mx, my)) = pacer.tick() {
                        if let Err(e) = hub.backend.lock().await.move_rel(mx, my) {
                            tracing::warn!("paced pointer inject failed: {e}");
                        }
                    }
                } else {
                    pacer.clear();
                }
            }

            // 3) Live HostStatus push (Accessibility granted, paused toggled, prefs updated).
            status_ev = host_status_rx.recv() => {
                if let Ok(msg) = status_ev {
                    if matches!(stage, Stage::Active { .. } | Stage::PendingPair { .. }) {
                        if let ServerMessage::HostStatus { trusted: true, .. } = &msg {
                            untrusted_warned = false;
                        }
                        send_msg(&mut tx, &msg).await;
                    }
                }
            }

            // 3b) Live MediaStatus push (authenticated Active sessions only).
            media_ev = media_rx.recv() => {
                if let Ok(media) = media_ev {
                    if matches!(stage, Stage::Active { .. }) {
                        send_msg(&mut tx, &ServerMessage::from(media)).await;
                    }
                }
            }

            // 3c) Live FileOffer / FileRemoved push (authenticated Active sessions only).
            file_ev = file_rx.recv() => {
                if let Ok(msg) = file_ev {
                    if matches!(stage, Stage::Active { .. }) {
                        send_msg(&mut tx, &msg).await;
                    }
                }
            }

            // 4) Incoming WebSocket message.
            incoming = rx.next() => {
                let Some(incoming) = incoming else {
                    break "client closed".into();
                };
                last_activity = Instant::now();
                match incoming {
                    Ok(Message::Binary(bytes)) => {
                        if bytes.len() > MAX_FRAME_LEN {
                            break "frame too large".into();
                        }
                        if !rate.allow() {
                            close_error = Some(ServerMessage::Error {
                                code: "rate_limited".into(),
                                message: "请求过于频繁".into(),
                            });
                            break "rate limited".into();
                        }
                        if !matches!(stage, Stage::Active { .. }) {
                            continue;
                        }
                        if hub.paused.load(Ordering::Relaxed) {
                            pacer.clear();
                            continue;
                        }
                        match PointerEvent::decode(&bytes) {
                            Ok(ev) => {
                                handle_pointer(&hub, ev, &mut pacer, &mut untrusted_warned, &mut tx).await;
                            }
                            Err(e) => tracing::debug!(conn = conn_id, "bad binary frame: {e}"),
                        }
                    }
                    Ok(Message::Text(text)) => {
                        let max_len = if matches!(stage, Stage::Active { .. }) {
                            MAX_FRAME_LEN
                        } else {
                            MAX_UNAUTH_FRAME_LEN
                        };
                        if text.len() > max_len {
                            break "frame too large".into();
                        }
                        if !rate.allow() {
                            close_error = Some(ServerMessage::Error {
                                code: "rate_limited".into(),
                                message: "请求过于频繁".into(),
                            });
                            break "rate limited".into();
                        }
                        let msg: ClientMessage = match serde_json::from_str(&text) {
                            Ok(m) => m,
                            Err(e) => {
                                send_msg(&mut tx, &ServerMessage::Error {
                                    code: "bad_json".into(),
                                    message: e.to_string(),
                                }).await;
                                continue;
                            }
                        };
                        if let Some(close) = handle_control(
                            &hub,
                            &mut tx,
                            &mut stage,
                            conn_id,
                            &mut untrusted_warned,
                            msg,
                            &mut close_error,
                        ).await {
                            break close;
                        }
                    }
                    Ok(Message::Ping(p)) => {
                        let _ = tx.send(Message::Pong(p)).await;
                    }
                    Ok(Message::Close(_)) => break "client close frame".into(),
                    Ok(_) => {}
                    Err(e) => break format!("ws error: {e}"),
                }
            }

            // 5) Watchdog timeouts.
            _ = watchdog.tick() => {
                match &stage {
                    Stage::AwaitingHello(since) if since.elapsed() > Duration::from_secs(10) => {
                        break "hello timeout".into();
                    }
                    Stage::PendingPair { since, .. } if since.elapsed() > PENDING_PAIR_TIMEOUT => {
                        close_error = Some(ServerMessage::PairErr {
                            code: "pair_timeout".into(),
                            message: "配对超时，请重试".into(),
                            retry_after_secs: None,
                        });
                        break "pending pair timeout".into();
                    }
                    Stage::Active { .. } if last_activity.elapsed() > HEARTBEAT_TIMEOUT => {
                        break "heartbeat timeout".into();
                    }
                    _ => {}
                }
            }
        }
    };

    // Clean up any pending pair request owned by this connection.
    if let Stage::PendingPair {
        pending_req_id: Some(req_id),
        ..
    } = &stage
    {
        hub.security.cancel_pair_request(req_id);
        hub.notify_admin();
    }

    if let Some(err) = close_error {
        send_msg(&mut tx, &err).await;
    }
    let _ = tx.send(Message::Close(None)).await;

    // Release active ownership + release any held mouse buttons / modifier keys!
    hub.release_active(conn_id).await;
    tracing::info!(conn = conn_id, %reason, "ws closed");
}

async fn promote_to_active(
    hub: &Arc<Hub>,
    tx: &mut (impl Sink<Message> + Unpin),
    stage: &mut Stage,
    conn_id: u64,
    peer: PeerInfo,
    cred: String,
    close_error: &mut Option<ServerMessage>,
) -> Option<String> {
    match hub
        .claim_active(
            conn_id,
            peer.device_id.clone(),
            peer.device_name.clone(),
            peer.platform.clone(),
        )
        .await
    {
        Ok(claim) => {
            let (server_id, server_name) = {
                let cfg = hub.cfg.read().unwrap();
                (cfg.server.id.clone(), cfg.server.name.clone())
            };
            let udp_port_val = hub.udp_port.load(Ordering::Relaxed);
            let (udp_port, udp_token) = if udp_port_val > 0 {
                (Some(udp_port_val), Some(format!("{:016x}", claim.udp_token)))
            } else {
                (None, None)
            };
            tracing::info!(conn = conn_id, device = %peer.device_name, ?udp_port, "session active");
            *stage = Stage::Active {
                rtt_ms: claim.rtt_ms,
                kick_rx: claim.kick_rx,
                udp_rx: claim.udp_rx,
            };
            send_msg(
                tx,
                &ServerMessage::PairOk {
                    cred,
                    server_id,
                    server_name,
                    udp_port,
                    udp_token,
                    file_token: Some(claim.file_token),
                },
            )
            .await;
            send_msg(tx, &ServerMessage::from(hub.refresh_media())).await;
            None
        }
        Err(holder) => {
            *close_error = Some(ServerMessage::Error {
                code: "busy".into(),
                message: format!("「{holder}」正在控制此电脑"),
            });
            Some("busy".into())
        }
    }
}

async fn handle_control(
    hub: &Arc<Hub>,
    tx: &mut (impl Sink<Message> + Unpin),
    stage: &mut Stage,
    conn_id: u64,
    untrusted_warned: &mut bool,
    msg: ClientMessage,
    close_error: &mut Option<ServerMessage>,
) -> Option<String> {
    // Ping is allowed in any stage after Hello (or even before).
    if let ClientMessage::Ping { ts, rtt_ms: reported } = msg {
        if let Stage::Active { rtt_ms, .. } = stage {
            if let Some(ms) = reported {
                rtt_ms.store(ms.min(9_999), Ordering::Relaxed);
            }
        }
        send_msg(tx, &ServerMessage::Pong { ts }).await;
        return None;
    }

    match msg {
        ClientMessage::Hello {
            protocol,
            device_id,
            device_name,
            platform,
            app_version,
        } => {
            if !matches!(stage, Stage::AwaitingHello(_)) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "unexpected_hello".into(),
                        message: "hello already completed".into(),
                    },
                )
                .await;
                return None;
            }
            if protocol != PROTOCOL_VERSION {
                *close_error = Some(ServerMessage::Error {
                    code: "protocol_mismatch".into(),
                    message: format!("需要 Palm 协议 v{PROTOCOL_VERSION}（客户端为 v{protocol}）"),
                });
                return Some("protocol mismatch".into());
            }
            let device_id = sanitize_name(&device_id);
            let device_name = sanitize_name(&device_name);
            let platform = sanitize_name(&platform);
            tracing::info!(conn = conn_id, %device_name, %platform, %app_version, "hello");

            let cfg = hub.cfg.read().unwrap().clone();
            let trusted = hub.backend.lock().await.trusted();
            hub.trusted.store(trusted, Ordering::Relaxed);

            *stage = Stage::PendingPair {
                peer: PeerInfo {
                    device_id,
                    device_name,
                    platform,
                },
                since: Instant::now(),
                pending_req_id: None,
                decision_rx: None,
            };

            send_msg(
                tx,
                &ServerMessage::Welcome {
                    protocol: PROTOCOL_VERSION,
                    server_id: cfg.server.id,
                    server_name: cfg.server.name,
                    os: hub.os.into(),
                    version: hub.version.into(),
                    trusted,
                    paused: hub.paused.load(Ordering::Relaxed),
                    clipboard_enabled: cfg.server.clipboard_enabled,
                    prefs: cfg.prefs,
                },
            )
            .await;
            None
        }

        // ---- Pairing messages (only valid in PendingPair) ----
        ClientMessage::PairCred { cred } => {
            let Stage::PendingPair { peer, .. } = stage else {
                return None;
            };
            let auth = {
                let mut cfg = hub.cfg.write().unwrap();
                hub.security.authenticate_cred(&mut cfg, &peer.device_id, &cred)
            };
            match auth {
                Some(dev) => {
                    let peer_clone = PeerInfo {
                        device_id: dev.device_id,
                        device_name: dev.name,
                        platform: dev.platform,
                    };
                    promote_to_active(hub, tx, stage, conn_id, peer_clone, cred, close_error).await
                }
                None => {
                    send_msg(
                        tx,
                        &ServerMessage::PairErr {
                            code: "unknown_device".into(),
                            message: "设备凭证无效或已被电脑端移除".into(),
                            retry_after_secs: None,
                        },
                    )
                    .await;
                    None
                }
            }
        }

        ClientMessage::PairToken { token } => {
            let Stage::PendingPair { peer, .. } = stage else {
                return None;
            };
            if !hub.security.consume_token(&token) {
                send_msg(
                    tx,
                    &ServerMessage::PairErr {
                        code: "bad_token".into(),
                        message: "二维码已过期或已被使用，请刷新后重扫".into(),
                        retry_after_secs: None,
                    },
                )
                .await;
                return None;
            }
            let (dev, cred) = {
                let mut cfg = hub.cfg.write().unwrap();
                hub.security.grant_device(
                    &mut cfg,
                    &peer.device_id,
                    &peer.device_name,
                    &peer.platform,
                )
            };
            // Immediately rotate QR token so the desktop displays a fresh code.
            hub.security.rotate_token();
            let peer_clone = PeerInfo {
                device_id: dev.device_id,
                device_name: dev.name,
                platform: dev.platform,
            };
            promote_to_active(hub, tx, stage, conn_id, peer_clone, cred, close_error).await
        }

        ClientMessage::PairRequest {} => {
            let Stage::PendingPair {
                peer,
                since,
                pending_req_id,
                decision_rx,
            } = stage
            else {
                return None;
            };
            if let Some(secs) = hub.security.check_lockout(&peer.device_id) {
                send_msg(
                    tx,
                    &ServerMessage::PairErr {
                        code: "locked_out".into(),
                        message: format!("尝试次数过多，请 {secs} 秒后再试"),
                        retry_after_secs: Some(secs),
                    },
                )
                .await;
                return None;
            }
            if let Some(old_id) = pending_req_id.take() {
                hub.security.cancel_pair_request(&old_id);
            }
            let (view, rx) = hub.security.create_pair_request(
                peer.device_id.clone(),
                peer.device_name.clone(),
                peer.platform.clone(),
            );
            *since = Instant::now();
            *pending_req_id = Some(view.request_id.clone());
            *decision_rx = Some(rx);
            hub.notify_admin();
            send_msg(
                tx,
                &ServerMessage::PairPending {
                    request_id: view.request_id,
                    code: view.code,
                    expires_in: view.expires_in_secs,
                },
            )
            .await;
            None
        }

        ClientMessage::PairCode { code } => {
            let Stage::PendingPair {
                peer,
                pending_req_id,
                decision_rx,
                ..
            } = stage
            else {
                return None;
            };
            if let Some(secs) = hub.security.check_lockout(&peer.device_id) {
                send_msg(
                    tx,
                    &ServerMessage::PairErr {
                        code: "locked_out".into(),
                        message: format!("尝试次数过多，请 {secs} 秒后再试"),
                        retry_after_secs: Some(secs),
                    },
                )
                .await;
                return None;
            }
            let Some(req_id) = pending_req_id.clone() else {
                send_msg(
                    tx,
                    &ServerMessage::PairErr {
                        code: "no_request".into(),
                        message: "请先发起配对请求".into(),
                        retry_after_secs: None,
                    },
                )
                .await;
                return None;
            };
            let res = {
                let mut cfg = hub.cfg.write().unwrap();
                hub.security.verify_request_code(&mut cfg, &req_id, &code)
            };
            match res {
                Ok((dev, cred)) => {
                    *pending_req_id = None;
                    *decision_rx = None;
                    hub.notify_admin();
                    let peer_clone = PeerInfo {
                        device_id: dev.device_id,
                        device_name: dev.name,
                        platform: dev.platform,
                    };
                    promote_to_active(hub, tx, stage, conn_id, peer_clone, cred, close_error).await
                }
                Err((err_code, retry_after)) => {
                    if err_code == "locked_out" || err_code == "request_expired" {
                        *pending_req_id = None;
                        *decision_rx = None;
                        hub.notify_admin();
                    }
                    let message = match err_code {
                        "bad_code" => "配对码不正确，请重试",
                        "locked_out" => "输入错误次数过多，请 60 秒后重试",
                        _ => "配对码已过期，请重新请求",
                    };
                    send_msg(
                        tx,
                        &ServerMessage::PairErr {
                            code: err_code.into(),
                            message: message.into(),
                            retry_after_secs: retry_after,
                        },
                    )
                    .await;
                    None
                }
            }
        }

        // ---- Strict auth guard: EVERYTHING below requires Stage::Active! ----
        _ if !matches!(stage, Stage::Active { .. }) => {
            *close_error = Some(ServerMessage::Error {
                code: "not_paired".into(),
                message: "未完成配对，拒绝控制指令".into(),
            });
            Some("unauthenticated control message".into())
        }

        ClientMessage::UpdatePrefs {
            natural_scroll,
            g3_up,
            g3_down,
            g3_left,
            g3_right,
            g4_up,
            g4_down,
            g4_left,
            g4_right,
        } => {
            {
                let mut cfg = hub.cfg.write().unwrap();
                if let Some(v) = natural_scroll {
                    cfg.prefs.natural_scroll = v;
                }
                if let Some(v) = g3_up {
                    cfg.prefs.g3_up = v;
                }
                if let Some(v) = g3_down {
                    cfg.prefs.g3_down = v;
                }
                if let Some(v) = g3_left {
                    cfg.prefs.g3_left = v;
                }
                if let Some(v) = g3_right {
                    cfg.prefs.g3_right = v;
                }
                if let Some(v) = g4_up {
                    cfg.prefs.g4_up = v;
                }
                if let Some(v) = g4_down {
                    cfg.prefs.g4_down = v;
                }
                if let Some(v) = g4_left {
                    cfg.prefs.g4_left = v;
                }
                if let Some(v) = g4_right {
                    cfg.prefs.g4_right = v;
                }
                if let Err(e) = cfg.save(&hub.cfg_path) {
                    tracing::warn!("save prefs failed: {e}");
                }
            }
            hub.broadcast_host_status();
            None
        }

        ClientMessage::ClipboardGet {} => {
            if !hub.cfg.read().unwrap().server.clipboard_enabled {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "clipboard_disabled".into(),
                        message: "电脑端已关闭剪贴板同步".into(),
                    },
                )
                .await;
                return None;
            }
            let text = hub.backend.lock().await.clipboard_get();
            match text {
                Ok(t) => send_msg(tx, &ServerMessage::ClipboardData { text: t }).await,
                Err(e) => {
                    send_msg(
                        tx,
                        &ServerMessage::Error {
                            code: "clipboard_error".into(),
                            message: e.to_string(),
                        },
                    )
                    .await
                }
            }
            None
        }

        ClientMessage::ClipboardSet { text, paste } => {
            if !hub.cfg.read().unwrap().server.clipboard_enabled {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "clipboard_disabled".into(),
                        message: "电脑端已关闭剪贴板同步".into(),
                    },
                )
                .await;
                return None;
            }
            if paste && hub.paused.load(Ordering::Relaxed) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "paused".into(),
                        message: "电脑端已暂停接收控制".into(),
                    },
                )
                .await;
                return None;
            }
            if let Err(e) = hub.backend.lock().await.clipboard_set(&text) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "clipboard_error".into(),
                        message: e.to_string(),
                    },
                )
                .await;
                return None;
            }
            if paste {
                tokio::time::sleep(Duration::from_millis(35)).await;
                inject(hub, |b| b.paste(), untrusted_warned, tx).await;
                send_msg(
                    tx,
                    &ServerMessage::ActionAck {
                        action: "clipboard_paste".into(),
                        message: "已粘贴到电脑".into(),
                    },
                )
                .await;
            }
            None
        }

        ClientMessage::ClipboardSetImage {
            mime,
            data_b64,
            paste,
        } => {
            if !hub.cfg.read().unwrap().server.clipboard_enabled {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "clipboard_disabled".into(),
                        message: "电脑端已关闭剪贴板同步".into(),
                    },
                )
                .await;
                return None;
            }
            if paste && hub.paused.load(Ordering::Relaxed) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "paused".into(),
                        message: "电脑端已暂停接收控制".into(),
                    },
                )
                .await;
                return None;
            }
            let bytes = match palm_input::decode_base64_bounded(
                &data_b64,
                palm_input::MAX_IMAGE_CLIPBOARD_BYTES,
            ) {
                Ok(b) => b,
                Err(e) => {
                    send_msg(
                        tx,
                        &ServerMessage::Error {
                            code: "bad_image".into(),
                            message: format!("图片解码失败: {e}"),
                        },
                    )
                    .await;
                    return None;
                }
            };
            if let Err(e) = hub.backend.lock().await.clipboard_set_image(&mime, &bytes) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "clipboard_error".into(),
                        message: e.to_string(),
                    },
                )
                .await;
                return None;
            }
            if paste {
                tokio::time::sleep(Duration::from_millis(50)).await;
                inject(hub, |b| b.paste(), untrusted_warned, tx).await;
                send_msg(
                    tx,
                    &ServerMessage::ActionAck {
                        action: "clipboard_image_paste".into(),
                        message: "图片已粘贴到电脑".into(),
                    },
                )
                .await;
            } else {
                send_msg(
                    tx,
                    &ServerMessage::ActionAck {
                        action: "clipboard_image".into(),
                        message: "图片已写入电脑剪贴板".into(),
                    },
                )
                .await;
            }
            None
        }

        ClientMessage::FileAck { id, status } => {
            if hub.files.mark_offer_status(&id, &status) {
                hub.notify_admin();
            }
            None
        }

        // ---- Active input messages (respect host pause toggle) ----
        other if hub.paused.load(Ordering::Relaxed) => {
            let _ = other;
            send_msg(
                tx,
                &ServerMessage::Error {
                    code: "paused".into(),
                    message: "电脑端已暂停接收控制".into(),
                },
            )
            .await;
            None
        }

        ClientMessage::OpenUrl { url } => {
            let safe = match palm_input::validate_http_url(&url) {
                Ok(u) => u,
                Err(e) => {
                    send_msg(
                        tx,
                        &ServerMessage::Error {
                            code: "bad_url".into(),
                            message: format!("链接格式不受支持: {e}"),
                        },
                    )
                    .await;
                    return None;
                }
            };
            if let Err(e) = hub.backend.lock().await.open_url(&safe) {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "open_url_failed".into(),
                        message: e.to_string(),
                    },
                )
                .await;
                return None;
            }
            send_msg(
                tx,
                &ServerMessage::ActionAck {
                    action: "open_url".into(),
                    message: "已在电脑浏览器打开链接".into(),
                },
            )
            .await;
            None
        }

        ClientMessage::Modifiers {
            cmd,
            alt,
            ctrl,
            shift,
        } => {
            inject(
                hub,
                |b| b.set_modifiers(ModifierState { cmd, alt, ctrl, shift }),
                untrusted_warned,
                tx,
            )
            .await;
            None
        }

        ClientMessage::Key { key, down } => {
            match parse_key(&key) {
                Some(k) => inject(hub, |b| b.key(k, down), untrusted_warned, tx).await,
                None => {
                    send_msg(
                        tx,
                        &ServerMessage::Error {
                            code: "bad_key".into(),
                            message: format!("未知按键: {key}"),
                        },
                    )
                    .await
                }
            }
            None
        }

        ClientMessage::KeyTap { key } => {
            match parse_key(&key) {
                Some(k) => inject(hub, |b| b.key_tap(k), untrusted_warned, tx).await,
                None => {
                    send_msg(
                        tx,
                        &ServerMessage::Error {
                            code: "bad_key".into(),
                            message: format!("未知按键: {key}"),
                        },
                    )
                    .await
                }
            }
            None
        }

        ClientMessage::KeyCombo { keys } => {
            let parsed: Vec<_> = keys.iter().filter_map(|k| parse_key(k)).collect();
            if parsed.len() != keys.len() || parsed.is_empty() || keys.len() > 5 {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "bad_combo".into(),
                        message: "组合键无效".into(),
                    },
                )
                .await;
                return None;
            }
            inject(hub, |b| b.key_combo(&parsed), untrusted_warned, tx).await;
            None
        }

        ClientMessage::Text { text } => {
            if text.chars().count() > 2000 {
                send_msg(
                    tx,
                    &ServerMessage::Error {
                        code: "text_too_long".into(),
                        message: "单次输入过长（上限 2000 字）".into(),
                    },
                )
                .await;
                return None;
            }
            inject(hub, |b| b.text(&text), untrusted_warned, tx).await;
            None
        }

        ClientMessage::Backspace { count } => {
            let n = count.clamp(1, 100);
            inject(
                hub,
                |b| {
                    for _ in 0..n {
                        b.key_tap(palm_input::Key::Backspace)?;
                    }
                    Ok(())
                },
                untrusted_warned,
                tx,
            )
            .await;
            None
        }

        ClientMessage::Media { action } => {
            match action {
                MediaAction::DisplaySleep => {
                    hub.suppress_pointer_for(DISPLAY_SLEEP_POINTER_COOLDOWN);
                    match hub.backend.lock().await.media(action) {
                        Ok(()) => {
                            send_msg(
                                tx,
                                &ServerMessage::ActionAck {
                                    action: "display_sleep".into(),
                                    message: "已关闭电脑显示器".into(),
                                },
                            )
                            .await;
                        }
                        Err(e) => {
                            hub.clear_pointer_suppress();
                            send_msg(
                                tx,
                                &ServerMessage::Error {
                                    code: "display_power_failed".into(),
                                    message: format!("关闭显示器失败: {e}"),
                                },
                            )
                            .await;
                        }
                    }
                    return None;
                }
                MediaAction::DisplayWake => {
                    hub.clear_pointer_suppress();
                    match hub.backend.lock().await.media(action) {
                        Ok(()) => {
                            send_msg(
                                tx,
                                &ServerMessage::ActionAck {
                                    action: "display_wake".into(),
                                    message: "已唤醒电脑显示器".into(),
                                },
                            )
                            .await;
                        }
                        Err(e) => {
                            send_msg(
                                tx,
                                &ServerMessage::Error {
                                    code: "display_power_failed".into(),
                                    message: format!("唤醒显示器失败: {e}"),
                                },
                            )
                            .await;
                        }
                    }
                    return None;
                }
                _ => {}
            }
            inject(hub, |b| b.media(action), untrusted_warned, tx).await;
            // Proactively probe media state at ~70ms / 250ms / 700ms / 1400ms so play/pause,
            // track skip, volume, and mute changes reflect near-instantly on the remote.
            let hub_clone = hub.clone();
            tokio::spawn(async move {
                for delay_ms in [70u64, 180, 450, 700] {
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    if !hub_clone.has_active.load(Ordering::Relaxed) {
                        break;
                    }
                    hub_clone.refresh_media();
                }
            });
            None
        }

        ClientMessage::Ping { .. } => unreachable!(),
    }
}

async fn handle_pointer(
    hub: &Arc<Hub>,
    ev: PointerEvent,
    pacer: &mut MovePacer,
    untrusted_warned: &mut bool,
    tx: &mut (impl Sink<Message> + Unpin),
) {
    // Fast atomic trust check so 120Hz pointer frames never block or silently drop without notifying client.
    if !hub.trusted.load(Ordering::Relaxed) {
        pacer.clear();
        if !*untrusted_warned {
            *untrusted_warned = true;
            send_msg(
                tx,
                &ServerMessage::Error {
                    code: "no_accessibility".into(),
                    message: "电脑端缺少辅助功能权限，请先授权".into(),
                },
            )
            .await;
        }
        return;
    }

    if let PointerEvent::Move { dx_q4, dy_q4 } = ev {
        if hub.is_pointer_suppressed() {
            pacer.clear();
            return;
        }
        if let Some((mx, my)) = pacer.push(from_q4(dx_q4), from_q4(dy_q4), false) {
            if let Err(e) = hub.backend.lock().await.move_rel(mx, my) {
                tracing::warn!("pointer move failed: {e}");
            }
        }
        return;
    }

    if matches!(ev, PointerEvent::Scroll { .. }) && hub.is_pointer_suppressed() {
        pacer.clear();
        return;
    }

    // Flush any pending paced motion BEFORE clicks, scrolls, pinches, or gestures so targets align 100%.
    if !hub.is_pointer_suppressed() {
        if let Some((mx, my)) = pacer.drain_all() {
            let _ = hub.backend.lock().await.move_rel(mx, my);
        }
    } else {
        pacer.clear();
    }

    let res = match ev {
        PointerEvent::Move { .. } => unreachable!(),
        PointerEvent::Scroll {
            phase,
            dx_q4,
            dy_q4,
        } => {
            let natural = hub.cfg.read().unwrap().prefs.natural_scroll;
            hub.backend
                .lock()
                .await
                .scroll(phase, from_q4(dx_q4), from_q4(dy_q4), natural)
        }
        PointerEvent::Button { btn, action, count } => {
            hub.backend.lock().await.button(btn, action, count)
        }
        PointerEvent::Pinch {
            phase,
            delta_permille,
        } => hub.backend.lock().await.pinch(phase, delta_permille),
        PointerEvent::Gesture { fingers, dir } => {
            let action = {
                let prefs = &hub.cfg.read().unwrap().prefs;
                match fingers {
                    3 => match dir {
                        GestureDir::Up => prefs.g3_up.clone(),
                        GestureDir::Down => prefs.g3_down.clone(),
                        GestureDir::Left => prefs.g3_left.clone(),
                        GestureDir::Right => prefs.g3_right.clone(),
                    },
                    4 => match dir {
                        GestureDir::Up => prefs.g4_up.clone(),
                        GestureDir::Down => prefs.g4_down.clone(),
                        GestureDir::Left => prefs.g4_left.clone(),
                        GestureDir::Right => prefs.g4_right.clone(),
                    },
                    _ => "none".into(),
                }
            };
            if action == "display_sleep" {
                hub.suppress_pointer_for(DISPLAY_SLEEP_POINTER_COOLDOWN);
                pacer.clear();
            }
            hub.backend.lock().await.gesture(&action)
        }
    };

    if let Err(e) = res {
        tracing::warn!("pointer inject failed: {e}");
    }
}

async fn inject(
    hub: &Arc<Hub>,
    f: impl FnOnce(&mut dyn palm_input::InputBackend) -> anyhow::Result<()>,
    untrusted_warned: &mut bool,
    tx: &mut (impl Sink<Message> + Unpin),
) {
    let mut b = hub.backend.lock().await;
    if !b.trusted() {
        hub.trusted.store(false, Ordering::Relaxed);
        if !*untrusted_warned {
            *untrusted_warned = true;
            send_msg(
                tx,
                &ServerMessage::Error {
                    code: "no_accessibility".into(),
                    message: "电脑端缺少辅助功能权限，请先授权".into(),
                },
            )
            .await;
        }
        return;
    }
    if let Err(e) = f(b.as_mut()) {
        tracing::warn!("input inject failed: {e}");
    }
}

#[cfg(test)]
mod pacer_tests {
    use super::*;

    #[test]
    fn burst_backlog_is_never_dumped_in_one_jump_and_coast_has_zero_drift() {
        let mut p = MovePacer::new();
        let t0 = Instant::now();
        let mut emitted_total = 0.0;
        let mut max_step = 0.0_f64;

        // 1. Steady 100Hz sweep (5 frames of +9px = 45px total) -> 100% immediate, zero lag.
        for i in 0..5u64 {
            let out = p
                .push_at(9.0, 0.0, false, t0 + Duration::from_millis(i * 10))
                .expect("steady frame should emit immediately");
            assert!((out.0 - 9.0).abs() < 1e-6);
            emitted_total += out.0;
            max_step = max_step.max(out.0);
        }

        // 2. Simulate an 85ms Mac AWDL off-channel blackout: pacer coasts smoothly in bounded steps.
        let mut coast_sum = 0.0;
        for i in 0..8u64 {
            let t = t0 + Duration::from_millis(40 + 18 + i * 8);
            if let Some((cx, cy)) = p.tick_at(t) {
                assert!(cx > 0.0 && cy.abs() < 1e-6);
                coast_sum += cx;
                emitted_total += cx;
                max_step = max_step.max(cx);
            }
        }
        assert!(coast_sum > 10.0 && coast_sum < 45.0, "coast_sum={coast_sum}");

        // 3. Wi-Fi returns at t=+125ms delivering 8 buffered frames (+72px) within <1ms,
        //    followed by a normal +9px frame 7ms later. Must NOT dump backlog in 1 jump!
        let t_return = t0 + Duration::from_millis(125);
        for k in 0..8u64 {
            if let Some((mx, _)) = p.push_at(9.0, 0.0, false, t_return + Duration::from_micros(k * 80)) {
                assert!(mx >= 0.0, "must never snap backward");
                emitted_total += mx;
                max_step = max_step.max(mx);
            }
        }
        if let Some((mx, _)) = p.push_at(9.0, 0.0, false, t_return + Duration::from_millis(7)) {
            assert!(mx <= PACER_MIN_SLICE_CAP_PX + 0.1, "dumped backlog in 1 jump: {mx}");
            emitted_total += mx;
            max_step = max_step.max(mx);
        }

        // Drain remaining ticks until settled.
        let mut t_tick = t_return + Duration::from_millis(15);
        for _ in 0..20 {
            if !p.has_pending() {
                break;
            }
            if let Some((mx, _)) = p.tick_at(t_tick) {
                assert!(mx >= 0.0);
                emitted_total += mx;
                max_step = max_step.max(mx);
            }
            t_tick += PACER_TICK;
        }

        // Total input was 5*9 + 8*9 + 9 = 126.0px -> must match with 0 drift and bounded max step!
        assert!(
            (emitted_total - 126.0).abs() < 1e-5,
            "expected exact 126.0px total, got {emitted_total}"
        );
        assert!(max_step <= PACER_MIN_SLICE_CAP_PX + 0.1, "max_step={max_step}");
    }

    #[test]
    fn stop_motion_cancels_coasting_without_snapback() {
        let mut p = MovePacer::new();
        let t0 = Instant::now();
        for i in 0..5u64 {
            p.push_at(10.0, 0.0, false, t0 + Duration::from_millis(i * 10));
        }
        p.stop_motion();
        assert!(p.tick_at(t0 + Duration::from_millis(60)).is_none());
    }
}
