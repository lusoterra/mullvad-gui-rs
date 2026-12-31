//! Per-user GUI settings, persisted to the exact same file the Electron app
//! uses (`$XDG_CONFIG_HOME/Mullvad VPN/gui_settings.json`) with the same field
//! names, so the two GUIs can be swapped without losing preferences.
//! Unknown fields are preserved verbatim on save.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiSettings {
    #[serde(rename = "preferredLocale")]
    pub preferred_locale: String,
    #[serde(rename = "enableSystemNotifications")]
    pub enable_system_notifications: bool,
    /// GUI-only auto-connect preference. The Electron app promotes this to the
    /// daemon `auto_connect` setting only while autostart is enabled; we
    /// mirror that behavior in the onboarding toggles.
    #[serde(rename = "autoConnect")]
    pub auto_connect: bool,
    #[serde(rename = "monochromaticIcon")]
    pub monochromatic_icon: bool,
    #[serde(rename = "startMinimized")]
    pub start_minimized: bool,
    #[serde(rename = "unpinnedWindow")]
    pub unpinned_window: bool,
    #[serde(rename = "browsedForSplitTunnelingApplications")]
    pub browsed_for_split_tunneling_applications: Vec<String>,
    #[serde(rename = "changelogDisplayedForVersion")]
    pub changelog_displayed_for_version: String,
    #[serde(rename = "updateDismissedForVersion")]
    pub update_dismissed_for_version: String,
    #[serde(rename = "settingsMigrationNotificationDismissedForVersion")]
    pub settings_migration_notification_dismissed_for_version: String,
    #[serde(rename = "completedSettingsMigrations")]
    pub completed_settings_migrations: Vec<String>,
    #[serde(rename = "animateMap")]
    pub animate_map: bool,
    /// 3D globe map (default). When false, the classic flat 2D map is used
    /// (fallback for slow machines). Own setting; the Electron app has no
    /// equivalent, so it stays unknown-field-compatible both ways.
    #[serde(rename = "use3dGlobe")]
    pub use_3d_globe: bool,
    /// Last GeoIP location reported while disconnected (the user's real
    /// location), persisted so the hop arc and the disconnected marker
    /// work even when the app launches already connected. Mirrors
    /// Android's last-known disconnected location.
    #[serde(rename = "lastKnownLocation")]
    pub last_known_location: Option<(f64, f64)>,

    /// Any fields we do not model yet, kept so a downgrade to the Electron
    /// app (or a future version of this one) does not lose data.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            preferred_locale: "system".into(),
            enable_system_notifications: true,
            auto_connect: false,
            monochromatic_icon: false,
            start_minimized: false,
            unpinned_window: true, // Linux default in the Electron app
            browsed_for_split_tunneling_applications: Vec::new(),
            changelog_displayed_for_version: String::new(),
            update_dismissed_for_version: String::new(),
            settings_migration_notification_dismissed_for_version: String::new(),
            completed_settings_migrations: Vec::new(),
            animate_map: true,
            use_3d_globe: true,
            last_known_location: None,
            extra: BTreeMap::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_known_location_roundtrip_and_default() {
        let mut s = GuiSettings::default();
        s.last_known_location = Some((50.8503, 4.3517));
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"lastKnownLocation\""));
        let back: GuiSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.last_known_location, Some((50.8503, 4.3517)));
        // Older files without the field default to None / globe on.
        let old: GuiSettings = serde_json::from_str(r#"{"animateMap":true}"#).unwrap();
        assert_eq!(old.last_known_location, None);
        assert!(old.use_3d_globe);
    }
}

impl GuiSettings {
    pub fn path() -> PathBuf {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));
        base.join("Mullvad VPN").join("gui_settings.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        if let Ok(text) = std::fs::read_to_string(&path) {
            return serde_json::from_str(&text).unwrap_or_default();
        }
        // Migration: pick up settings saved by the Electron GUI (or older
        // installs) under alternate directory names, and copy them to the
        // primary location so there is a single source of truth going
        // forward. (Daemon-side data such as custom server lists and
        // account history lives in the daemon's own settings and is shared
        // between GUIs automatically.)
        for alt in Self::alternate_paths() {
            if alt == path {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&alt) {
                let settings: Self = serde_json::from_str(&text).unwrap_or_default();
                settings.save();
                return settings;
            }
        }
        Self::default()
    }

    fn alternate_paths() -> Vec<PathBuf> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from(".config"));
        ["mullvad-vpn", "MullvadVPN", "mullvad"]
            .iter()
            .map(|d| base.join(d).join("gui_settings.json"))
            .collect()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}
