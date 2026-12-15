//! Cross-platform desktop OS integration for Windows, Linux, and macOS:
//! - Launch at login (`autostart`): Win32 HKCU Run / Linux XDG autostart
//! - File manager right-click / share integration: Win32 HKCU Explorer context menu /
//!   Linux `.desktop` + Dolphin ServiceMenu + Nautilus script / macOS Finder Share Extension
//! - Native open URL / open file / reveal in Explorer / File Manager / Finder
//! - Native multi-file & folder picker dialogs (zero extra GUI/C crate dependencies)
//! - Desktop notifications (Linux `notify-send`; Windows handled via `tray_win` balloon)
//! - Local admin loopback session discovery file (`admin-session.json`, mode 0600 on Unix)

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;
#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::Shell::ShellExecuteW;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[cfg(target_os = "windows")]
fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------
// Local Admin Loopback Session Discovery (supports `--send` on Windows & Linux)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminSessionFile {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn admin_session_path(cfg_path: &Path) -> PathBuf {
    cfg_path
        .parent()
        .map(|p| p.join("admin-session.json"))
        .unwrap_or_else(|| PathBuf::from("palm-admin-session.json"))
}

pub fn write_admin_session(cfg_path: &Path, info: &AdminSessionFile) -> anyhow::Result<()> {
    let path = admin_session_path(cfg_path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let raw = serde_json::to_string(info)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, raw)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn read_admin_session(cfg_path: &Path) -> Option<AdminSessionFile> {
    let path = admin_session_path(cfg_path);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn remove_admin_session(cfg_path: &Path) {
    let path = admin_session_path(cfg_path);
    let _ = std::fs::remove_file(path);
}

// ---------------------------------------------------------------------------
// Autostart (Launch at Login)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
const WIN_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(target_os = "windows")]
const WIN_RUN_VALUE: &str = "Palm";

pub fn is_autostart_enabled() -> bool {
    #[cfg(target_os = "windows")]
    {
        let subkey = wide_nul(WIN_RUN_SUBKEY);
        let name = wide_nul(WIN_RUN_VALUE);
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey)
                != ERROR_SUCCESS
            {
                return false;
            }
            let mut ty: u32 = 0;
            let mut len: u32 = 0;
            let rc = RegQueryValueExW(
                hkey,
                name.as_ptr(),
                std::ptr::null(),
                &mut ty,
                std::ptr::null_mut(),
                &mut len,
            );
            RegCloseKey(hkey);
            return rc == ERROR_SUCCESS && len > 2;
        }
    }

    #[cfg(target_os = "linux")]
    {
        return linux_autostart_file().map(|p| p.exists()).unwrap_or(false);
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

pub fn set_autostart(enabled: bool) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let subkey = wide_nul(WIN_RUN_SUBKEY);
        let name = wide_nul(WIN_RUN_VALUE);
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            );
            if rc != ERROR_SUCCESS {
                anyhow::bail!("无法写入注册表启动项 (code {rc})");
            }
            let res = if enabled {
                let exe = std::env::current_exe()?;
                let cmd = format!("\"{}\" --headless", exe.display());
                let w = wide_nul(&cmd);
                let bytes = std::slice::from_raw_parts(w.as_ptr() as *const u8, w.len() * 2);
                let set_rc = RegSetValueExW(
                    hkey,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                );
                if set_rc != ERROR_SUCCESS {
                    Err(anyhow::anyhow!("设置开机自启失败 (code {set_rc})"))
                } else {
                    Ok(())
                }
            } else {
                let _ = RegDeleteValueW(hkey, name.as_ptr());
                Ok(())
            };
            RegCloseKey(hkey);
            return res;
        }
    }

    #[cfg(target_os = "linux")]
    {
        let file = linux_autostart_file()
            .ok_or_else(|| anyhow::anyhow!("无法定位 ~/.config/autostart 目录"))?;
        if enabled {
            let exe = std::env::current_exe()?;
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let content = format!(
                "[Desktop Entry]\n\
                 Type=Application\n\
                 Name=Palm\n\
                 Comment=Palm v2 无线触控板与文件互传服务端\n\
                 Exec=\"{}\" --headless\n\
                 Icon=input-touchpad\n\
                 Terminal=false\n\
                 X-GNOME-Autostart-enabled=true\n",
                exe.display()
            );
            std::fs::write(&file, content)?;
        } else if file.exists() {
            let _ = std::fs::remove_file(&file);
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = enabled;
        anyhow::bail!("macOS 请在 Palm 菜单栏偏好设置中切换开机自启")
    }
}

#[cfg(target_os = "linux")]
fn linux_autostart_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join("palm.desktop"))
}

// ---------------------------------------------------------------------------
// File Manager Right-Click / Share Entry Integration
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
const WIN_SHELL_KEY: &str = "Software\\Classes\\*\\shell\\PalmSendToPhone";
#[cfg(target_os = "windows")]
const WIN_SHELL_CMD_KEY: &str = "Software\\Classes\\*\\shell\\PalmSendToPhone\\command";

pub fn is_share_entry_installed() -> bool {
    #[cfg(target_os = "windows")]
    {
        let subkey = wide_nul(WIN_SHELL_CMD_KEY);
        let mut hkey: HKEY = std::ptr::null_mut();
        unsafe {
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey)
                == ERROR_SUCCESS
            {
                RegCloseKey(hkey);
                return true;
            }
        }
        return false;
    }

    #[cfg(target_os = "linux")]
    {
        return linux_data_home()
            .map(|d| d.join("applications/palm-send.desktop").exists())
            .unwrap_or(false);
    }

    #[cfg(target_os = "macos")]
    {
        return Path::new("/Applications/Palm.app/Contents/PlugIns/PalmShare.appex").exists();
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        false
    }
}

pub fn install_share_entry() -> anyhow::Result<String> {
    #[cfg(target_os = "macos")]
    {
        let app_path = "/Applications/Palm.app";
        let ext_path = "/Applications/Palm.app/Contents/PlugIns/PalmShare.appex";
        if Path::new(ext_path).exists() {
            let _ = Command::new(
                "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
            )
            .args(["-f", app_path])
            .status();
            let _ = Command::new("pluginkit").args(["-a", ext_path]).status();
            let _ = Command::new("pluginkit")
                .args(["-e", "use", "-i", "io.palm.macos.share"])
                .status();
            let _ = Command::new("/System/Library/CoreServices/pbs")
                .arg("-update")
                .status();
            return Ok(
                "已在访达注册共享入口：「共享 → 发送到手机 (Palm)」与「服务 → 通过 Palm 发送到手机」"
                    .into(),
            );
        }
        anyhow::bail!("未在 /Applications/Palm.app 找到 PalmShare.appex，请先构建并安装 Palm.app");
    }

    #[cfg(target_os = "windows")]
    {
        let exe = std::env::current_exe()?;
        let label = "发送到手机 (Palm)";
        let icon = format!("\"{}\",0", exe.display());
        let cmd = format!("\"{}\" --send \"%1\"", exe.display());

        win_reg_set_sz(WIN_SHELL_KEY, None, label)?;
        win_reg_set_sz(WIN_SHELL_KEY, Some("Icon"), &icon)?;
        win_reg_set_sz(WIN_SHELL_CMD_KEY, None, &cmd)?;

        return Ok("已在 Windows 资源管理器注册右键菜单：「发送到手机 (Palm)」".into());
    }

    #[cfg(target_os = "linux")]
    {
        let exe = std::env::current_exe()?;
        let data_home =
            linux_data_home().ok_or_else(|| anyhow::anyhow!("无法定位 ~/.local/share"))?;
        let apps_dir = data_home.join("applications");
        std::fs::create_dir_all(&apps_dir)?;
        let desktop_file = apps_dir.join("palm-send.desktop");
        let content = format!(
            "[Desktop Entry]\n\
             Type=Application\n\
             Name=发送到手机 (Palm)\n\
             Comment=通过 Palm 局域网发送文件到手机\n\
             Exec=\"{}\" --send %F\n\
             Icon=document-send\n\
             Terminal=false\n\
             NoDisplay=true\n\
             MimeType=application/octet-stream;image/*;video/*;audio/*;text/*;application/pdf;application/zip;\n",
            exe.display()
        );
        std::fs::write(&desktop_file, content)?;
        let _ = Command::new("update-desktop-database")
            .arg(&apps_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        // Optional KDE Dolphin ServiceMenu integration
        let kde_dir = data_home.join("kio/servicemenus");
        if data_home.join("kio").exists() || std::env::var_os("KDE_FULL_SESSION").is_some() {
            if std::fs::create_dir_all(&kde_dir).is_ok() {
                let kde_file = kde_dir.join("palm-send.desktop");
                let kde_content = format!(
                    "[Desktop Entry]\n\
                     Type=Service\n\
                     MimeType=all/allfiles;\n\
                     Actions=PalmSend;\n\n\
                     [Desktop Action PalmSend]\n\
                     Name=发送到手机 (Palm)\n\
                     Icon=document-send\n\
                     Exec=\"{}\" --send %F\n",
                    exe.display()
                );
                let _ = std::fs::write(&kde_file, kde_content);
            }
        }

        // Optional GNOME Nautilus script integration
        let nautilus_dir = data_home.join("nautilus/scripts");
        if data_home.join("nautilus").exists() {
            if std::fs::create_dir_all(&nautilus_dir).is_ok() {
                let script_path = nautilus_dir.join("发送到手机 (Palm)");
                let script = format!(
                    "#!/bin/sh\nexec \"{}\" --send \"$@\"\n",
                    exe.display()
                );
                if std::fs::write(&script_path, script).is_ok() {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(
                        &script_path,
                        std::fs::Permissions::from_mode(0o755),
                    );
                }
            }
        }

        return Ok(format!(
            "已在 Linux 文件管理器注册共享入口: {}",
            desktop_file.display()
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        Ok("当前平台无需注册".into())
    }
}

pub fn uninstall_share_entry() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        let subkey = wide_nul(WIN_SHELL_KEY);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
        }
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(data_home) = linux_data_home() {
            let apps_dir = data_home.join("applications");
            let _ = std::fs::remove_file(apps_dir.join("palm-send.desktop"));
            let _ = std::fs::remove_file(data_home.join("kio/servicemenus/palm-send.desktop"));
            let _ = std::fs::remove_file(data_home.join("nautilus/scripts/发送到手机 (Palm)"));
            let _ = Command::new("update-desktop-database")
                .arg(&apps_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
fn win_reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> anyhow::Result<()> {
    let subkey_w = wide_nul(subkey);
    let val_w = value_name.map(wide_nul);
    let data_w = wide_nul(data);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey_w.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if rc != ERROR_SUCCESS {
            anyhow::bail!("创建注册表键失败 (code {rc})");
        }
        let bytes = std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2);
        let set_rc = RegSetValueExW(
            hkey,
            val_w.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null()),
            0,
            REG_SZ,
            bytes.as_ptr(),
            bytes.len() as u32,
        );
        RegCloseKey(hkey);
        if set_rc != ERROR_SUCCESS {
            anyhow::bail!("写入注册表值失败 (code {set_rc})");
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

// ---------------------------------------------------------------------------
// Open URL, Open File/Dir, Reveal in Explorer/File Manager, Native Pickers
// ---------------------------------------------------------------------------

pub fn open_url_in_browser(url: &str) -> anyhow::Result<()> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        anyhow::bail!("仅支持打开 http/https 链接");
    }
    #[cfg(target_os = "windows")]
    {
        let op = wide_nul("open");
        let target = wide_nul(trimmed);
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            ) as isize
        };
        if rc <= 32 {
            anyhow::bail!("打开浏览器失败 (ShellExecute code {rc})");
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        spawn_reaped(Command::new("open").arg(trimmed))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        spawn_reaped(Command::new("xdg-open").arg(trimmed))?;
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        anyhow::bail!("unsupported platform")
    }
}

pub fn open_path(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        anyhow::bail!("路径不存在: {}", path.display());
    }
    #[cfg(target_os = "windows")]
    {
        let op = wide_nul("open");
        let target = wide_nul(&path.display().to_string());
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            ) as isize
        };
        if rc <= 32 {
            anyhow::bail!("打开路径失败 (code {rc})");
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        spawn_reaped(Command::new("open").arg(path))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        spawn_reaped(Command::new("xdg-open").arg(path))?;
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        anyhow::bail!("unsupported platform")
    }
}

pub fn reveal_in_file_manager(path: &Path) -> anyhow::Result<()> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            if parent.exists() {
                return open_path(parent);
            }
        }
        anyhow::bail!("文件不存在: {}", path.display());
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("explorer.exe");
        cmd.creation_flags(CREATE_NO_WINDOW)
            .arg(format!("/select,{}", path.display()));
        spawn_reaped(&mut cmd)?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        spawn_reaped(Command::new("open").arg("-R").arg(path))?;
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let file_uri = format!("file://{}", percent_encode_path(&canonical.to_string_lossy()));
        let shown = Command::new("dbus-send")
            .args([
                "--session",
                "--dest=org.freedesktop.FileManager1",
                "--type=method_call",
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1.ShowItems",
                &format!("array:string:{file_uri}"),
                "string:",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !shown {
            let parent = canonical.parent().unwrap_or(&canonical);
            spawn_reaped(Command::new("xdg-open").arg(parent))?;
        }
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        anyhow::bail!("unsupported platform")
    }
}

pub fn pick_files_native() -> anyhow::Result<Vec<PathBuf>> {
    #[cfg(target_os = "windows")]
    {
        let script = "\
            [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
            Add-Type -AssemblyName System.Windows.Forms; \
            $d = New-Object System.Windows.Forms.OpenFileDialog; \
            $d.Title = '选择要发送到手机的文件 (Palm)'; \
            $d.Multiselect = $true; \
            if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { \
                $d.FileNames | ForEach-Object { Write-Output $_ } \
            }";
        let out = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-STA",
                "-Command",
                script,
            ])
            .output()?;
        if !out.status.success() {
            anyhow::bail!("打开系统文件选择器失败");
        }
        let paths = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(PathBuf::from)
            .collect();
        return Ok(paths);
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--multiple",
                "--separator=\n",
                "--title=选择要发送到手机的文件 (Palm)",
            ])
            .output()
        {
            if out.status.success() {
                let paths = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from)
                    .collect();
                return Ok(paths);
            }
            // Exit 1 in zenity means user clicked Cancel.
            return Ok(Vec::new());
        }
        if let Ok(out) = Command::new("kdialog")
            .args([
                "--getopenfilename",
                "--multiple",
                "--separate-output",
                ".",
            ])
            .output()
        {
            if out.status.success() {
                let paths = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(PathBuf::from)
                    .collect();
                return Ok(paths);
            }
            return Ok(Vec::new());
        }
        anyhow::bail!("未找到 zenity 或 kdialog（也可直接将文件拖入上方发送区）");
    }

    #[cfg(target_os = "macos")]
    {
        let out = Command::new("osascript")
            .args([
                "-e",
                "set fs to choose file with prompt \"选择要发送到手机的文件\" with multiple selections allowed",
                "-e",
                "set out to \"\"",
                "-e",
                "repeat with f in fs",
                "-e",
                "set out to out & POSIX path of f & linefeed",
                "-e",
                "end repeat",
                "-e",
                "return out",
            ])
            .output()?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let paths = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(PathBuf::from)
            .collect();
        return Ok(paths);
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Ok(Vec::new())
    }
}

pub fn pick_folder_native() -> anyhow::Result<Option<PathBuf>> {
    #[cfg(target_os = "windows")]
    {
        let script = "\
            [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; \
            Add-Type -AssemblyName System.Windows.Forms; \
            $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
            $d.Description = '选择手机发来文件的保存目录 (Palm)'; \
            if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { \
                Write-Output $d.SelectedPath \
            }";
        let out = Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-STA",
                "-Command",
                script,
            ])
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok(if s.is_empty() { None } else { Some(PathBuf::from(s)) });
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title=选择文件保存目录 (Palm)",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Ok(if s.is_empty() { None } else { Some(PathBuf::from(s)) });
            }
            return Ok(None);
        }
        if let Ok(out) = Command::new("kdialog")
            .args(["--getexistingdirectory", "."])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Ok(if s.is_empty() { None } else { Some(PathBuf::from(s)) });
            }
            return Ok(None);
        }
        anyhow::bail!("未找到 zenity 或 kdialog，请直接输入目录路径");
    }

    #[cfg(target_os = "macos")]
    {
        let out = Command::new("osascript")
            .args(["-e", "POSIX path of (choose folder with prompt \"选择文件保存目录\")"])
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Ok(if s.is_empty() { None } else { Some(PathBuf::from(s)) });
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Ok(None)
    }
}

/// Best-effort native desktop notification on Linux (`notify-send`).
/// Windows uses native tray balloon notifications in `tray_win.rs`.
#[cfg(target_os = "linux")]
pub fn send_desktop_notification(title: &str, body: &str) {
    let mut cmd = Command::new("notify-send");
    cmd.args(["-a", "Palm", "-i", "input-touchpad", title, body]);
    let _ = spawn_reaped(&mut cmd);
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn spawn_reaped(cmd: &mut Command) -> anyhow::Result<()> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = std::thread::Builder::new()
        .name("palm-child-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

#[cfg(target_os = "linux")]
fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}
