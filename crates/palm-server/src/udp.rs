//! Authenticated low-latency UDP pointer fast-path (`UdpPacket`).
//!
//! Why UDP for pointer motion?
//! - On real Wi-Fi (including macOS `awdl0` off-channel hops), TCP Head-of-Line blocking stalls
//!   10-15 queued pointer frames for 100-200ms whenever a single 802.11 packet retransmits.
//! - Each 21-byte UDP datagram carries an authenticated per-session 64-bit token, monotonic `seq`,
//!   and cumulative Q4 coordinates `(cum_x_q4, cum_y_q4)`.
//! - If a datagram drops on the air, the very next packet 8ms later recovers 100% of the displacement
//!   with zero drift and zero HoL stall.
//! - Security: only packets matching the active WebSocket session's CSPRNG 64-bit `token` are accepted,
//!   and the token is invalidated immediately on disconnect, pause, revoke, or session takeover.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use palm_protocol::{UdpPacket, Q4_SCALE};
use tokio::net::UdpSocket;

use crate::hub::{Hub, UdpEvent};

#[inline]
fn ct_eq_u64(a: u64, b: u64) -> bool {
    // Branchless XOR compare on fixed-size 64-bit secret token.
    (a ^ b) == 0
}

pub async fn serve_udp(socket: UdpSocket, hub: Arc<Hub>) {
    let mut shutdown_rx = hub.shutdown_tx.subscribe();
    let mut buf = [0u8; 64];

    loop {
        tokio::select! {
            _ = shutdown_rx.recv() => break,
            res = socket.recv_from(&mut buf) => {
                let Ok((n, peer)) = res else { continue };
                let Ok(pkt) = UdpPacket::decode(&buf[..n]) else { continue };

                match pkt {
                    UdpPacket::Ping { token } => {
                        let valid = {
                            let guard = hub.udp.lock().unwrap();
                            guard.as_ref().is_some_and(|s| ct_eq_u64(s.token, token))
                        };
                        if valid {
                            let pong = UdpPacket::Pong { token }.encode();
                            let _ = socket.send_to(&pong, peer).await;
                        }
                    }
                    UdpPacket::Stop { token } => {
                        let guard = hub.udp.lock().unwrap();
                        if let Some(sess) = guard.as_ref() {
                            if ct_eq_u64(sess.token, token) {
                                let _ = sess.tx.send(UdpEvent::Stop);
                            }
                        }
                    }
                    UdpPacket::Move { token, seq, cum_x_q4, cum_y_q4 } => {
                        if hub.paused.load(Ordering::Relaxed) || !hub.trusted.load(Ordering::Relaxed) {
                            continue;
                        }
                        let mut guard = hub.udp.lock().unwrap();
                        let Some(sess) = guard.as_mut() else { continue };
                        if !ct_eq_u64(sess.token, token) {
                            continue;
                        }

                        let (dx_q4, dy_q4, is_burst) = if !sess.initialized {
                            sess.initialized = true;
                            sess.last_seq = seq;
                            sess.last_x_q4 = cum_x_q4;
                            sess.last_y_q4 = cum_y_q4;
                            (cum_x_q4, cum_y_q4, false)
                        } else {
                            let seq_delta = seq.wrapping_sub(sess.last_seq);
                            if seq_delta == 0 || seq_delta > 60_000 {
                                // Drop stale, duplicate, or out-of-order datagram.
                                continue;
                            }
                            let dx = cum_x_q4.wrapping_sub(sess.last_x_q4);
                            let dy = cum_y_q4.wrapping_sub(sess.last_y_q4);
                            sess.last_seq = seq;
                            sess.last_x_q4 = cum_x_q4;
                            sess.last_y_q4 = cum_y_q4;
                            // Only treat as a Wi-Fi recovery burst when >= 3 frames were skipped at once.
                            (dx, dy, seq_delta >= 3)
                        };

                        if dx_q4 == 0 && dy_q4 == 0 {
                            continue;
                        }
                        let dx = (dx_q4 as f64) / (Q4_SCALE as f64);
                        let dy = (dy_q4 as f64) / (Q4_SCALE as f64);
                        let _ = sess.tx.send(UdpEvent::Move { dx, dy, is_burst });
                    }
                    UdpPacket::Pong { .. } => {}
                }
            }
        }
    }
}
