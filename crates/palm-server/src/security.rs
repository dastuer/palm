//! Security layer for Palm v2:
//! - Default-secure pairing (no unauthenticated open mode)
//! - SHA-256 hashed device credentials on disk + constant-time comparison
//! - One-time QR tokens (single use, 10 min TTL)
//! - LAN discovery approval workflow (6-digit code, 60s expiry, AirDrop-style Mac approval or phone code entry)
//! - Brute-force backoff on failed pairing code attempts

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rand::Rng;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::config::{random_hex, unix_now_secs, Config, PairedDevice};

pub const ONE_TIME_TOKEN_TTL: Duration = Duration::from_secs(10 * 60);
pub const PAIR_REQUEST_TTL: Duration = Duration::from_secs(60);
pub const MAX_CODE_ATTEMPTS: u32 = 5;
pub const RATE_LIMIT_EVENTS_PER_SEC: u32 = 1500;
pub const MAX_UNAUTH_FRAME_LEN: usize = 8 * 1024; // unauthenticated handshake/pairing cap
pub const MAX_FRAME_LEN: usize = 4 * 1024 * 1024; // allows up to 2MB base64 image clipboard + JSON overhead
pub const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(15);
pub const PENDING_PAIR_TIMEOUT: Duration = Duration::from_secs(65);

#[derive(Debug, Clone, Serialize)]
pub struct PendingPairView {
    pub request_id: String,
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub code: String,
    pub expires_in_secs: u64,
}

pub enum PairDecision {
    Approved { cred: String },
    Rejected(&'static str),
}

struct PendingPair {
    request_id: String,
    device_id: String,
    device_name: String,
    platform: String,
    code: String,
    created_at: Instant,
    failed_attempts: u32,
    decision_tx: Option<oneshot::Sender<PairDecision>>,
}

pub struct Security {
    cfg_path: PathBuf,
    one_time_token: Mutex<Option<(String, Instant)>>,
    pending: Mutex<HashMap<String, PendingPair>>,
    /// Per-device brute-force lockout timestamp.
    lockouts: Mutex<HashMap<String, Instant>>,
}

impl Security {
    pub fn new(cfg_path: PathBuf) -> Self {
        Self {
            cfg_path,
            one_time_token: Mutex::new(None),
            pending: Mutex::new(HashMap::new()),
            lockouts: Mutex::new(HashMap::new()),
        }
    }

    pub fn rotate_token(&self) -> String {
        let token = random_hex(12);
        *self.one_time_token.lock().unwrap() = Some((token.clone(), Instant::now()));
        token
    }

    pub fn current_or_rotate_token(&self) -> String {
        let mut g = self.one_time_token.lock().unwrap();
        if let Some((ref t, at)) = *g {
            if at.elapsed() < ONE_TIME_TOKEN_TTL {
                return t.clone();
            }
        }
        let token = random_hex(12);
        *g = Some((token.clone(), Instant::now()));
        token
    }

    pub fn consume_token(&self, token: &str) -> bool {
        let mut g = self.one_time_token.lock().unwrap();
        if let Some((ref expected, at)) = *g {
            if at.elapsed() < ONE_TIME_TOKEN_TTL && ct_eq(expected.as_bytes(), token.as_bytes()) {
                *g = None;
                return true;
            }
        }
        false
    }

    pub fn check_lockout(&self, device_id: &str) -> Option<u64> {
        let mut g = self.lockouts.lock().unwrap();
        if let Some(&until) = g.get(device_id) {
            let now = Instant::now();
            if until > now {
                return Some((until - now).as_secs().max(1));
            }
            g.remove(device_id);
        }
        None
    }

    /// Create a pending LAN pair request and return its public info + a oneshot receiver
    /// resolved immediately when the Mac user clicks "Allow" / "Deny" or enters the code.
    pub fn create_pair_request(
        &self,
        device_id: String,
        device_name: String,
        platform: String,
    ) -> (PendingPairView, oneshot::Receiver<PairDecision>) {
        self.purge_expired();
        let request_id = random_hex(8);
        let code_num: u32 = rand::rng().random_range(0..1_000_000);
        let code = format!("{code_num:06}");
        let (tx, rx) = oneshot::channel();

        let mut g = self.pending.lock().unwrap();
        // Replace any previous pending request from the same device.
        g.retain(|_, p| p.device_id != device_id);
        g.insert(
            request_id.clone(),
            PendingPair {
                request_id: request_id.clone(),
                device_id: device_id.clone(),
                device_name: sanitize_name(&device_name),
                platform: sanitize_name(&platform),
                code: code.clone(),
                created_at: Instant::now(),
                failed_attempts: 0,
                decision_tx: Some(tx),
            },
        );
        let view = PendingPairView {
            request_id,
            device_id,
            device_name: sanitize_name(&device_name),
            platform: sanitize_name(&platform),
            code,
            expires_in_secs: PAIR_REQUEST_TTL.as_secs(),
        };
        (view, rx)
    }

    pub fn cancel_pair_request(&self, request_id: &str) {
        self.pending.lock().unwrap().remove(request_id);
    }

    pub fn list_pending(&self) -> Vec<PendingPairView> {
        self.purge_expired();
        let g = self.pending.lock().unwrap();
        g.values()
            .map(|p| PendingPairView {
                request_id: p.request_id.clone(),
                device_id: p.device_id.clone(),
                device_name: p.device_name.clone(),
                platform: p.platform.clone(),
                code: p.code.clone(),
                expires_in_secs: PAIR_REQUEST_TTL
                    .saturating_sub(p.created_at.elapsed())
                    .as_secs(),
            })
            .collect()
    }

    /// Mac user clicks "Allow" in MenuBar popover.
    pub fn approve_request(&self, cfg: &mut Config, request_id: &str) -> Option<PairedDevice> {
        self.purge_expired();
        let mut p = self.pending.lock().unwrap().remove(request_id)?;
        let (device, cred) = self.grant_device(cfg, &p.device_id, &p.device_name, &p.platform);
        if let Some(tx) = p.decision_tx.take() {
            let _ = tx.send(PairDecision::Approved { cred });
        }
        Some(device)
    }

    /// Mac user clicks "Reject" in MenuBar popover.
    pub fn reject_request(&self, request_id: &str) -> bool {
        if let Some(mut p) = self.pending.lock().unwrap().remove(request_id) {
            if let Some(tx) = p.decision_tx.take() {
                let _ = tx.send(PairDecision::Rejected("rejected_by_host"));
            }
            return true;
        }
        false
    }

    /// Phone user manually types the 6-digit verification code displayed on Mac.
    pub fn verify_request_code(
        &self,
        cfg: &mut Config,
        request_id: &str,
        code: &str,
    ) -> Result<(PairedDevice, String), (&'static str, Option<u64>)> {
        self.purge_expired();
        let normalized: String = code.chars().filter(|c| c.is_ascii_digit()).collect();
        let mut g = self.pending.lock().unwrap();
        let Some(p) = g.get_mut(request_id) else {
            return Err(("request_expired", None));
        };
        if ct_eq(p.code.as_bytes(), normalized.as_bytes()) {
            let p = g.remove(request_id).unwrap();
            drop(g);
            let (dev, cred) = self.grant_device(cfg, &p.device_id, &p.device_name, &p.platform);
            return Ok((dev, cred));
        }
        p.failed_attempts += 1;
        if p.failed_attempts >= MAX_CODE_ATTEMPTS {
            let dev_id = p.device_id.clone();
            g.remove(request_id);
            drop(g);
            self.lockouts
                .lock()
                .unwrap()
                .insert(dev_id, Instant::now() + Duration::from_secs(60));
            return Err(("locked_out", Some(60)));
        }
        Err(("bad_code", None))
    }

    /// Issue a fresh high-entropy credential, persist its SHA-256 hash, deduplicated by `device_id`.
    pub fn grant_device(
        &self,
        cfg: &mut Config,
        device_id: &str,
        device_name: &str,
        platform: &str,
    ) -> (PairedDevice, String) {
        let cred = random_hex(24);
        let cred_hash = sha256_hex(&cred);
        let now = unix_now_secs();
        let clean_name = sanitize_name(device_name);
        let clean_platform = sanitize_name(platform);

        let dev = if let Some(existing) = cfg.devices.iter_mut().find(|d| d.device_id == device_id)
        {
            existing.name = clean_name;
            existing.platform = clean_platform;
            existing.cred_hash = cred_hash;
            existing.last_seen_at = now;
            existing.clone()
        } else {
            let d = PairedDevice {
                device_id: device_id.to_string(),
                name: clean_name,
                platform: clean_platform,
                cred_hash,
                added_at: now,
                last_seen_at: now,
            };
            cfg.devices.push(d.clone());
            d
        };

        if let Err(e) = cfg.save(&self.cfg_path) {
            tracing::warn!("persist config failed: {e}");
        }
        (dev, cred)
    }

    /// Authenticate a returning device using its stored credential (matched against SHA-256 hash).
    pub fn authenticate_cred(
        &self,
        cfg: &mut Config,
        device_id: &str,
        cred: &str,
    ) -> Option<PairedDevice> {
        let hash = sha256_hex(cred);
        let dev = cfg.devices.iter_mut().find(|d| {
            d.device_id == device_id && ct_eq(d.cred_hash.as_bytes(), hash.as_bytes())
        })?;
        dev.last_seen_at = unix_now_secs();
        let cloned = dev.clone();
        let _ = cfg.save(&self.cfg_path);
        Some(cloned)
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub fn revoke_device(&self, cfg: &mut Config, device_id: &str) -> bool {
        let before = cfg.devices.len();
        cfg.devices.retain(|d| d.device_id != device_id);
        let removed = cfg.devices.len() != before;
        if removed {
            if let Err(e) = cfg.save(&self.cfg_path) {
                tracing::warn!("persist config failed after revoke: {e}");
            }
        }
        removed
    }

    fn purge_expired(&self) {
        let mut g = self.pending.lock().unwrap();
        let expired_ids: Vec<String> = g
            .iter()
            .filter(|(_, p)| p.created_at.elapsed() >= PAIR_REQUEST_TTL)
            .map(|(k, _)| k.clone())
            .collect();
        for id in expired_ids {
            if let Some(mut p) = g.remove(&id) {
                if let Some(tx) = p.decision_tx.take() {
                    let _ = tx.send(PairDecision::Rejected("expired"));
                }
            }
        }
    }
}

pub fn sha256_hex(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn sanitize_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '"' | '\\'))
        .take(48)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Device".into()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_sec() -> (Security, std::path::PathBuf, Config) {
        let dir = std::env::temp_dir().join(format!("palm-v2-sec-{}", random_hex(4)));
        let path = dir.join("config.toml");
        let cfg = Config::load_or_create(&path).unwrap();
        (Security::new(path), dir, cfg)
    }

    #[test]
    fn token_is_single_use_and_cred_is_hashed() {
        let (sec, dir, mut cfg) = tmp_sec();
        let tok = sec.rotate_token();
        assert!(sec.consume_token(&tok));
        assert!(!sec.consume_token(&tok));

        let (dev, cred) = sec.grant_device(&mut cfg, "dev-a", "Pixel 9", "android");
        assert_ne!(dev.cred_hash, cred);
        assert!(sec.authenticate_cred(&mut cfg, "dev-a", &cred).is_some());
        assert!(sec.authenticate_cred(&mut cfg, "dev-a", "wrong").is_none());
        assert!(sec.revoke_device(&mut cfg, "dev-a"));
        assert!(sec.authenticate_cred(&mut cfg, "dev-a", &cred).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn code_bruteforce_triggers_lockout() {
        let (sec, dir, mut cfg) = tmp_sec();
        let (view, _rx) = sec.create_pair_request("dev-b".into(), "Phone".into(), "android".into());
        for _ in 0..(MAX_CODE_ATTEMPTS - 1) {
            let err = sec
                .verify_request_code(&mut cfg, &view.request_id, "000000")
                .unwrap_err();
            if err.0 == "bad_code" {
                continue;
            }
        }
        // If by 1-in-1M chance code wasn't 000000, the 5th bad code locks out:
        if view.code != "000000" {
            let err = sec
                .verify_request_code(&mut cfg, &view.request_id, "000000")
                .unwrap_err();
            assert_eq!(err.0, "locked_out");
            assert!(sec.check_lockout("dev-b").is_some());
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
