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
    media: Vec<MediaAction>,
    releases: usize,
    clipboard: String,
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
    fn button(&mut self, _btn: MouseBtn, _action: ButtonAction, _count: u8) -> anyhow::Result<()> {
        Ok(())
    }
    fn pinch(&mut self, _phase: ScrollPhase, _delta_permille: i16) -> anyhow::Result<()> {
        Ok(())
    }
    fn gesture(&mut self, _action: &str) -> anyhow::Result<()> {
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
