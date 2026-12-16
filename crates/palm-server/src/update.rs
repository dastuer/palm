//! Release channel & version update checker for Palm v2 (`palm-server`).
//!
//! Supports:
//! - Release channels: `stable` (official releases only) and `beta` (includes prereleases)
//! - Full SemVer 2.0.0 parsing & ordering (`2.2.0 > 2.2.0-rc.1 > 2.2.0-beta.10 > 2.2.0-beta.2 > 2.1.0`)
//! - Default GitHub Releases API (`dastuer/palm`) plus optional custom JSON manifest URL or
//!   GitHub download mirror prefix (`update_source`)
//! - Zero extra TLS/C crate dependencies so static musl & MinGW cross-builds stay lean and portable

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(any(target_os = "windows", target_os = "linux"))]
use std::process::Stdio;

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const WIN_CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const WIN_DETACHED_PROCESS: u32 = 0x0000_0008;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const GITHUB_LATEST_URL: &str = "https://api.github.com/repos/dastuer/palm/releases/latest";
pub const GITHUB_RELEASES_URL: &str =
    "https://api.github.com/repos/dastuer/palm/releases?per_page=20";
pub const RELEASES_PAGE_URL: &str = "https://github.com/dastuer/palm/releases";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    Stable,
    Beta,
}

impl UpdateChannel {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "beta" | "preview" | "prerelease" | "pre" | "nightly" => Self::Beta,
            _ => Self::Stable,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Stable => "稳定版",
            Self::Beta => "预览版",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreIdent {
    Num(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            // SemVer 2.0.0 §11.4.3: numeric identifiers always have lower precedence than non-numeric.
            (Self::Num(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Num(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// SemVer 2.0.0 version comparator (`[v]major.minor[.patch][-prerelease][+build]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<PreIdent>,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        if trimmed.is_empty() {
            return None;
        }
        // Strip optional +build metadata (ignored for precedence per SemVer 2.0.0 §10).
        let without_build = trimmed.split('+').next()?;
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = match parts.next() {
            Some(p) => p.parse::<u64>().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre_str {
            Some(p) if !p.is_empty() => p
                .split('.')
                .map(|ident| {
                    if !ident.is_empty() && ident.bytes().all(|b| b.is_ascii_digit()) {
                        ident
                            .parse::<u64>()
                            .map(PreIdent::Num)
                            .unwrap_or_else(|_| PreIdent::Alpha(ident.to_string()))
                    } else {
                        PreIdent::Alpha(ident.to_ascii_lowercase())
                    }
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // Normal release has higher precedence than prerelease of same core version.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(other.pre.iter()) {
                        let c = a.cmp(b);
                        if c != Ordering::Equal {
                            return c;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub prerelease: bool,
    pub published_at: String,
    pub notes: String,
    pub html_url: String,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
    pub asset_size: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheckResult {
    UpToDate {
        current: String,
        latest: String,
        channel: UpdateChannel,
    },
    UpdateAvailable {
        current: String,
        channel: UpdateChannel,
        info: UpdateInfo,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    pub primary_url: String,
    pub fallback_url: Option<String>,
    pub mirror_prefix: Option<String>,
}

pub fn resolve_source(channel: UpdateChannel, custom_source: &str) -> anyhow::Result<ResolvedSource> {
    let trimmed = custom_source.trim();
    if trimmed.is_empty() {
        return Ok(match channel {
            UpdateChannel::Stable => ResolvedSource {
                primary_url: GITHUB_LATEST_URL.to_string(),
                fallback_url: Some(GITHUB_RELEASES_URL.to_string()),
                mirror_prefix: None,
            },
            UpdateChannel::Beta => ResolvedSource {
                primary_url: GITHUB_RELEASES_URL.to_string(),
                fallback_url: None,
                mirror_prefix: None,
            },
        });
    }

    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        anyhow::bail!("自定义更新源必须以 https:// 或 http:// 开头");
    }

    // If URL looks like a JSON manifest or Releases API endpoint, fetch directly from it.
    if lower.ends_with(".json") || lower.contains("/releases") {
        return Ok(ResolvedSource {
            primary_url: trimmed.to_string(),
            fallback_url: None,
            mirror_prefix: None,
        });
    }

    // Otherwise treat as a GitHub download mirror prefix (e.g. `https://ghfast.top/`).
    let prefix = if trimmed.ends_with('/') {
        trimmed.to_string()
    } else {
        format!("{trimmed}/")
    };
    Ok(match channel {
        UpdateChannel::Stable => ResolvedSource {
            primary_url: GITHUB_LATEST_URL.to_string(),
            fallback_url: Some(GITHUB_RELEASES_URL.to_string()),
            mirror_prefix: Some(prefix),
        },
        UpdateChannel::Beta => ResolvedSource {
            primary_url: GITHUB_RELEASES_URL.to_string(),
            fallback_url: None,
            mirror_prefix: Some(prefix),
        },
    })
}

pub fn current_platform_asset_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", _) => "macos",
        ("windows", _) => "windows_x86_64",
        ("linux", "aarch64") => "linux_aarch64",
        ("linux", _) => "linux_x86_64",
        _ => "unknown",
    }
}

fn rewrite_download_url(url: &str, mirror_prefix: Option<&str>) -> String {
    if let Some(prefix) = mirror_prefix {
        if url.starts_with("https://github.com/") || url.starts_with("https://raw.githubusercontent.com/") {
            return format!("{prefix}{url}");
        }
    }
    url.to_string()
}

fn asset_matches_platform(name: &str, platform_key: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match platform_key {
        "macos" => lower.contains("macos") && lower.ends_with(".zip"),
        "windows_x86_64" => {
            lower.contains("windows") && (lower.ends_with(".zip") || lower.ends_with(".exe"))
        }
        "linux_x86_64" => {
            lower.contains("linux")
                && (lower.contains("x86_64") || lower.contains("amd64"))
                && lower.ends_with(".tar.gz")
        }
        "linux_aarch64" => {
            lower.contains("linux")
                && (lower.contains("aarch64") || lower.contains("arm64"))
                && lower.ends_with(".tar.gz")
        }
        "android" => lower.ends_with(".apk"),
        _ => false,
    }
}

#[derive(Debug, Clone)]
struct ParsedCandidate {
    ver: SemVer,
    info: UpdateInfo,
}

fn parse_github_release_obj(
    obj: &Value,
    channel: UpdateChannel,
    platform_key: &str,
    mirror_prefix: Option<&str>,
) -> Option<ParsedCandidate> {
    if obj.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    let tag = obj
        .get("tag_name")
        .or_else(|| obj.get("version"))
        .and_then(Value::as_str)?
        .trim();
    let ver = SemVer::parse(tag)?;
    let prerelease = obj
        .get("prerelease")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || ver.is_prerelease();
    if channel == UpdateChannel::Stable && prerelease {
        return None;
    }

    let clean_ver = tag.trim_start_matches(['v', 'V']).to_string();
    let html_url = obj
        .get("html_url")
        .or_else(|| obj.get("url"))
        .and_then(Value::as_str)
        .unwrap_or(RELEASES_PAGE_URL)
        .to_string();
    let notes = obj
        .get("body")
        .or_else(|| obj.get("notes"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let published_at = obj
        .get("published_at")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut asset_name = None;
    let mut download_url = None;
    let mut asset_size = None;

    if let Some(assets) = obj.get("assets") {
        if let Some(arr) = assets.as_array() {
            for a in arr {
                let name = a.get("name").and_then(Value::as_str).unwrap_or("");
                if asset_matches_platform(name, platform_key) {
                    if let Some(dl) = a.get("browser_download_url").and_then(Value::as_str) {
                        asset_name = Some(name.to_string());
                        download_url = Some(rewrite_download_url(dl, mirror_prefix));
                        asset_size = a.get("size").and_then(Value::as_u64);
                        break;
                    }
                }
            }
        } else if let Some(map) = assets.as_object() {
            if let Some(dl) = map.get(platform_key).and_then(Value::as_str) {
                let fname = dl.rsplit('/').next().map(str::to_string);
                asset_name = fname;
                download_url = Some(rewrite_download_url(dl, mirror_prefix));
            }
        }
    }

    Some(ParsedCandidate {
        ver,
        info: UpdateInfo {
            version: clean_ver,
            tag: tag.to_string(),
            prerelease,
            published_at,
            notes,
            html_url,
            asset_name,
            download_url,
            asset_size,
        },
    })
}

/// Pure parser: selects the highest applicable release for `channel` and compares with `current_version`.
pub fn evaluate_releases_json(
    json_body: &str,
    current_version: &str,
    channel: UpdateChannel,
    platform_key: &str,
    mirror_prefix: Option<&str>,
) -> anyhow::Result<UpdateCheckResult> {
    let val: Value = serde_json::from_str(json_body)
        .map_err(|e| anyhow::anyhow!("解析更新信息失败: {e}"))?;

    let mut candidates: Vec<ParsedCandidate> = Vec::new();

    if let Some(arr) = val.as_array() {
        for item in arr {
            if let Some(c) = parse_github_release_obj(item, channel, platform_key, mirror_prefix) {
                candidates.push(c);
            }
        }
    } else if val.is_object() {
        // Custom channel-keyed manifest: `{ "stable": {...}, "beta": {...} }`
        if val.get("stable").is_some() || val.get("beta").is_some() {
            if let Some(stable_obj) = val.get("stable") {
                if let Some(c) =
                    parse_github_release_obj(stable_obj, channel, platform_key, mirror_prefix)
                {
                    candidates.push(c);
                }
            }
            if channel == UpdateChannel::Beta {
                if let Some(beta_obj) = val.get("beta") {
                    if let Some(c) =
                        parse_github_release_obj(beta_obj, channel, platform_key, mirror_prefix)
                    {
                        candidates.push(c);
                    }
                }
            }
        } else if let Some(c) =
            parse_github_release_obj(&val, channel, platform_key, mirror_prefix)
        {
            candidates.push(c);
        }
    }

    let best = candidates
        .into_iter()
        .max_by(|a, b| a.ver.cmp(&b.ver))
        .ok_or_else(|| anyhow::anyhow!("当前渠道（{}）暂无可用发布版本", channel.label_zh()))?;

    let current_clean = current_version.trim().trim_start_matches(['v', 'V']);
    let current_sv = SemVer::parse(current_clean)
        .ok_or_else(|| anyhow::anyhow!("无法解析当前版本号: {current_version}"))?;

    if best.ver > current_sv {
        Ok(UpdateCheckResult::UpdateAvailable {
            current: current_clean.to_string(),
            channel,
            info: best.info,
        })
    } else {
        Ok(UpdateCheckResult::UpToDate {
            current: current_clean.to_string(),
            latest: best.info.version,
            channel,
        })
    }
}

fn fetch_url_text_blocking(url: &str, current_version: &str) -> anyhow::Result<String> {
    let ua = format!("Palm/{current_version}");

    // 1. Prefer curl (ships natively on macOS, Windows 10/11 System32, and most Linux distros).
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut curl_cmd = Command::new(curl_bin);
    #[cfg(windows)]
    curl_cmd.creation_flags(WIN_CREATE_NO_WINDOW);
    match curl_cmd
        .args([
            "-fsSL",
            "--max-time",
            "12",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: {ua}"),
            url,
        ])
        .output()
    {
        Ok(out) if out.status.success() => {
            return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            // Continue to fallback only if curl isn't usable; HTTP/network error should be returned.
            if !err.is_empty() {
                anyhow::bail!("请求更新服务器失败: {err}");
            }
            anyhow::bail!("请求更新服务器失败 (curl exit {})", out.status);
        }
        Err(_) => {}
    }

    // 2. Unix fallback: wget (available on minimal Alpine/Linux systems without curl).
    #[cfg(unix)]
    {
        if let Ok(out) = Command::new("wget")
            .args([
                "-qO-",
                "-T",
                "12",
                "--header=Accept: application/vnd.github+json",
                &format!("--header=User-Agent: {ua}"),
                url,
            ])
            .output()
        {
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
            }
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            anyhow::bail!("请求更新服务器失败: {err}");
        }
    }

    // 3. Windows fallback: PowerShell Invoke-WebRequest (URL passed via env var, zero injection risk).
    #[cfg(windows)]
    {
        if let Ok(out) = Command::new("powershell.exe")
            .creation_flags(WIN_CREATE_NO_WINDOW)
            .env("PALM_UPDATE_URL", url)
            .env("PALM_UPDATE_UA", &ua)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "$h=@{Accept='application/vnd.github+json';'User-Agent'=$env:PALM_UPDATE_UA}; (Invoke-WebRequest -UseBasicParsing -TimeoutSec 12 -Headers $h -Uri $env:PALM_UPDATE_URL).Content",
            ])
            .output()
        {
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
            }
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            anyhow::bail!("请求更新服务器失败: {err}");
        }
    }

    anyhow::bail!("未找到可用的 HTTPS 客户端（请确保系统已安装 curl）")
}

pub async fn check_for_updates(
    current_version: &str,
    channel: UpdateChannel,
    custom_source: &str,
) -> anyhow::Result<UpdateCheckResult> {
    let resolved = resolve_source(channel, custom_source)?;
    let cur = current_version.to_string();
    let platform_key = current_platform_asset_key();

    tokio::task::spawn_blocking(move || {
        let body = match fetch_url_text_blocking(&resolved.primary_url, &cur) {
            Ok(b) => b,
            Err(primary_err) => {
                if let Some(fb) = &resolved.fallback_url {
                    fetch_url_text_blocking(fb, &cur).map_err(|_| primary_err)?
                } else {
                    return Err(primary_err);
                }
            }
        };
        evaluate_releases_json(
            &body,
            &cur,
            channel,
            platform_key,
            resolved.mirror_prefix.as_deref(),
        )
    })
    .await
    .map_err(|e| anyhow::anyhow!("检查更新任务异常中断: {e}"))?
}

/// Format a concise multi-line update report for standalone terminal output.
pub fn format_terminal_report(result: &UpdateCheckResult) -> String {
    match result {
        UpdateCheckResult::UpToDate {
            current,
            latest,
            channel,
        } => {
            if current == latest {
                format!(
                    "✅ 已是最新版本 v{current}（更新渠道：{}）",
                    channel.label_zh()
                )
            } else {
                format!(
                    "✅ 已是最新（当前 v{current}，{}最新 v{latest}）",
                    channel.label_zh()
                )
            }
        }
        UpdateCheckResult::UpdateAvailable {
            current,
            channel,
            info,
        } => {
            let mut lines = vec![format!(
                "🆕 发现新版本 v{}（当前 v{} · {}渠道{}）",
                info.version,
                current,
                channel.label_zh(),
                if info.prerelease { " · 预发布" } else { "" }
            )];
            if let Some(dl) = &info.download_url {
                lines.push(format!("   下载地址: {dl}"));
            }
            lines.push(format!("   发布页面: {}", info.html_url));
            let preview: Vec<&str> = info
                .notes
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .take(4)
                .collect();
            if !preview.is_empty() {
                lines.push("   更新说明:".to_string());
                for l in preview {
                    lines.push(format!("     {l}"));
                }
            }
            lines.join("\n")
        }
    }
}

// ---------------------------------------------------------------------------
// Standalone Windows / Linux Self-Update Download, Verify, Stage & Restart
// ---------------------------------------------------------------------------

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
fn verify_executable_magic(path: &Path) -> anyhow::Result<()> {
    let bytes = std::fs::read(path)
        .map_err(|e| anyhow::anyhow!("无法读取解压后的程序文件 {}: {e}", path.display()))?;
    if bytes.len() < 1024 {
        anyhow::bail!("下载的程序文件异常过小（{} 字节）", bytes.len());
    }
    #[cfg(target_os = "windows")]
    {
        if !bytes.starts_with(b"MZ") {
            anyhow::bail!("下载的文件不是有效的 Windows 可执行文件 (PE)");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if !bytes.starts_with(b"\x7fELF") {
            anyhow::bail!("下载的文件不是有效的 Linux 可执行文件 (ELF)");
        }
    }
    Ok(())
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
fn download_file_blocking(url: &str, dest: &Path, current_version: &str) -> anyhow::Result<()> {
    let ua = format!("Palm/{current_version}");
    let curl_bin = if cfg!(windows) { "curl.exe" } else { "curl" };
    let mut curl = Command::new(curl_bin);
    #[cfg(windows)]
    curl.creation_flags(WIN_CREATE_NO_WINDOW);
    if let Ok(out) = curl
        .args([
            "-fsSL",
            "--max-time",
            "180",
            "-H",
            &format!("User-Agent: {ua}"),
            "-o",
            &dest.to_string_lossy(),
            url,
        ])
        .output()
    {
        if out.status.success() && dest.is_file() {
            return Ok(());
        }
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !err.is_empty() {
            anyhow::bail!("下载更新包失败: {err}");
        }
    }

    #[cfg(unix)]
    {
        if let Ok(out) = Command::new("wget")
            .args([
                "-q",
                "-T",
                "180",
                &format!("--header=User-Agent: {ua}"),
                "-O",
                &dest.to_string_lossy(),
                url,
            ])
            .output()
        {
            if out.status.success() && dest.is_file() {
                return Ok(());
            }
        }
    }

    #[cfg(windows)]
    {
        if let Ok(out) = Command::new("powershell.exe")
            .creation_flags(WIN_CREATE_NO_WINDOW)
            .env("PALM_DL_URL", url)
            .env("PALM_DL_OUT", dest)
            .env("PALM_DL_UA", &ua)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                "Invoke-WebRequest -UseBasicParsing -TimeoutSec 180 -Headers @{'User-Agent'=$env:PALM_DL_UA} -Uri $env:PALM_DL_URL -OutFile $env:PALM_DL_OUT",
            ])
            .output()
        {
            if out.status.success() && dest.is_file() {
                return Ok(());
            }
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            anyhow::bail!("下载更新包失败: {err}");
        }
    }

    anyhow::bail!("下载更新包失败：未找到可用的 HTTPS 下载工具")
}

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
fn find_extracted_binary(dir: &Path, expected_name: &str) -> Option<PathBuf> {
    let direct = dir.join(expected_name);
    if direct.is_file() {
        return Some(direct);
    }
    let rd = std::fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_extracted_binary(&p, expected_name) {
                return Some(found);
            }
        } else if p.file_name().and_then(|n| n.to_str()) == Some(expected_name) {
            return Some(p);
        }
    }
    None
}

/// Download, verify, stage, and schedule atomic binary replacement + relaunch on Windows / Linux.
/// Caller should immediately signal `hub.shutdown_tx` on `Ok(...)` so the staged script swaps cleanly.
pub async fn download_and_apply_update(
    info: UpdateInfo,
    current_version: &str,
) -> anyhow::Result<String> {
    #[cfg(target_os = "macos")]
    {
        let _ = (info, current_version);
        anyhow::bail!("macOS 请通过菜单栏 Palm.app 内置更新器一键安装重启");
    }

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    {
        let download_url = info
            .download_url
            .clone()
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
            .ok_or_else(|| anyhow::anyhow!("该版本未包含当前平台的可下载更新包，请前往发布页手动下载"))?;
        let target_ver = info.version.clone();
        let cur = current_version.to_string();

        tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
            let current_exe = std::env::current_exe()
                .map_err(|e| anyhow::anyhow!("无法定位当前程序路径: {e}"))?;
            let exe_dir = current_exe
                .parent()
                .ok_or_else(|| anyhow::anyhow!("无法定位当前程序所在目录"))?;

            // Verify install directory is writable before downloading.
            let probe = exe_dir.join(format!(".palm-update-probe-{}", std::process::id()));
            std::fs::write(&probe, b"ok").map_err(|e| {
                anyhow::anyhow!(
                    "当前安装目录无写入权限（{}）：{e}。请手动下载覆盖或以对应权限运行。",
                    exe_dir.display()
                )
            })?;
            let _ = std::fs::remove_file(&probe);

            let stage_dir = std::env::temp_dir().join(format!(
                "palm-update-{}-{}",
                std::process::id(),
                crate::config::unix_now_secs()
            ));
            let extract_dir = stage_dir.join("extracted");
            std::fs::create_dir_all(&extract_dir)?;

            let archive_name = if cfg!(windows) {
                if download_url.to_ascii_lowercase().ends_with(".exe") {
                    "palm-server.exe"
                } else {
                    "update.zip"
                }
            } else {
                "update.tar.gz"
            };
            let archive_path = stage_dir.join(archive_name);
            download_file_blocking(&download_url, &archive_path, &cur)?;

            let expected_bin = if cfg!(windows) {
                "palm-server.exe"
            } else {
                "palm-server"
            };
            let staged_bin = if archive_name == expected_bin {
                archive_path.clone()
            } else {
                #[cfg(target_os = "windows")]
                {
                    // Try built-in tar.exe first, then PowerShell Expand-Archive.
                    let tar_ok = Command::new("tar.exe")
                        .creation_flags(WIN_CREATE_NO_WINDOW)
                        .args([
                            "-xf",
                            &archive_path.to_string_lossy(),
                            "-C",
                            &extract_dir.to_string_lossy(),
                        ])
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !tar_ok {
                        let ps = Command::new("powershell.exe")
                            .creation_flags(WIN_CREATE_NO_WINDOW)
                            .env("PALM_ZIP", &archive_path)
                            .env("PALM_OUT", &extract_dir)
                            .args([
                                "-NoProfile",
                                "-NonInteractive",
                                "-WindowStyle",
                                "Hidden",
                                "-Command",
                                "Expand-Archive -Force -LiteralPath $env:PALM_ZIP -DestinationPath $env:PALM_OUT",
                            ])
                            .status()?;
                        if !ps.success() {
                            anyhow::bail!("解压 Windows 更新包失败");
                        }
                    }
                }
                #[cfg(target_os = "linux")]
                {
                    let tar = Command::new("tar")
                        .args([
                            "-xzf",
                            &archive_path.to_string_lossy(),
                            "-C",
                            &extract_dir.to_string_lossy(),
                        ])
                        .status()?;
                    if !tar.success() {
                        anyhow::bail!("解压 Linux 更新包失败 (tar exit {tar})");
                    }
                }
                find_extracted_binary(&extract_dir, expected_bin).ok_or_else(|| {
                    anyhow::anyhow!("更新包中未找到 {expected_bin}")
                })?
            };

            verify_executable_magic(&staged_bin)?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged_bin, std::fs::Permissions::from_mode(0o755))?;
            }

            let pid = std::process::id();
            let orig_args: Vec<String> = std::env::args()
                .skip(1)
                .filter(|a| a != "--apply-update" && a != "--check-update")
                .collect();

            #[cfg(target_os = "windows")]
            {
                let norm_exe = crate::desktop::normalize_local_path(&current_exe);
                let norm_staged = crate::desktop::normalize_local_path(&staged_bin);
                let norm_stage = crate::desktop::normalize_local_path(&stage_dir);
                let backup_exe = PathBuf::from(format!("{}.bak", norm_exe.display()));

                let script_path = norm_stage.join("apply-update.cmd");
                let mut relaunch_args: Vec<String> = orig_args
                    .into_iter()
                    .filter(|a| a != "--wait-bind")
                    .collect();
                relaunch_args.push("--wait-bind".into());
                let args_joined = relaunch_args
                    .iter()
                    .map(|a| format!("\"{}\"", a.replace('"', "\"\"")))
                    .collect::<Vec<_>>()
                    .join(" ");

                // Pass all paths via UTF-16 process environment variables (`PALM_UPD_*`) + `chcp 65001`
                // so Chinese usernames, spaces, and special batch characters never break self-update.
                // `ping -n 2 127.0.0.1` provides a real ~1s delay (works with redirected stdin).
                let script = format!(
                    "@echo off\r\n\
                     chcp 65001 >NUL\r\n\
                     setlocal\r\n\
                     for /L %%i in (1,1,20) do (\r\n\
                       tasklist /NH /FI \"PID eq {pid}\" 2>NUL | findstr /R /C:\" {pid} \" >NUL\r\n\
                       if errorlevel 1 goto :swap\r\n\
                       ping -n 2 127.0.0.1 >NUL\r\n\
                     )\r\n\
                     :swap\r\n\
                     if exist \"%PALM_UPD_BACKUP%\" del /F /Q \"%PALM_UPD_BACKUP%\" >NUL 2>&1\r\n\
                     for /L %%r in (1,1,5) do (\r\n\
                       move /Y \"%PALM_UPD_TARGET%\" \"%PALM_UPD_BACKUP%\" >NUL 2>&1\r\n\
                       if not errorlevel 1 goto :copy_new\r\n\
                       ping -n 2 127.0.0.1 >NUL\r\n\
                     )\r\n\
                     :copy_new\r\n\
                     copy /Y \"%PALM_UPD_STAGED%\" \"%PALM_UPD_TARGET%\" >NUL 2>&1\r\n\
                     if errorlevel 1 (\r\n\
                       if exist \"%PALM_UPD_BACKUP%\" move /Y \"%PALM_UPD_BACKUP%\" \"%PALM_UPD_TARGET%\" >NUL 2>&1\r\n\
                       exit /b 1\r\n\
                     )\r\n\
                     del /F /Q \"%PALM_UPD_BACKUP%\" >NUL 2>&1\r\n\
                     start \"\" \"%PALM_UPD_TARGET%\" {args_joined}\r\n\
                     start \"\" /B cmd.exe /C \"ping -n 2 127.0.0.1 >NUL & rmdir /S /Q \"\"%PALM_UPD_STAGE%\"\" >NUL 2>&1\"\r\n"
                );
                std::fs::write(&script_path, script)?;
                Command::new("cmd.exe")
                    .creation_flags(WIN_CREATE_NO_WINDOW | WIN_DETACHED_PROCESS)
                    .env("PALM_UPD_TARGET", &norm_exe)
                    .env("PALM_UPD_STAGED", &norm_staged)
                    .env("PALM_UPD_BACKUP", &backup_exe)
                    .env("PALM_UPD_STAGE", &norm_stage)
                    .args(["/C", &script_path.to_string_lossy()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?;
            }

            #[cfg(target_os = "linux")]
            {
                let script_path = stage_dir.join("apply-update.sh");
                let sh_quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
                let args_joined = orig_args
                    .iter()
                    .map(|a| sh_quote(a))
                    .collect::<Vec<_>>()
                    .join(" ");
                let target_q = sh_quote(&current_exe.to_string_lossy());
                let staged_q = sh_quote(&staged_bin.to_string_lossy());
                let stage_q = sh_quote(&stage_dir.to_string_lossy());
                let script = format!(
                    "#!/bin/sh\n\
                     set -eu\n\
                     PID={pid}\n\
                     TARGET={target_q}\n\
                     STAGED={staged_q}\n\
                     BACKUP=\"${{TARGET}}.bak\"\n\
                     i=0\n\
                     while kill -0 \"$PID\" 2>/dev/null && [ \"$i\" -lt 60 ]; do\n\
                       sleep 0.25\n\
                       i=$((i + 1))\n\
                     done\n\
                     cp \"$STAGED\" \"${{TARGET}}.new\"\n\
                     chmod 755 \"${{TARGET}}.new\"\n\
                     mv -f \"$TARGET\" \"$BACKUP\" 2>/dev/null || true\n\
                     if ! mv -f \"${{TARGET}}.new\" \"$TARGET\"; then\n\
                       mv -f \"$BACKUP\" \"$TARGET\" 2>/dev/null || true\n\
                       exit 1\n\
                     fi\n\
                     rm -f \"$BACKUP\" || true\n\
                     rm -rf {stage_q} || true\n\
                     nohup \"$TARGET\" {args_joined} >/dev/null 2>&1 &\n"
                );
                std::fs::write(&script_path, script)?;
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        &script_path,
                        std::fs::Permissions::from_mode(0o700),
                    );
                }
                Command::new("nohup")
                    .args(["/bin/sh", &script_path.to_string_lossy()])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .or_else(|_| {
                        Command::new("/bin/sh")
                            .arg(&script_path)
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn()
                    })?;
            }

            Ok(format!("已下载并校验 v{target_ver}，正在自动替换并重启 Palm…"))
        })
        .await
        .map_err(|e| anyhow::anyhow!("执行自动更新任务异常: {e}"))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_ordering_follows_spec() {
        let v = |s: &str| SemVer::parse(s).unwrap();
        assert!(v("v2.1.0") > v("2.0.1"));
        assert!(v("2.2.0") > v("2.2.0-rc.1"));
        assert!(v("2.2.0-rc.1") > v("2.2.0-beta.10"));
        assert!(v("2.2.0-beta.10") > v("2.2.0-beta.2"));
        assert!(v("2.2.0-beta.2") > v("2.2.0-alpha.9"));
        assert!(v("2.2.0-alpha.1") > v("2.1.9"));
        assert_eq!(v("v2.1.0+build.123"), v("2.1.0"));
        assert!(SemVer::parse("not-a-version").is_none());
    }

    #[test]
    fn channel_filters_prereleases_on_stable_and_includes_on_beta() {
        let json = r#"[
          {
            "tag_name": "v2.2.0-beta.1",
            "draft": false,
            "prerelease": true,
            "body": "Beta preview",
            "html_url": "https://github.com/dastuer/palm/releases/tag/v2.2.0-beta.1",
            "assets": [
              {
                "name": "palm-server-v2.2.0-beta.1-linux-x86_64.tar.gz",
                "browser_download_url": "https://github.com/dastuer/palm/releases/download/v2.2.0-beta.1/palm-server-v2.2.0-beta.1-linux-x86_64.tar.gz",
                "size": 1900000
              }
            ]
          },
          {
            "tag_name": "v2.1.0",
            "draft": false,
            "prerelease": false,
            "body": "Stable release",
            "html_url": "https://github.com/dastuer/palm/releases/tag/v2.1.0",
            "assets": [
              {
                "name": "palm-server-v2.1.0-linux-x86_64.tar.gz",
                "browser_download_url": "https://github.com/dastuer/palm/releases/download/v2.1.0/palm-server-v2.1.0-linux-x86_64.tar.gz",
                "size": 2000000
              }
            ]
          }
        ]"#;

        let stable =
            evaluate_releases_json(json, "2.1.0", UpdateChannel::Stable, "linux_x86_64", None)
                .unwrap();
        assert!(matches!(
            stable,
            UpdateCheckResult::UpToDate { ref latest, .. } if latest == "2.1.0"
        ));

        let beta = evaluate_releases_json(
            json,
            "2.1.0",
            UpdateChannel::Beta,
            "linux_x86_64",
            Some("https://ghfast.top/"),
        )
        .unwrap();
        match beta {
            UpdateCheckResult::UpdateAvailable { info, .. } => {
                assert_eq!(info.version, "2.2.0-beta.1");
                assert!(info.prerelease);
                assert_eq!(
                    info.download_url.as_deref(),
                    Some(
                        "https://ghfast.top/https://github.com/dastuer/palm/releases/download/v2.2.0-beta.1/palm-server-v2.2.0-beta.1-linux-x86_64.tar.gz"
                    )
                );
            }
            other => panic!("expected UpdateAvailable, got {other:?}"),
        }
    }

    #[test]
    fn custom_manifest_json_and_source_resolution_work() {
        let manifest = r#"{
          "stable": {
            "version": "2.2.0",
            "notes": "Stable notes",
            "url": "https://example.com/releases/2.2.0",
            "assets": {
              "windows_x86_64": "https://cdn.example.com/palm-server-v2.2.0-windows-x86_64.zip"
            }
          },
          "beta": {
            "version": "2.3.0-beta.1",
            "notes": "Beta notes",
            "url": "https://example.com/releases/2.3.0-beta.1",
            "assets": {
              "windows_x86_64": "https://cdn.example.com/palm-server-v2.3.0-beta.1-windows-x86_64.zip"
            }
          }
        }"#;

        let res = evaluate_releases_json(
            manifest,
            "2.1.0",
            UpdateChannel::Stable,
            "windows_x86_64",
            None,
        )
        .unwrap();
        match res {
            UpdateCheckResult::UpdateAvailable { info, .. } => {
                assert_eq!(info.version, "2.2.0");
                assert_eq!(
                    info.download_url.as_deref(),
                    Some("https://cdn.example.com/palm-server-v2.2.0-windows-x86_64.zip")
                );
            }
            other => panic!("expected UpdateAvailable, got {other:?}"),
        }

        let mirror = resolve_source(UpdateChannel::Stable, "https://ghfast.top").unwrap();
        assert_eq!(mirror.mirror_prefix.as_deref(), Some("https://ghfast.top/"));
        assert_eq!(mirror.primary_url, GITHUB_LATEST_URL);

        let feed = resolve_source(UpdateChannel::Beta, "https://cdn.example.com/updates.json").unwrap();
        assert_eq!(feed.primary_url, "https://cdn.example.com/updates.json");
        assert!(feed.mirror_prefix.is_none());

        assert!(resolve_source(UpdateChannel::Stable, "ftp://invalid.example").is_err());
    }
}
