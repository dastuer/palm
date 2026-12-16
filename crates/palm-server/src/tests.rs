//! End-to-end integration tests for Palm v2 server (WS auth, pairing, seamless takeover, revoke, release_all, LAN isolation).

use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use palm_input::{InputBackend, Key};
use palm_protocol::{
    to_q4, ButtonAction, ClientMessage, MediaAction, ModifierState, MouseBtn, PointerEvent,
    ScrollPhase, ServerMessage, PROTOCOL_VERSION,
};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as TMsg;
use tower::ServiceExt;

use crate::config::{random_hex, Config};
use crate::hub::Hub;

#[derive(Default, Clone)]
struct Recorded {
    moves: Vec<(f64, f64)>,
    scrolls: Vec<(ScrollPhase, f64, f64, bool)>,
    buttons: Vec<(MouseBtn, ButtonAction, u8)>,
    gestures: Vec<String>,
    media: Vec<MediaAction>,
    releases: usize,
    pastes: usize,
    clipboard: String,
    clipboard_image: Option<(String, Vec<u8>)>,
    opened_urls: Vec<String>,
}

struct MockBackend(Arc<Mutex<Recorded>>);

impl InputBackend for MockBackend {
    fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
        self.0.lock().unwrap().moves.push((dx, dy));
        Ok(())
    }
    fn scroll(
        &mut self,
        phase: ScrollPhase,
        dx: f64,
        dy: f64,
        natural: bool,
    ) -> anyhow::Result<()> {
        self.0.lock().unwrap().scrolls.push((phase, dx, dy, natural));
        Ok(())
    }
    fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()> {
        self.0.lock().unwrap().buttons.push((btn, action, count));
        Ok(())
    }
    fn pinch(&mut self, _phase: ScrollPhase, _delta_permille: i16) -> anyhow::Result<()> {
        Ok(())
    }
    fn gesture(&mut self, action: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().gestures.push(action.to_string());
        Ok(())
    }
    fn set_modifiers(&mut self, _mods: ModifierState) -> anyhow::Result<()> {
        Ok(())
    }
    fn key(&mut self, _key: Key, _down: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn text(&mut self, _s: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn media(&mut self, action: MediaAction) -> anyhow::Result<()> {
        self.0.lock().unwrap().media.push(action);
        Ok(())
    }
    fn release_all(&mut self) -> anyhow::Result<()> {
        self.0.lock().unwrap().releases += 1;
        Ok(())
    }
    fn clipboard_get(&self) -> anyhow::Result<String> {
        Ok(self.0.lock().unwrap().clipboard.clone())
    }
    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
        self.0.lock().unwrap().clipboard = text.to_string();
        Ok(())
    }
    fn clipboard_set_image(&mut self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let canonical = palm_input::validate_image_payload(mime, bytes)?;
        self.0.lock().unwrap().clipboard_image = Some((canonical.to_string(), bytes.to_vec()));
        Ok(())
    }
    fn open_url(&self, url: &str) -> anyhow::Result<()> {
        let safe = palm_input::validate_http_url(url)?;
        self.0.lock().unwrap().opened_urls.push(safe);
        Ok(())
    }
    fn paste(&mut self) -> anyhow::Result<()> {
        self.0.lock().unwrap().pastes += 1;
        Ok(())
    }
    fn trusted(&self) -> bool {
        true
    }
}

async fn start_test_server() -> (Arc<Hub>, Arc<Mutex<Recorded>>, u16, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("palm-v2-it-{}", random_hex(4)));
    let cfg_path = dir.join("config.toml");
    let cfg = Config::load_or_create(&cfg_path).unwrap();
    let rec = Arc::new(Mutex::new(Recorded::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hub = Hub::new(cfg, cfg_path, port, Box::new(MockBackend(rec.clone())), None);
    let router = crate::http::public_router(hub.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (hub, rec, port, dir)
}

async fn recv_srv(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> ServerMessage {
    while let Some(Ok(msg)) = ws.next().await {
        if let TMsg::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
    panic!("ws closed before receiving server message");
}

async fn send_cli(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    msg: &ClientMessage,
) {
    ws.send(TMsg::Text(serde_json::to_string(msg).unwrap().into()))
        .await
        .unwrap();
}

#[tokio::test]
async fn lan_router_exposes_no_admin_endpoints() {
    let (hub, _rec, _port, dir) = start_test_server().await;
    let router = crate::http::public_router(hub);
    for forbidden in ["/admin", "/admin/status", "/api/pair/rotate", "/api/devices"] {
        let req = axum::http::Request::builder()
            .uri(forbidden)
            .body(axum::body::Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(
            resp.status(),
            axum::http::StatusCode::NOT_FOUND,
            "public LAN router must NOT expose {forbidden}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn full_v2_security_pairing_takeover_and_revoke_flow() {
    let (hub, rec, port, dir) = start_test_server().await;
    let url = format!("ws://127.0.0.1:{port}/ws");

    // 1. Unauthenticated client attempting UpdatePrefs must be rejected immediately!
    let (mut rogue, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut rogue,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "rogue".into(),
            device_name: "Rogue".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut rogue).await, ServerMessage::Welcome { .. }));
    send_cli(
        &mut rogue,
        &ClientMessage::UpdatePrefs {
            natural_scroll: Some(false),
            g3_up: None,
            g3_down: None,
            g3_left: None,
            g3_right: None,
        },
    )
    .await;
    match recv_srv(&mut rogue).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, "not_paired"),
        other => panic!("expected not_paired error, got {other:?}"),
    }

    // 2. mDNS LAN PairRequest -> Host approves via Security -> instant PairOk!
    let (mut phone1, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut phone1,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "pixel-9".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut phone1).await, ServerMessage::Welcome { .. }));
    send_cli(&mut phone1, &ClientMessage::PairRequest {}).await;
    let req_id = match recv_srv(&mut phone1).await {
        ServerMessage::PairPending { request_id, code, .. } => {
            assert_eq!(code.len(), 6);
            request_id
        }
        other => panic!("expected PairPending, got {other:?}"),
    };
    {
        let mut cfg = hub.cfg.write().unwrap();
        assert!(hub.security.approve_request(&mut cfg, &req_id).is_some());
    }
    let cred = match recv_srv(&mut phone1).await {
        ServerMessage::PairOk { cred, .. } => cred,
        other => panic!("expected PairOk after host approval, got {other:?}"),
    };
    assert!(matches!(recv_srv(&mut phone1).await, ServerMessage::MediaStatus { .. }));

    // 3. Send Q4 sub-pixel move + phased scroll + media + clipboard!
    let mv = PointerEvent::Move {
        dx_q4: to_q4(1.25),
        dy_q4: to_q4(-0.5),
    };
    phone1.send(TMsg::Binary(mv.encode().into())).await.unwrap();
    let sc = PointerEvent::Scroll {
        phase: ScrollPhase::Changed,
        dx_q4: to_q4(0.0),
        dy_q4: to_q4(3.5),
    };
    phone1.send(TMsg::Binary(sc.encode().into())).await.unwrap();
    send_cli(
        &mut phone1,
        &ClientMessage::Media {
            action: MediaAction::VolUp,
        },
    )
    .await;
    send_cli(
        &mut phone1,
        &ClientMessage::ClipboardSet {
            text: "hello-palm".into(),
            paste: false,
        },
    )
    .await;
    send_cli(&mut phone1, &ClientMessage::ClipboardGet {}).await;
    match recv_srv(&mut phone1).await {
        ServerMessage::ClipboardData { text } => assert_eq!(text, "hello-palm"),
        other => panic!("expected ClipboardData, got {other:?}"),
    }
    {
        let r = rec.lock().unwrap();
        assert_eq!(r.moves, vec![(1.25, -0.5)]);
        assert_eq!(r.scrolls, vec![(ScrollPhase::Changed, 0.0, 3.5, true)]);
        assert_eq!(r.media, vec![MediaAction::VolUp]);
    }

    // 4. SAME device reconnects quickly -> seamlessly replaces old socket (NO busy error!)
    let (mut phone1_reconn, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut phone1_reconn,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "pixel-9".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut phone1_reconn).await, ServerMessage::Welcome { .. }));
    send_cli(&mut phone1_reconn, &ClientMessage::PairCred { cred: cred.clone() }).await;
    assert!(matches!(recv_srv(&mut phone1_reconn).await, ServerMessage::PairOk { .. }));
    assert!(matches!(recv_srv(&mut phone1_reconn).await, ServerMessage::MediaStatus { .. }));
    // Old socket gets clean "replaced" error!
    match recv_srv(&mut phone1).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, "replaced"),
        other => panic!("expected replaced on old socket, got {other:?}"),
    }

    // 5. DIFFERENT device with valid QR token gets rejected with "busy" while phone1_reconn is active.
    let tok = hub.security.rotate_token();
    let (mut phone2, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut phone2,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "other-phone".into(),
            device_name: "Other Phone".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut phone2).await, ServerMessage::Welcome { .. }));
    send_cli(&mut phone2, &ClientMessage::PairToken { token: tok }).await;
    match recv_srv(&mut phone2).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, "busy"),
        other => panic!("expected busy for second controller, got {other:?}"),
    }

    // 6. Revoking pixel-9 immediately kicks phone1_reconn and calls release_all()!
    let releases_before = rec.lock().unwrap().releases;
    {
        let mut cfg = hub.cfg.write().unwrap();
        assert!(hub.security.revoke_device(&mut cfg, "pixel-9"));
    }
    assert!(hub.kick_active(Some("pixel-9"), "revoked").await);
    match recv_srv(&mut phone1_reconn).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, "revoked"),
        other => panic!("expected revoked error, got {other:?}"),
    }
    assert!(rec.lock().unwrap().releases > releases_before);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn udp_fast_path_authenticates_and_recovers_dropped_packets() {
    use std::time::Duration;
    use palm_protocol::UdpPacket;

    let (hub, rec, port, dir) = start_test_server().await;
    let udp_sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let udp_addr = udp_sock.local_addr().unwrap();
    hub.udp_port
        .store(udp_addr.port(), std::sync::atomic::Ordering::Relaxed);
    tokio::spawn(crate::udp::serve_udp(udp_sock, hub.clone()));

    let tok = hub.security.rotate_token();
    let url = format!("ws://127.0.0.1:{port}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut ws,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "udp-phone".into(),
            device_name: "UDP Phone".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Welcome { .. }));
    send_cli(&mut ws, &ClientMessage::PairToken { token: tok }).await;
    let (udp_port, udp_token) = match recv_srv(&mut ws).await {
        ServerMessage::PairOk {
            udp_port: Some(p),
            udp_token: Some(t),
            ..
        } => (p, u64::from_str_radix(&t, 16).unwrap()),
        other => panic!("expected PairOk with udp_port/udp_token, got {other:?}"),
    };
    assert_eq!(udp_port, udp_addr.port());

    let client_udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    client_udp.connect(udp_addr).await.unwrap();

    // 1. Valid UDP probe gets Pong back.
    client_udp
        .send(&UdpPacket::Ping { token: udp_token }.encode())
        .await
        .unwrap();
    let mut buf = [0u8; 32];
    let n = tokio::time::timeout(Duration::from_secs(1), client_udp.recv(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(UdpPacket::decode(&buf[..n]).unwrap(), UdpPacket::Pong { token: udp_token });

    // 2. Spoofed token is silently ignored.
    client_udp
        .send(
            &UdpPacket::Move {
                token: udp_token ^ 0xFF,
                seq: 1,
                cum_x_q4: 160,
                cum_y_q4: 0,
            }
            .encode(),
        )
        .await
        .unwrap();

    // 3. Valid seq=1 (+2.0, 0.0), simulate seq=2 DROPPED, send seq=3 cumulative (+5.5, -1.25).
    // Server must recover the exact total (+5.5, -1.25) with zero drift!
    client_udp
        .send(
            &UdpPacket::Move {
                token: udp_token,
                seq: 1,
                cum_x_q4: 32, // +2.0
                cum_y_q4: 0,
            }
            .encode(),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(12)).await;
    client_udp
        .send(
            &UdpPacket::Move {
                token: udp_token,
                seq: 3, // seq 2 dropped!
                cum_x_q4: 88,  // +5.5 cumulative (+3.5 delta)
                cum_y_q4: -20, // -1.25 cumulative
            }
            .encode(),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(25)).await;

    let moves = rec.lock().unwrap().moves.clone();
    let sum_x: f64 = moves.iter().map(|m| m.0).sum();
    let sum_y: f64 = moves.iter().map(|m| m.1).sum();
    assert!((sum_x - 5.5).abs() < 1e-6, "expected 5.5, got {sum_x} ({moves:?})");
    assert!((sum_y - (-1.25)).abs() < 1e-6, "expected -1.25, got {sum_y} ({moves:?})");

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn three_finger_gestures_middle_click_paste_image_and_open_url() {
    use palm_protocol::GestureDir;

    let (hub, rec, port, dir) = start_test_server().await;
    let tok = hub.security.rotate_token();
    let url = format!("ws://127.0.0.1:{port}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();

    send_cli(
        &mut ws,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "phone-v2".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.2.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Welcome { .. }));
    send_cli(&mut ws, &ClientMessage::PairToken { token: tok }).await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::PairOk { .. }));
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::MediaStatus { .. }));

    // 1. Update 3-finger gesture mapping and trigger 3-finger swipes (4-finger ignored) + middle-click.
    send_cli(
        &mut ws,
        &ClientMessage::UpdatePrefs {
            natural_scroll: None,
            g3_up: Some("show_desktop".into()),
            g3_down: None,
            g3_left: Some("page_back".into()),
            g3_right: Some("page_forward".into()),
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::HostStatus { prefs, .. } => {
            assert_eq!(prefs.g3_up, "show_desktop");
            assert_eq!(prefs.g3_left, "page_back");
            assert_eq!(prefs.g3_right, "page_forward");
        }
        other => panic!("expected HostStatus, got {other:?}"),
    }

    let g3_up = PointerEvent::Gesture {
        fingers: 3,
        dir: GestureDir::Up,
    };
    ws.send(TMsg::Binary(g3_up.encode().into())).await.unwrap();
    let g3_left = PointerEvent::Gesture {
        fingers: 3,
        dir: GestureDir::Left,
    };
    ws.send(TMsg::Binary(g3_left.encode().into())).await.unwrap();
    let g4_ignored = PointerEvent::Gesture {
        fingers: 4,
        dir: GestureDir::Up,
    };
    ws.send(TMsg::Binary(g4_ignored.encode().into())).await.unwrap();
    let mid = PointerEvent::Button {
        btn: MouseBtn::Middle,
        action: ButtonAction::Click,
        count: 1,
    };
    ws.send(TMsg::Binary(mid.encode().into())).await.unwrap();

    // 2. Send & Paste text clipboard.
    send_cli(
        &mut ws,
        &ClientMessage::ClipboardSet {
            text: "123456".into(),
            paste: true,
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::ActionAck { action, .. } => assert_eq!(action, "clipboard_paste"),
        other => panic!("expected ActionAck clipboard_paste, got {other:?}"),
    }

    // 3. Valid PNG image clipboard with paste=true.
    // "\x89PNG\r\n\x1a\n" base64 = "iVBORw0KGgo="
    send_cli(
        &mut ws,
        &ClientMessage::ClipboardSetImage {
            mime: "image/png".into(),
            data_b64: "iVBORw0KGgo=".into(),
            paste: true,
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::ActionAck { action, .. } => assert_eq!(action, "clipboard_image_paste"),
        other => panic!("expected ActionAck clipboard_image_paste, got {other:?}"),
    }

    // 4. Open valid HTTPS URL -> ActionAck; reject file:// -> bad_url error.
    send_cli(
        &mut ws,
        &ClientMessage::OpenUrl {
            url: "https://example.com/palm?from=phone".into(),
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::ActionAck { action, .. } => assert_eq!(action, "open_url"),
        other => panic!("expected ActionAck open_url, got {other:?}"),
    }

    send_cli(
        &mut ws,
        &ClientMessage::OpenUrl {
            url: "file:///etc/passwd".into(),
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::Error { code, .. } => assert_eq!(code, "bad_url"),
        other => panic!("expected bad_url error, got {other:?}"),
    }

    {
        let r = rec.lock().unwrap();
        assert_eq!(r.gestures, vec!["show_desktop", "page_back"]);
        assert_eq!(r.buttons, vec![(MouseBtn::Middle, ButtonAction::Click, 1)]);
        assert_eq!(r.clipboard, "123456");
        assert_eq!(r.pastes, 2);
        assert_eq!(
            r.clipboard_image,
            Some(("image/png".into(), b"\x89PNG\r\n\x1a\n".to_vec()))
        );
        assert_eq!(r.opened_urls, vec!["https://example.com/palm?from=phone"]);
    }

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn display_sleep_suppresses_jitter_and_wake_restores_pointer() {
    let (hub, rec, port, dir) = start_test_server().await;
    let tok = hub.security.rotate_token();
    let url = format!("ws://127.0.0.1:{port}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();

    send_cli(
        &mut ws,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "phone-disp".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.2.1".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Welcome { .. }));
    send_cli(&mut ws, &ClientMessage::PairToken { token: tok }).await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::PairOk { .. }));
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::MediaStatus { .. }));

    // 1. Trigger display sleep -> ActionAck + pointer suppression cooldown active.
    send_cli(
        &mut ws,
        &ClientMessage::Media {
            action: MediaAction::DisplaySleep,
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::ActionAck { action, .. } => assert_eq!(action, "display_sleep"),
        other => panic!("expected ActionAck display_sleep, got {other:?}"),
    }

    // Residual pointer move immediately after sleep must be silently suppressed.
    let jitter = PointerEvent::Move {
        dx_q4: to_q4(6.0),
        dy_q4: to_q4(4.0),
    };
    ws.send(TMsg::Binary(jitter.encode().into())).await.unwrap();
    send_cli(&mut ws, &ClientMessage::Ping { ts: 1, rtt_ms: None }).await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Pong { ts: 1 }));
    assert!(
        rec.lock().unwrap().moves.is_empty(),
        "residual pointer jitter during display_sleep cooldown should be dropped"
    );

    // 2. Trigger display wake -> ActionAck + pointer motion resumes immediately.
    send_cli(
        &mut ws,
        &ClientMessage::Media {
            action: MediaAction::DisplayWake,
        },
    )
    .await;
    match recv_srv(&mut ws).await {
        ServerMessage::ActionAck { action, .. } => assert_eq!(action, "display_wake"),
        other => panic!("expected ActionAck display_wake, got {other:?}"),
    }

    let real_move = PointerEvent::Move {
        dx_q4: to_q4(10.0),
        dy_q4: to_q4(-5.0),
    };
    ws.send(TMsg::Binary(real_move.encode().into())).await.unwrap();
    send_cli(&mut ws, &ClientMessage::Ping { ts: 2, rtt_ms: None }).await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Pong { ts: 2 }));

    {
        let r = rec.lock().unwrap();
        assert_eq!(
            r.media,
            vec![MediaAction::DisplaySleep, MediaAction::DisplayWake]
        );
        assert_eq!(r.moves, vec![(10.0, -5.0)]);
    }

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn bidirectional_file_transfer_auth_upload_offer_and_download() {
    use axum::body::{to_bytes, Body};
    use axum::http::{header, Request, StatusCode};

    let (hub, _rec, port, dir) = start_test_server().await;
    let dl_dir = dir.join("downloads");
    {
        let mut cfg = hub.cfg.write().unwrap();
        cfg.server.download_dir = dl_dir.display().to_string();
    }

    // 0. Unauthenticated requests to /api/files* MUST return 401.
    let app = crate::http::public_router(hub.clone());
    let unauth = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);

    // Connect & authenticate via WS to obtain per-session file_token.
    let tok = hub.security.rotate_token();
    let url = format!("ws://127.0.0.1:{port}/ws");
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    send_cli(
        &mut ws,
        &ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "phone-ft".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.2.0".into(),
        },
    )
    .await;
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::Welcome { .. }));
    send_cli(&mut ws, &ClientMessage::PairToken { token: tok }).await;
    let file_token = match recv_srv(&mut ws).await {
        ServerMessage::PairOk { file_token, .. } => {
            file_token.expect("PairOk must include per-session file_token")
        }
        other => panic!("expected PairOk, got {other:?}"),
    };
    assert!(matches!(recv_srv(&mut ws).await, ServerMessage::MediaStatus { .. }));

    // 1. Client -> Server streaming upload with UTF-8 filename + path traversal attempt.
    let payload = b"Hello Palm bidirectional transfer! \x00\x01\x02\xFF".to_vec();
    let encoded_name = crate::files::percent_encode_utf8("../../旅行笔记 2026.txt");
    let up_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/files/upload")
                .header(header::AUTHORIZATION, format!("Bearer {file_token}"))
                .header("x-palm-filename", encoded_name.clone())
                .header("x-palm-mime", "text/plain")
                .body(Body::from(payload.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up_resp.status(), StatusCode::OK);
    let up_bytes = to_bytes(up_resp.into_body(), 1024 * 1024).await.unwrap();
    let up_json: serde_json::Value = serde_json::from_slice(&up_bytes).unwrap();
    assert_eq!(up_json["name"], "旅行笔记 2026.txt");
    assert_eq!(up_json["size"], payload.len() as u64);
    assert_eq!(std::fs::read(dl_dir.join("旅行笔记 2026.txt")).unwrap(), payload);

    // Second upload with same name must not overwrite (gets " (1)").
    let up_resp2 = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/files/upload")
                .header(header::AUTHORIZATION, format!("Bearer {file_token}"))
                .header("x-palm-filename", encoded_name)
                .body(Body::from(b"second copy".to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(up_resp2.status(), StatusCode::OK);
    let up_bytes2 = to_bytes(up_resp2.into_body(), 1024 * 1024).await.unwrap();
    let up_json2: serde_json::Value = serde_json::from_slice(&up_bytes2).unwrap();
    assert_eq!(up_json2["name"], "旅行笔记 2026 (1).txt");
    assert_eq!(std::fs::read(dl_dir.join("旅行笔记 2026 (1).txt")).unwrap(), b"second copy");

    // 2. Server -> Client file offer pushes live WS `FileOffer` and serves via streaming HTTP.
    let src_file = dir.join("电脑演示文稿.pdf");
    let pdf_bytes = b"%PDF-1.7\nPalm host file transfer test payload\n".to_vec();
    std::fs::write(&src_file, &pdf_bytes).unwrap();
    let offer = hub.offer_file_to_client(&src_file).unwrap();
    match recv_srv(&mut ws).await {
        ServerMessage::FileOffer { id, name, size, mime, .. } => {
            assert_eq!(id, offer.id);
            assert_eq!(name, "电脑演示文稿.pdf");
            assert_eq!(size, pdf_bytes.len() as u64);
            assert_eq!(mime, "application/pdf");
        }
        other => panic!("expected FileOffer over WS, got {other:?}"),
    }

    // List endpoint shows the offer without leaking host filesystem paths.
    let list_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header(header::AUTHORIZATION, format!("Bearer {file_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(list_resp.status(), StatusCode::OK);
    let list_text = String::from_utf8(to_bytes(list_resp.into_body(), 1024 * 1024).await.unwrap().to_vec()).unwrap();
    assert!(list_text.contains(&offer.id));
    assert!(!list_text.contains(&dir.display().to_string()), "LAN API must never leak host path");

    // Streaming download returns exact bytes.
    let dl_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/files/{}", offer.id))
                .header(header::AUTHORIZATION, format!("Bearer {file_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(dl_resp.status(), StatusCode::OK);
    let dl_bytes = to_bytes(dl_resp.into_body(), 1024 * 1024).await.unwrap();
    assert_eq!(dl_bytes.as_ref(), pdf_bytes.as_slice());

    // Client sends FileAck("downloaded") -> status updates on server.
    send_cli(
        &mut ws,
        &ClientMessage::FileAck {
            id: offer.id.clone(),
            status: "downloaded".into(),
        },
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    let offers = hub.files.list_active_offers();
    assert_eq!(offers[0].status, "downloaded");

    // 3. Disconnecting immediately revokes file_token.
    let _ = ws.close(None).await;
    tokio::time::sleep(std::time::Duration::from_millis(40)).await;
    let revoked = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header(header::AUTHORIZATION, format!("Bearer {file_token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(revoked.status(), StatusCode::UNAUTHORIZED);

    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn loopback_admin_console_enforces_token_host_and_origin() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (hub, _rec, _lan_port, dir) = start_test_server().await;
    let secret = random_hex(32);
    let port = crate::admin::serve_loopback(hub.clone(), secret.clone())
        .await
        .expect("loopback admin server must bind");

    let send_raw = |req: String| async move {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        s.write_all(req.as_bytes()).await.unwrap();
        s.flush().await.unwrap();
        let mut buf = Vec::new();
        s.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    };

    // 1. Unauthenticated request is rejected with 401.
    let unauth = send_raw(format!(
        "GET /admin/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(unauth.starts_with("HTTP/1.1 401"), "got: {unauth}");

    // 2. DNS rebinding / foreign Host header is rejected with 403.
    let bad_host = send_raw(format!(
        "GET /admin/status HTTP/1.1\r\nHost: evil.example:{port}\r\nAuthorization: Bearer {secret}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(bad_host.starts_with("HTTP/1.1 403"), "got: {bad_host}");

    // 3. Cross-origin Origin header is rejected with 403.
    let bad_origin = send_raw(format!(
        "GET /admin/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {secret}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(bad_origin.starts_with("HTTP/1.1 403"), "got: {bad_origin}");

    // 4. Token handoff on GET /?token=... sets HttpOnly SameSite=Strict cookie & redirects to /.
    let handoff = send_raw(format!(
        "GET /?token={secret} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(handoff.starts_with("HTTP/1.1 303"), "got: {handoff}");
    assert!(handoff.contains("palm_admin="));
    assert!(handoff.contains("HttpOnly"));
    assert!(handoff.contains("SameSite=Strict"));
    assert!(handoff.contains("location: /\r\n"), "got: {handoff}");

    // 4b. Popover handoff preserves `?popover=1` (and whitelisted `theme`) while stripping secret token.
    let pop_handoff = send_raw(format!(
        "GET /?token={secret}&popover=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(pop_handoff.starts_with("HTTP/1.1 303"), "got: {pop_handoff}");
    assert!(pop_handoff.contains("palm_admin="));
    assert!(pop_handoff.contains("location: /?popover=1\r\n"), "got: {pop_handoff}");
    assert!(!pop_handoff.contains(&format!("token={secret}")));

    let pop_dark = send_raw(format!(
        "GET /?token={secret}&popover=1&theme=dark HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(pop_dark.starts_with("HTTP/1.1 303"), "got: {pop_dark}");
    assert!(
        pop_dark.contains("location: /?popover=1&theme=dark\r\n"),
        "got: {pop_dark}"
    );
    assert!(!pop_dark.contains(&format!("token={secret}")));

    let pop_bad_theme = send_raw(format!(
        "GET /?token={secret}&popover=1&theme=evil HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(
        pop_bad_theme.contains("location: /?popover=1\r\n"),
        "got: {pop_bad_theme}"
    );

    // 5. Cookie authenticates GET / (console HTML) and GET /admin/qr.svg?mode=web.
    let console = send_raw(format!(
        "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: palm_admin={secret}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(console.starts_with("HTTP/1.1 200"), "got: {console}");
    assert!(console.contains("Palm 控制面板"));

    let qr = send_raw(format!(
        "GET /admin/qr.svg?mode=web HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {secret}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(qr.starts_with("HTTP/1.1 200"), "got: {qr}");
    assert!(qr.contains("<svg"));

    // 6. Bearer token accesses /admin/status with web_url field.
    let st = send_raw(format!(
        "GET /admin/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {secret}\r\nConnection: close\r\n\r\n"
    ))
    .await;
    assert!(st.starts_with("HTTP/1.1 200"), "got: {st}");
    assert!(st.contains("\"web_url\""));

    let _ = hub.shutdown_tx.send(());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sanitize_filename_blocks_windows_reserved_and_trailing_dots() {
    assert_eq!(crate::files::sanitize_filename("CON.txt"), "_CON.txt");
    assert_eq!(crate::files::sanitize_filename("nul"), "_nul");
    assert_eq!(crate::files::sanitize_filename("COM1.pdf"), "_COM1.pdf");
    assert_eq!(crate::files::sanitize_filename("report.pdf...  "), "report.pdf");
    assert_eq!(crate::files::sanitize_filename("..\\..\\secret.txt"), "secret.txt");
}

#[tokio::test]
async fn public_router_serves_embedded_web_pwa_assets_without_admin_leak() {
    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};

    let (hub, _rec, _port, dir) = start_test_server().await;
    let app = crate::http::public_router(hub);

    let root = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(root.status(), StatusCode::OK);
    let root_html =
        String::from_utf8(to_bytes(root.into_body(), 1024 * 1024).await.unwrap().to_vec())
            .unwrap();

    let health = app
        .clone()
        .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);
    let health_json: serde_json::Value = serde_json::from_slice(
        &to_bytes(health.into_body(), 64 * 1024).await.unwrap(),
    )
    .unwrap();
    assert_eq!(health_json["web_pwa"], crate::web_assets::HAS_WEB_PWA);

    if crate::web_assets::HAS_WEB_PWA {
        assert!(root_html.contains("manifest.webmanifest"));
        let manifest = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/manifest.webmanifest")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(manifest.status(), StatusCode::OK);
        let sw = app
            .clone()
            .oneshot(Request::builder().uri("/sw.js").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(sw.status(), StatusCode::OK);
    }

    // Admin routes still strictly 404 on the public router.
    let admin_probe = app
        .oneshot(
            Request::builder()
                .uri("/admin/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(admin_probe.status(), StatusCode::NOT_FOUND);

    let _ = std::fs::remove_dir_all(dir);
}
