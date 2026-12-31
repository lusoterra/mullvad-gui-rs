//! Linux desktop integration: `.desktop` entry discovery (split tunneling app
//! list + autostart), launching excluded apps through `mullvad-exclude`,
//! locating helper binaries shipped with the daemon package, opening URLs,
//! and single-instance activation over a Unix socket.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A launchable desktop application found in XDG applications directories.
#[derive(Debug, Clone)]
pub struct DesktopApp {
    /// `.desktop` file id (basename without extension), used for dedup.
    pub id: String,
    pub name: String,
    pub exec: String,
    /// Icon name or absolute path from the `Icon=` key.
    pub icon: Option<String>,
    /// Resolved icon file (png/svg) if found on disk.
    pub icon_path: Option<PathBuf>,
    pub path: PathBuf,
}

fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join(".local/share"));
    }
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join(".local/share"))
                .unwrap_or_default()
        });
    if !dirs.contains(&data_home) {
        dirs.push(data_home);
    }
    let dirs_env = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for d in dirs_env.split(':') {
        if !d.is_empty() {
            dirs.push(PathBuf::from(d));
        }
    }
    // Flatpak exports (per-user and system).
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/flatpak/exports/share"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    dirs
}

fn parse_desktop_file(path: &Path) -> Option<HashMap<String, String>> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut map = HashMap::new();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            map.entry(k.trim().to_string())
                .or_insert_with(|| v.trim().to_string());
        }
    }
    if map.get("Type").map(|s| s.as_str()) != Some("Application") {
        return None;
    }
    if map.get("NoDisplay").map(|s| s.eq_ignore_ascii_case("true")) == Some(true)
        || map.get("Hidden").map(|s| s.eq_ignore_ascii_case("true")) == Some(true)
    {
        return None;
    }
    Some(map)
}

fn resolve_icon(icon: &str) -> Option<PathBuf> {
    let p = Path::new(icon);
    if p.is_absolute() && p.exists() {
        return Some(p.to_path_buf());
    }
    // Search hicolor theme locations (subset of the icon theme spec, enough
    // for a settings list).
    let mut bases: Vec<PathBuf> = xdg_data_dirs();
    bases.push(PathBuf::from("/usr/share/pixmaps"));
    for base in &bases {
        for size in ["48x48", "64x64", "128x128", "256x256", "scalable"] {
            for ext in ["png", "svg"] {
                let cand = base
                    .join("icons/hicolor")
                    .join(size)
                    .join("apps")
                    .join(format!("{icon}.{ext}"));
                if cand.exists() {
                    return Some(cand);
                }
            }
        }
        let pixmap = base.join("pixmaps").join(format!("{icon}.png"));
        if pixmap.exists() {
            return Some(pixmap);
        }
    }
    None
}

/// All user-visible applications from `.desktop` entries (first dir wins,
/// matching XDG precedence), sorted by localized name.
pub fn list_desktop_apps() -> Vec<DesktopApp> {
    let mut by_id: HashMap<String, DesktopApp> = HashMap::new();
    for dir in xdg_data_dirs() {
        let apps_dir = dir.join("applications");
        let Ok(entries) = std::fs::read_dir(&apps_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_string();
            if by_id.contains_key(&id) {
                continue;
            }
            let Some(map) = parse_desktop_file(&path) else {
                continue;
            };
            let (Some(name), Some(exec)) = (map.get("Name"), map.get("Exec")) else {
                continue;
            };
            let icon = map.get("Icon").cloned();
            by_id.insert(
                id.clone(),
                DesktopApp {
                    id,
                    name: name.clone(),
                    exec: exec.clone(),
                    icon_path: icon.as_deref().and_then(resolve_icon),
                    icon,
                    path,
                },
            );
        }
    }
    let mut apps: Vec<DesktopApp> = by_id.into_values().collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

/// Split an `Exec=` line into argv, honoring single/double quotes, and drop
/// field codes (`%f`, `%U`, …) like the Electron app does.
pub fn split_exec(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut has_cur = false;
    for ch in exec.chars() {
        if escaped {
            cur.push(ch);
            has_cur = true;
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => {
                in_single = !in_single;
                has_cur = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_cur = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_cur {
                    args.push(std::mem::take(&mut cur));
                    has_cur = false;
                }
            }
            c => {
                cur.push(c);
                has_cur = true;
            }
        }
    }
    if has_cur {
        args.push(cur);
    }
    args.retain(|a| {
        !(a.len() > 1 && a.starts_with('%') && a.chars().nth(1).unwrap().is_ascii_alphabetic())
    });
    // Field codes can also be embedded (e.g. `--flag=%f`); strip only the
    // standalone tokens above, matching upstream behavior closely enough.
    args
}

/// Launch an app excluded from the tunnel via the daemon's `mullvad-exclude`
/// helper, exactly like the Electron app. Returns Err(message) on failure
/// (spawn failure or the process dying immediately).
pub fn launch_excluded(app: &DesktopApp) -> Result<(), String> {
    let argv = split_exec(&app.exec);
    let (prog, rest) = argv
        .split_first()
        .ok_or_else(|| format!("{}: empty Exec", app.name))?;
    let bin = find_bin("mullvad-exclude").ok_or("mullvad-exclude not found")?;
    let mut cmd = Command::new(bin);
    cmd.arg(prog).args(rest);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to launch {}: {e}", app.name))?;
    // Mirror upstream: if it is still alive after 200 ms, assume success so
    // we can close the stderr pipe without blocking the UI.
    std::thread::sleep(std::time::Duration::from_millis(200));
    match child.try_wait() {
        Ok(Some(_status)) => {
            let mut err_text = String::new();
            if let Some(mut stderr) = child.stderr.take() {
                let _ = stderr.read_to_string(&mut err_text);
            }
            if err_text.contains("ENOENT") || err_text.contains("Failed to launch") {
                Err(format!("Failed to launch {}: {err_text}", app.name)
                    .trim()
                    .to_string())
            } else {
                Err(format!("{} exited immediately", app.name))
            }
        }
        Ok(None) => Ok(()),
        Err(e) => Err(format!("Failed to launch {}: {e}", app.name)),
    }
}

/// Find a helper binary shipped with the Mullvad daemon package.
pub fn find_bin(name: &str) -> Option<PathBuf> {
    // Next to our own executable first (dev builds, tarballs).
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let cand = dir.join(name);
        if cand.exists() {
            return Some(cand);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in path_var.split(':') {
            let cand = Path::new(dir).join(name);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    for dir in ["/usr/bin", "/usr/local/bin", "/opt/Mullvad VPN"] {
        let cand = Path::new(dir).join(name);
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

/// Collect and send a problem report using the daemon package's
/// `mullvad-problem-report` tool, mirroring the Electron app's flow.
/// Returns (report id, log file path). Blocking: call off the UI thread.
pub fn send_problem_report(email: &str, message: &str) -> Result<(String, PathBuf), String> {
    let bin = find_bin("mullvad-problem-report")
        .ok_or_else(|| "mullvad-problem-report binary not found".to_string())?;
    let id = uuid::Uuid::new_v4().to_string();
    let report_path = std::env::temp_dir().join(format!("{id}.log"));

    let collect = Command::new(&bin)
        .args(["collect", "--output"])
        .arg(&report_path)
        .args(["--redact", email])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to run mullvad-problem-report collect: {e}"))?;
    if !collect.status.success() {
        return Err(format!(
            "Log collection failed: {}",
            String::from_utf8_lossy(&collect.stderr).trim()
        ));
    }

    let send = Command::new(&bin)
        .args(["send", "--email", email, "--message", message, "--report"])
        .arg(&report_path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to run mullvad-problem-report send: {e}"))?;
    if !send.status.success() {
        return Err(format!(
            "Sending failed: {}",
            String::from_utf8_lossy(&send.stderr).trim()
        ));
    }
    Ok((id, report_path))
}

pub fn open_url(url: &str) {
    let _ = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn open_path(path: &Path) {
    let _ = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

// ---------- Autostart ----------

fn autostart_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"));
    base.join("autostart")
}

/// The autostart entry the Electron app manages. We deliberately keep the
/// same file (and symlink-to-installed-entry mechanism) for compatibility.
fn autostart_path() -> PathBuf {
    autostart_dir().join("mullvad-vpn.desktop")
}

pub fn autostart_enabled() -> bool {
    autostart_path().exists()
}

/// Find our installed `.desktop` entry (either name) in XDG data dirs.
fn installed_desktop_entry() -> Option<PathBuf> {
    for dir in xdg_data_dirs() {
        for name in ["mullvad-gui-rs.desktop", "mullvad-vpn.desktop"] {
            let cand = dir.join("applications").join(name);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    None
}

pub fn set_autostart(enabled: bool) -> std::io::Result<()> {
    let target = autostart_path();
    if enabled {
        std::fs::create_dir_all(target.parent().unwrap())?;
        if target.exists() || target.symlink_metadata().is_ok() {
            let _ = std::fs::remove_file(&target);
        }
        match installed_desktop_entry() {
            Some(entry) => symlink(&entry, &target)?,
            None => {
                // Dev build / unpackaged: write a direct entry.
                let exe =
                    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("mullvad-gui-rs"));
                let body = format!(
                    "[Desktop Entry]\nType=Application\nName=Mullvad VPN\nExec={} --minimized\nIcon=mullvad-vpn\nTerminal=false\nCategories=Network;\nX-GNOME-Autostart-enabled=true\n",
                    exe.display()
                );
                std::fs::write(&target, body)?;
            }
        }
    } else {
        let _ = std::fs::remove_file(&target);
    }
    Ok(())
}

// ---------- Single instance ----------

pub struct SingleInstance {
    _lock_file: std::fs::File,
    socket_path: PathBuf,
}

impl SingleInstance {
    fn runtime_dir() -> PathBuf {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| std::env::temp_dir())
    }

    /// Try to become the primary instance. On success returns the guard;
    /// the caller passes `on_activate` a callback invoked (from a background
    /// thread) when a second instance asks to show the window.
    pub fn acquire<F>(on_activate: F) -> Option<Self>
    where
        F: Fn() + Send + Sync + 'static,
    {
        let dir = Self::runtime_dir();
        let lock_path = dir.join("mullvad-gui-rs.lock");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .open(&lock_path)
            .ok()?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            // Another instance is running: tell it to show its window.
            let sock = dir.join("mullvad-gui-rs.sock");
            if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(&sock) {
                let _ = stream.write_all(b"activate\n");
            }
            return None;
        }
        let socket_path = dir.join("mullvad-gui-rs.sock");
        let _ = std::fs::remove_file(&socket_path);
        let listener = std::os::unix::net::UnixListener::bind(&socket_path).ok()?;
        let on_activate = std::sync::Arc::new(on_activate);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stream.is_ok() {
                    on_activate();
                }
            }
        });
        Some(Self {
            _lock_file: file,
            socket_path,
        })
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

use std::os::unix::io::AsRawFd;
