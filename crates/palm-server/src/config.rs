//! Configuration persistence (`palm.toml`, 0600 permissions).
//!
//! Stores server identity, host-side preferences, and paired devices (credential hashes only).

use std::path::{Path, PathBuf};
use std::process::Command;

use palm_protocol::HostPrefs;
use rand::RngCore;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerCfg {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub clipboard_enabled: bool,
    pub download_dir: String,
    pub update_channel: String,
    pub auto_check_updates: bool,
    pub update_source: String,
}

impl Default for ServerCfg {
    fn default() -> Self {
        Self {
            id: random_hex(8),
            name: detect_computer_name(),
            port: 8787,
            clipboard_enabled: true,
            download_dir: String::new(),
            update_channel: "stable".into(),
            auto_check_updates: true,
            update_source: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDevice {
    pub device_id: String,
    pub name: String,
    #[serde(default)]
    pub platform: String,
    /// SHA-256 hex digest of the issued device credential (plaintext is never stored on disk).
    pub cred_hash: String,
    pub added_at: u64,
    pub last_seen_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub server: ServerCfg,
    pub prefs: HostPrefs,
    pub devices: Vec<PairedDevice>,
}

impl Config {
    pub fn load_or_create(path: &Path) -> anyhow::Result<Self> {
        if path.exists() {
            let raw = std::fs::read_to_string(path)?;
            match toml::from_str::<Config>(&raw) {
                Ok(mut cfg) => {
                    let mut dirty = false;
                    if cfg.server.id.is_empty() {
                        cfg.server.id = random_hex(8);
                        dirty = true;
                    }
                    if cfg.server.name.trim().is_empty() {
                        cfg.server.name = detect_computer_name();
                        dirty = true;
                    }
                    if dirty {
                        let _ = cfg.save(path);
                    }
                    return Ok(cfg);
                }
                Err(e) => {
                    // Clean migration from incompatible v1 palm.toml: back up old file and create fresh v2 config.
                    tracing::warn!("existing config incompatible with v2 ({e}); backing up and recreating");
                    let backup = path.with_extension("toml.v1.bak");
                    let _ = std::fs::rename(path, backup);
                }
            }
        }
        let cfg = Config::default();
        cfg.save(path)?;
        Ok(cfg)
    }

    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let raw = toml::to_string_pretty(self)?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, raw)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

pub fn random_hex(n_bytes: usize) -> String {
    let mut buf = vec![0u8; n_bytes];
    rand::rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn default_config_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Palm")
            .join("config.toml");
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Palm").join("config.toml");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join(".config")
                .join("palm")
                .join("config.toml");
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("palm").join("config.toml");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("palm")
                .join("config.toml");
        }
    }
    PathBuf::from("palm-config.toml")
}

#[cfg(unix)]
pub fn default_socket_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("Palm")
            .join("palm.sock");
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime).join("palm.sock");
    }
    std::env::temp_dir().join("palm.sock")
}

fn detect_computer_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(out) = Command::new("scutil").args(["--get", "ComputerName"]).output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    #[cfg(target_os = "windows")]
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(out) = Command::new("hostname").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout)
                .trim()
                .trim_end_matches(".local")
                .to_string();
            if !s.is_empty() {
                return s;
            }
        }
    }
    #[cfg(target_os = "windows")]
    return "My PC".into();
    #[cfg(target_os = "linux")]
    return "Linux PC".into();
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    "My Mac".into()
}
