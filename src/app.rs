//! Root GPUI entity: application state, daemon-event application, navigation
//! and the top-level render dispatch. Individual screens live in `views.rs`.

use std::collections::HashSet;
use std::time::Instant;

use gpui::{
    Animation, AnimationExt, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    ScrollDelta, ScrollEvent,
    ScrollHandle, Styled, Window, div, ease_in_out, point, px, rgb,
};
use mullvad_management_interface::client::DaemonEvent;
use mullvad_types::access_method::AccessMethodSetting;
use mullvad_types::account::{AccountData, VoucherSubmission};
use mullvad_types::constraints::Constraint;
use mullvad_types::device::{Device, DeviceState};
use mullvad_types::features::FeatureIndicators;
use mullvad_types::relay_constraints::{
    GeographicLocationConstraint, LocationConstraint, Ownership, RelayConstraints, RelaySettings,
};
use mullvad_types::relay_list::RelayList;
use mullvad_types::settings::Settings;
use mullvad_types::states::TunnelState;
use mullvad_types::wireguard::PublicKey;

use crate::daemon::{CmdTx, DaemonCmd, LoginError, UiEvent};
use crate::guisettings::GuiSettings;
use crate::linux::DesktopApp;
use crate::textinput::TextInput;
use crate::theme::*;
use crate::tray::{TrayAction, TrayIconState, TrayState};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Screen {
    Launch,
    Login,
    TooManyDevices,
    DeviceRevoked,
    Main,
    SelectLocation,
    LocationFilter,
    Account,
    Expired,
    RedeemVoucher,
    VoucherSuccess,
    SetupFinished,
    Settings,
    InterfaceSettings,
    Language,
    VpnSettings,
    MultihopSettings,
    DaitaSettings,
    AntiCensorship,
    KillSwitch,
    SplitTunneling,
    ApiAccessMethods,
    EditApiAccessMethod,
    ManageDevices,
    SettingsImport,
    SettingsTextImport,
    MigratedSettings,
}

impl Screen {
    /// Parent used when the history stack is empty (mirrors Electron routes).
    pub fn parent(&self) -> Screen {
        match self {
            Screen::Launch | Screen::Login | Screen::Main => Screen::Main,
            Screen::TooManyDevices
            | Screen::DeviceRevoked
            | Screen::SelectLocation
            | Screen::LocationFilter
            | Screen::Account
            | Screen::Expired
            | Screen::RedeemVoucher
            | Screen::VoucherSuccess
            | Screen::SetupFinished
            | Screen::Settings
            | Screen::MigratedSettings => Screen::Main,
            Screen::InterfaceSettings
            | Screen::Language
            | Screen::VpnSettings
            | Screen::MultihopSettings
            | Screen::DaitaSettings
            | Screen::AntiCensorship
            | Screen::KillSwitch
            | Screen::SplitTunneling
            | Screen::ApiAccessMethods
            | Screen::EditApiAccessMethod
            | Screen::ManageDevices
            | Screen::SettingsImport
            | Screen::SettingsTextImport => Screen::Settings,
        }
    }

    pub fn title(&self) -> &'static str {
        match self {
            Screen::Launch => "Mullvad VPN",
            Screen::Login => "Log in",
            Screen::TooManyDevices => "Too many devices",
            Screen::DeviceRevoked => "Device revoked",
            Screen::Main => "Mullvad VPN",
            Screen::SelectLocation => "Select location",
            Screen::LocationFilter => "Filter servers",
            Screen::Account => "Account",
            Screen::Expired => "Out of time",
            Screen::RedeemVoucher => "Redeem voucher",
            Screen::VoucherSuccess => "Voucher redeemed",
            Screen::SetupFinished => "Account created",
            Screen::Settings => "Settings",
            Screen::InterfaceSettings => "User interface",
            Screen::Language => "Language",
            Screen::VpnSettings => "VPN settings",
            Screen::MultihopSettings => "Multihop",
            Screen::DaitaSettings => "DAITA",
            Screen::AntiCensorship => "Anti-censorship",
            Screen::KillSwitch => "Kill switch",
            Screen::SplitTunneling => "Split tunneling",
            Screen::ApiAccessMethods => "API access methods",
            Screen::EditApiAccessMethod => "API access method",
            Screen::ManageDevices => "Manage devices",
            Screen::SettingsImport => "Server IP override",
            Screen::SettingsTextImport => "Import settings",
            Screen::MigratedSettings => "Settings migrated",
        }
    }
}

/// Connection panel height: Strip (thin, while hovering the globe),
/// Middle (default, while hovering the panel), Full (clicked open).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanelLevel {
    Strip,
    Middle,
    Full,
}

pub struct MullvadApp {
    pub cmd_tx: CmdTx,
    pub tray_tx: Option<tokio::sync::mpsc::UnboundedSender<TrayState>>,
    pub gui: GuiSettings,
    pub screen: Screen,
    pub history: Vec<Screen>,
    pub scroll: ScrollHandle,
    /// Scroll offsets remembered per screen, restored when navigating
    /// back (returning to a scrolled list must not jump to the top).
    pub scroll_memory: std::collections::HashMap<Screen, Point<Pixels>>,

    // Daemon state (source of truth lives in the daemon; these mirror it).
    pub daemon_connected: bool,
    pub ever_connected: bool,
    pub daemon_status: String,
    pub tunnel_state: Option<TunnelState>,
    pub settings: Option<Settings>,
    pub relay_list: Option<RelayList>,
    pub device_state: DeviceState,
    pub account_history: Vec<String>,
    pub account_data: Option<AccountData>,
    pub show_account_number: bool,
    pub feature_indicators: Option<FeatureIndicators>,

    pub busy: bool,
    pub banner: Option<(String, String)>, // (message, kind: error|warning|info)
    pub just_created_account: bool,
    pub migration_pending: bool,

    // Location selection state
    pub picking_entry: bool,
    pub expanded_country: Option<String>,
    pub filter_ownership: Option<Ownership>,
    pub filter_providers: HashSet<String>,
    pub filter_entry: bool,
    pub creating_list: bool,
    pub editing_custom_list: Option<mullvad_types::custom_list::Id>,
    /// 0 = SOCKS5 local, 1 = SOCKS5 remote, 2 = Shadowsocks
    pub api_proxy_kind: u8,
    pub api_cipher: String,

    // Account / devices / access methods
    pub devices: Vec<Device>,
    pub api_methods: Vec<AccessMethodSetting>,
    pub current_api_method_id: Option<mullvad_types::access_method::Id>,
    pub editing_api_method_id: Option<mullvad_types::access_method::Id>,
    pub api_test_result: Option<String>,
    pub shadowsocks_ciphers: Vec<String>,
    pub wireguard_key: Option<PublicKey>,
    pub voucher_result: Option<VoucherSubmission>,
    pub created_account: Option<String>,

    // Settings JSON export (shown in the import view)
    pub exported_json: Option<String>,

    // Split tunneling (Linux)
    pub desktop_apps: Vec<DesktopApp>,
    pub desktop_apps_loaded: bool,
    pub excluded_pids: Vec<i32>,


    // Text inputs
    pub login_input: Entity<TextInput>,
    pub voucher_input: Entity<TextInput>,
    pub location_search_input: Entity<TextInput>,
    pub custom_dns_input: Entity<TextInput>,
    pub mtu_input: Entity<TextInput>,
    pub custom_list_name_input: Entity<TextInput>,
    pub api_name_input: Entity<TextInput>,
    pub api_address_input: Entity<TextInput>,
    pub api_port_input: Entity<TextInput>,
    pub api_username_input: Entity<TextInput>,
    pub api_password_input: Entity<TextInput>,
    pub import_text_input: Entity<TextInput>,
    pub override_input: Entity<TextInput>,
    pub split_search_input: Entity<TextInput>,

    pub autostart: bool,
    pub started_at: Instant,
    pub tray_frame: u8,
    pub quitting: bool,
    pub window_visible: bool,
    /// Whether the OS currently has our window focused (updated in render).
    pub window_active: bool,

    // Map camera (main screen). Zoom 1.0 = whole world width.
    pub map_center_lat: f64,
    pub map_center_lon: f64,
    pub map_zoom: f64,
    pub map_anim: Option<MapAnim>,
    pub map_drag: Option<(Point<Pixels>, f64, f64)>,
    pub map_bounds: Option<Bounds<Pixels>>,
    /// Smooth-scroll goal camera: wheel events move the goal, render
    /// damps the actual camera toward it (exponential, frame-driven).
    pub goal_lat: f64,
    pub goal_lon: f64,
    pub goal_zoom: f64,
    pub smoothing_last: Instant,
    /// Last GeoIP location reported while disconnected (the user's real
    /// location); the start of the hop chain on the 3D globe, mirroring
    /// Android's `offlineLocation`.
    pub offline_location: Option<(f64, f64)>,
    /// Last cursor position of an in-progress globe drag (pixel deltas
    /// drive yaw/pitch panning).
    pub globe_last: Option<Point<Pixels>>,
    /// Cached rasterized globe frame, keyed by quantized camera + size.
    pub globe_cache: Option<(GlobeCacheKey, std::sync::Arc<gpui::RenderImage>)>,
    pub window_scale: f32,
    /// Last moment the map was used (wheel/drag/click/hover); the idle
    /// return flight triggers 10s after this.
    pub last_map_use: Instant,
    /// Cursor is over the map (but not the panel): panel minimizes to a
    /// strip while true, unless the panel was clicked/pinned open.
    pub map_hover: bool,
    /// Panel height level, driven by hover/clicks on the panel itself:
    /// Strip (hovering the globe) -> Middle (hovering the panel) ->
    /// Full (clicked; stays full until clicked at middle). Leaving the
    /// window never changes the level by itself.
    pub panel_level: PanelLevel,
    /// Cursor currently rests on the panel.
    pub panel_hover: bool,
    pub panel_bounds: Option<Bounds<Pixels>>,

    /// City lat/lon currently under the cursor (marker grows + pointer
    /// cursor); widened hitbox vs. the drawn dot.
    pub hover_city: Option<(f64, f64)>,
    /// Tooltip for the marker under the cursor: (label, screen point in
    /// map-area coordinates).
    pub hover_tooltip: Option<(String, gpui::Point<Pixels>)>,
    /// Marker lat/lon whose tooltip is pinned to it during a drag:
    /// the tooltip follows the marker as the globe moves under it
    /// instead of disappearing when the drag takes the marker away
    /// from the (now stationary) cursor.
    pub tooltip_pin: Option<(f64, f64)>,
    /// GeoIP label of the user's real location (set from disconnect
    /// events while the relay list is loaded), for the origin tooltip.
    pub offline_label: Option<String>,
    pub ticker_started: bool,
    /// DAITA information carousel slide (0/1).
    pub daita_slide: u8,
    /// WireGuard key rotation dropdown expanded.
    pub wg_rotation_open: bool,
    /// Anti-censorship port-picker dropdown expanded (per method key).
    pub obf_port_open: Option<String>,
    /// Expanded city in Select location ("cc/ci").
    pub expanded_city: Option<String>,
    /// Open "..." context menu in Select location (row element id).
    pub loc_ctx_menu: Option<String>,
    /// Cursor hovers the panel reconnect button (shows its tooltip).
    pub reconnect_hover: bool,
    /// Smooth-scroll goal for the page container (None = at rest). The
    /// render loop damps `self.scroll` toward it every frame, like the
    /// map camera's goal smoothing.
    pub smooth_scroll_target: Option<Point<Pixels>>,
    pub smooth_scroll_last: Instant,
    /// Blurred panel backdrop keyed by the globe frame + panel rect.
    pub panel_blur_cache: Option<(GlobeCacheKey, [i64; 4], std::sync::Arc<gpui::RenderImage>)>,

    // Screen slide transitions, mirroring upstream transition-hooks.ts:
    // both the old and new screens slide (no fade, no background flash).
    pub nav_serial: u64,
    pub nav_kind: NavKind,
    pub nav_prev: Option<Screen>,
    pub nav_start: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavKind {
    Show,
    Push,
    Pop,
    Dismiss,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlobeCacheKey {
    lat: i64,
    lon: i64,
    dist: i64,
    w: u32,
    h: u32,
}

#[derive(Debug, Clone)]
pub struct MapAnim {
    from_lat: f64,
    from_lon: f64,
    from_zoom: f64,
    to_lat: f64,
    to_lon: f64,
    to_zoom: f64,
    start: Instant,
    duration_ms: u64,
}

impl MullvadApp {
    pub fn new(
        cx: &mut Context<Self>,
        cmd_tx: CmdTx,
        tray_tx: Option<tokio::sync::mpsc::UnboundedSender<TrayState>>,
        gui: GuiSettings,
    ) -> Self {
        let locale = if gui.preferred_locale == "system" {
            crate::i18n::system_locale()
        } else {
            gui.preferred_locale.clone()
        };
        let input = |cx: &mut Context<Self>, ph: &str| {
            let ph = crate::i18n::translate(&locale, ph);
            cx.new(|cx| TextInput::new(cx, &ph, ""))
        };
        let offline_location = gui.last_known_location;
        let this = Self {
            cmd_tx,
            tray_tx,
            gui,
            screen: Screen::Launch,
            history: Vec::new(),
            scroll: ScrollHandle::default(),
            scroll_memory: std::collections::HashMap::new(),
            daemon_connected: false,
            ever_connected: false,
            daemon_status: "Connecting to the Mullvad daemon…".into(),
            tunnel_state: None,
            settings: None,
            relay_list: None,
            device_state: DeviceState::LoggedOut,
            account_history: Vec::new(),
            account_data: None,
            show_account_number: false,
            feature_indicators: None,
            busy: false,
            banner: None,
            just_created_account: false,
            migration_pending: false,
            picking_entry: false,
            expanded_country: None,
            filter_ownership: None,
            filter_providers: HashSet::new(),
            filter_entry: false,
            creating_list: false,
            editing_custom_list: None,
            api_proxy_kind: 1,
            api_cipher: String::new(),
            devices: Vec::new(),
            exported_json: None,
            api_methods: Vec::new(),
            current_api_method_id: None,
            editing_api_method_id: None,
            api_test_result: None,
            shadowsocks_ciphers: Vec::new(),
            wireguard_key: None,
            voucher_result: None,
            created_account: None,
            desktop_apps: Vec::new(),
            desktop_apps_loaded: false,
            excluded_pids: Vec::new(),
            login_input: input(cx, "Account number"),
            voucher_input: input(cx, "Voucher code"),
            location_search_input: input(cx, "Search"),
            custom_dns_input: input(cx, "DNS server IP address"),
            mtu_input: input(cx, "MTU (empty = automatic)"),
            custom_list_name_input: input(cx, "List name"),
            api_name_input: input(cx, "Name"),
            api_address_input: input(cx, "Address"),
            api_port_input: input(cx, "Port"),
            api_username_input: input(cx, "Username (Shadowsocks)"),
            api_password_input: input(cx, "Password (Shadowsocks)"),
            import_text_input: input(cx, "Paste settings JSON"),
            override_input: input(cx, "hostname:ipv4,ipv6"),
            split_search_input: input(cx, "Search applications"),
            autostart: crate::linux::autostart_enabled(),
            started_at: Instant::now(),
            tray_frame: 0,
            quitting: false,
            window_visible: true,
            window_active: false,
            map_center_lat: 0.0,
            map_center_lon: 0.0,
            map_zoom: 1.0,
            map_anim: None,
            map_drag: None,
            map_bounds: None,
            goal_lat: 0.0,
            goal_lon: 0.0,
            goal_zoom: 1.0,
            smoothing_last: Instant::now(),
            offline_location,
            globe_last: None,
            globe_cache: None,
            window_scale: 1.0,
            last_map_use: Instant::now(),
            map_hover: false,
            panel_level: PanelLevel::Middle,
            panel_hover: false,
            panel_bounds: None,
            hover_city: None,
            hover_tooltip: None,
            tooltip_pin: None,
            offline_label: None,
            ticker_started: false,
            daita_slide: 0,
            wg_rotation_open: false,
            obf_port_open: None,
            expanded_city: None,
            loc_ctx_menu: None,
            reconnect_hover: false,
            smooth_scroll_target: None,
            smooth_scroll_last: Instant::now(),
            nav_serial: 0,
            nav_kind: NavKind::Show,
            nav_prev: Some(Screen::Launch),
            nav_start: Instant::now(),
            panel_blur_cache: None,
        };
        this
    }

    pub fn send(&self, cmd: DaemonCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn input_text(&self, entity: &Entity<TextInput>, cx: &gpui::App) -> String {
        entity.read(cx).content().to_string()
    }

    /// Effective UI locale code ("en" when no catalog matches).
    pub fn effective_locale(&self) -> String {
        if self.gui.preferred_locale == "system" {
            crate::i18n::system_locale()
        } else {
            self.gui.preferred_locale.clone()
        }
    }

    /// Translate an English msgid (upstream string) into the current locale.
    pub fn tr(&self, id: &str) -> String {
        crate::i18n::translate(&self.effective_locale(), id)
    }

    /// Translate with plural selection; `%d` in the result is replaced by n.
    pub fn tr_plural(&self, singular: &str, plural: &str, n: i64) -> String {
        crate::i18n::translate_plural(&self.effective_locale(), singular, plural, n)
    }

    /// Translate and substitute `%(name)s` / `%(name)d` placeholders.
    pub fn trf(&self, id: &str, args: &[(&str, String)]) -> String {
        let mut out = self.tr(id);
        for (key, value) in args {
            out = out
                .replace(&format!("%({key})s"), value)
                .replace(&format!("%({key})d"), value);
        }
        out
    }

    pub fn set_banner(&mut self, msg: impl Into<String>, kind: &str) {
        self.banner = Some((msg.into(), kind.to_string()));
    }

    pub fn navigate(&mut self, target: Screen, cx: &mut Context<Self>) {
        self.nav_serial += 1;
        // First-level destinations (from the main menu) slide up from
        // the bottom, like the official client's `show` transition;
        // horizontal push/pop is for sub-menus only.
        self.nav_kind = if matches!(self.screen, Screen::Main | Screen::Launch | Screen::Login) {
            NavKind::Show
        } else {
            NavKind::Push
        };
        self.nav_start = Instant::now();
        self.nav_prev = if target != self.screen && !cx.reduce_motion() {
            Some(self.screen.clone())
        } else {
            None
        };
        if target != self.screen {
            self.save_scroll();
            self.history.push(self.screen.clone());
            self.screen = target;
            self.restore_scroll();
        }
        self.banner = None;
        self.on_enter_screen(cx);
        cx.notify();
    }

    pub fn replace_screen(&mut self, target: Screen, cx: &mut Context<Self>) {
        self.nav_serial += 1;
        self.nav_kind = NavKind::Show;
        self.nav_start = Instant::now();
        self.nav_prev = if target != self.screen && !cx.reduce_motion() {
            Some(self.screen.clone())
        } else {
            None
        };
        self.screen = target;
        self.history.clear();
        self.save_scroll();
        self.scroll = ScrollHandle::default();
        self.smooth_scroll_target = None;
        self.on_enter_screen(cx);
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        self.nav_serial += 1;
        let target = self.history.pop().unwrap_or_else(|| self.screen.parent());
        // Pop: slide in from the left; returning to a root screen
        // dismisses downward (upstream TransitionType::dismiss).
        self.nav_kind = match target {
            Screen::Main | Screen::Login | Screen::Launch => NavKind::Dismiss,
            _ => NavKind::Pop,
        };
        self.nav_start = Instant::now();
        self.nav_prev = if target != self.screen && !cx.reduce_motion() {
            Some(self.screen.clone())
        } else {
            None
        };
        self.save_scroll();
        self.screen = target;
        self.restore_scroll();
        self.banner = None;
        self.on_enter_screen(cx);
        cx.notify();
    }

    /// Remember the current page scroll offset for this screen.
    fn save_scroll(&mut self) {
        let off = self.scroll.offset();
        if off.y != px(0.) || self.scroll_memory.contains_key(&self.screen) {
            self.scroll_memory.insert(self.screen.clone(), off);
        }
    }

    /// Restore the scroll offset remembered for the current screen
    /// (fresh places start at the top).
    fn restore_scroll(&mut self) {
        self.scroll = ScrollHandle::default();
        self.smooth_scroll_target = None;
        if let Some(off) = self.scroll_memory.get(&self.screen) {
            self.scroll.set_offset(*off);
        }
    }

    fn on_enter_screen(&mut self, cx: &mut Context<Self>) {
        match self.screen {
            Screen::Account => {
                if let Some(acc) = self.current_account_number() {
                    self.send(DaemonCmd::FetchAccountData(acc));
                }
            }
            Screen::ManageDevices => {
                if let Some(acc) = self.current_account_number() {
                    self.send(DaemonCmd::ListDevices(acc));
                }
            }
            Screen::ApiAccessMethods => {
                self.send(DaemonCmd::FetchAccessMethods);
            }
            Screen::EditApiAccessMethod => {
                if self.shadowsocks_ciphers.is_empty() {
                    self.send(DaemonCmd::FetchShadowsocksCiphers);
                }
            }
            Screen::SplitTunneling => {
                self.send(DaemonCmd::GetSplitTunnelProcesses);
                if !self.desktop_apps_loaded {
                    self.desktop_apps_loaded = true;
                    cx.spawn(async move |this, cx| {
                        let apps = cx
                            .background_executor()
                            .spawn(async { crate::linux::list_desktop_apps() })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.desktop_apps = apps;
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            Screen::VpnSettings => {
                if let Some(mtu) = self
                    .settings
                    .as_ref()
                    .and_then(|s| s.tunnel_options.wireguard.mtu)
                {
                    let text = mtu.to_string();
                    self.mtu_input.update(cx, |i, cx| i.set_content(&text, cx));
                }
                if self.wireguard_key.is_none() {
                    self.send(DaemonCmd::GetWireguardKey);
                }
            }
            Screen::LocationFilter => {
                let cloned = self.relay_constraints().cloned();
                if let Some(c) = cloned {
                    self.filter_ownership = match if self.filter_entry {
                        c.wireguard_constraints.entry_ownership.clone()
                    } else {
                        c.ownership.clone()
                    } {
                        Constraint::Only(o) => Some(o),
                        Constraint::Any => None,
                    };
                    self.filter_providers = match if self.filter_entry {
                        c.wireguard_constraints.entry_providers.clone()
                    } else {
                        c.providers.clone()
                    } {
                        Constraint::Only(p) => p.into_vec().into_iter().collect(),
                        Constraint::Any => HashSet::new(),
                    };
                }
            }
            _ => {}
        }
    }

    /// Currently selected location constraint for exit or entry.
    pub fn current_location_for(&self, entry: bool) -> Option<LocationConstraint> {
        let c = self.relay_constraints()?;
        let con = if entry {
            &c.wireguard_constraints.entry_location
        } else {
            &c.location
        };
        match con {
            Constraint::Only(l) => Some(l.clone()),
            Constraint::Any => None,
        }
    }

    pub fn is_selected_for(&self, entry: bool, loc: &LocationConstraint) -> bool {
        self.current_location_for(entry).as_ref() == Some(loc)
    }

    /// Toggle or set a location's membership in the list being edited.
    pub fn toggle_list_membership(&mut self, list_id: mullvad_types::custom_list::Id, geo: GeographicLocationConstraint) {
        if let Some(settings) = self.settings.clone()
            && let Some(list) = settings.custom_lists.iter().find(|l| l.id() == list_id).cloned()
        {
            let mut updated = list;
            if updated.locations.contains(&geo) {
                updated.locations.remove(&geo);
            } else {
                updated.locations.insert(geo.clone());
            }
            self.send(DaemonCmd::UpdateCustomList(updated));
        }
    }

    pub fn current_account_number(&self) -> Option<String> {
        match &self.device_state {
            DeviceState::LoggedIn(ad) => Some(ad.account_number.to_string()),
            _ => self.account_history.last().cloned(),
        }
    }

    // ---------- Settings helpers ----------

    pub fn relay_constraints(&self) -> Option<&RelayConstraints> {
        match &self.settings {
            Some(s) => match &s.relay_settings {
                RelaySettings::Normal(c) => Some(c),
                RelaySettings::CustomTunnelEndpoint(_) => None,
            },
            None => None,
        }
    }

    pub fn relay_constraints_mut(settings: &mut Settings) -> &mut RelayConstraints {
        if matches!(
            settings.relay_settings,
            RelaySettings::CustomTunnelEndpoint(_)
        ) {
            settings.relay_settings = RelaySettings::Normal(RelayConstraints::default());
        }
        match &mut settings.relay_settings {
            RelaySettings::Normal(c) => c,
            RelaySettings::CustomTunnelEndpoint(_) => unreachable!(),
        }
    }

    pub fn with_settings<F>(&mut self, f: F)
    where
        F: FnOnce(&mut Settings),
    {
        if let Some(mut s) = self.settings.clone() {
            f(&mut s);
            self.send(DaemonCmd::SetRelaySettings(s.relay_settings.clone()));
            // Optimistic local mirror; daemon event will confirm.
            self.settings = Some(s);
        }
    }

    /// Set the multihop entry location directly (the "..." menu's
    /// "Set as multihop entry" action), without leaving this screen.
    pub fn set_entry_constraint(&mut self, loc: LocationConstraint) {
        self.with_settings(|s| {
            let c = Self::relay_constraints_mut(s);
            c.wireguard_constraints.entry_location = Constraint::Only(loc);
        });
    }

    pub fn current_entry_constraint(&self) -> Option<LocationConstraint> {
        self.current_location_for(true)
    }

    pub fn set_location_constraint(&mut self, loc: LocationConstraint) {
        if self.picking_entry {
            self.with_settings(|s| {
                let c = Self::relay_constraints_mut(s);
                c.wireguard_constraints.entry_location = Constraint::Only(loc);
            });
            self.picking_entry = false;
        } else {
            self.with_settings(|s| {
                Self::relay_constraints_mut(s).location = Constraint::Only(loc);
            });
        }
    }

    pub fn location_label(&self, loc: &LocationConstraint) -> String {
        match loc {
            LocationConstraint::Location(GeographicLocationConstraint::Country(cc)) => {
                self.country_name(cc)
            }
            LocationConstraint::Location(GeographicLocationConstraint::City(cc, ci)) => {
                format!("{}, {}", self.city_name(cc, ci), self.country_name(cc))
            }
            LocationConstraint::Location(GeographicLocationConstraint::Hostname(cc, ci, h)) => {
                format!("{} ({})", h, self.city_name(cc, ci))
            }
            LocationConstraint::CustomList { list_id } => self
                .settings
                .as_ref()
                .and_then(|s| {
                    s.custom_lists
                        .iter()
                        .find(|l| l.id() == *list_id)
                        .map(|l| l.name.clone())
                })
                .unwrap_or_else(|| "Custom list".into()),
        }
    }

    pub fn selected_location_label(&self) -> String {
        if let Some(s) = &self.settings {
            match &s.relay_settings {
                RelaySettings::CustomTunnelEndpoint(ep) => {
                    return format!("Custom endpoint {}", ep.host);
                }
                RelaySettings::Normal(c) => match &c.location {
                    Constraint::Any => {
                        if let Some(list) = &self.relay_list
                            && let Some(city) =
                                list.countries.first().and_then(|c| c.cities.first())
                        {
                            return format!("{}, {}", city.name, list.countries[0].name);
                        }
                        return "Automatic".into();
                    }
                    Constraint::Only(loc) => return self.location_label(loc),
                },
            }
        }
        "Automatic".into()
    }

    pub fn country_name(&self, code: &str) -> String {
        self.relay_list
            .as_ref()
            .and_then(|l| l.countries.iter().find(|c| c.code.as_str() == code))
            .map(|c| {
                crate::i18n::translate_relay(&self.effective_locale(), &c.name)
            })
            .unwrap_or_else(|| code.to_uppercase())
    }

    /// Display label for a GeoIP country field, which may be a code
    /// ("be") or a full name ("Belgium") depending on the source.
    pub fn geo_country_label(&self, country: &str) -> String {
        if country.len() == 2 {
            self.country_name(country)
        } else {
            country.to_string()
        }
    }

    pub fn city_name(&self, country: &str, city: &str) -> String {
        self.relay_list
            .as_ref()
            .and_then(|l| {
                l.countries
                    .iter()
                    .find(|c| c.code.as_str() == country)
                    .and_then(|c| c.cities.iter().find(|ci| ci.code.as_str() == city))
            })
            .map(|c| crate::i18n::translate_relay(&self.effective_locale(), &c.name))
            .unwrap_or_else(|| city.to_string())
    }

    pub fn settings_or_default(&self) -> Settings {
        self.settings.clone().unwrap_or_default()
    }

    /// Mirror the Electron app: the GUI auto-connect preference is promoted
    /// to the daemon setting only while autostart is enabled.
    pub fn recompute_auto_connect(&mut self) {
        let daemon_value = self.gui.auto_connect && self.autostart;
        self.send(DaemonCmd::SetAutoConnect(daemon_value));
        if let Some(s) = &mut self.settings {
            s.auto_connect = daemon_value;
        }
    }

    pub fn set_autostart(&mut self, enabled: bool) {
        match crate::linux::set_autostart(enabled) {
            Ok(()) => {
                self.autostart = enabled;
                self.recompute_auto_connect();
            }
            Err(e) => self.set_banner(format!("Failed to update autostart: {e}"), "error"),
        }
    }

    // ---------- Connection actions ----------

    // ---------- 3D globe ----------

    /// Blurred backdrop for the connection panel: blurs the panel's
    /// rectangle of the current globe frame (see `blur_region_bgra`) so
    /// the translucent panel reads like the official client's
    /// `backdrop-filter: blur(6px)`. Returns the image plus its
    /// map-area-local draw rectangle. Cached per (globe frame, rect).
    pub fn panel_blur(
        &mut self,
        frame: &std::sync::Arc<gpui::RenderImage>,
        dev_w: u32,
        dev_h: u32,
        panel: Bounds<Pixels>,
        map_bounds: Bounds<Pixels>,
    ) -> Option<(std::sync::Arc<gpui::RenderImage>, (f32, f32, f32, f32))> {
        // Integer-quantize the rect in map-local coordinates. The
        // caller paints this image from the bounds measured in the
        // same prepaint pass (see map::panel_backdrop_canvas), so the
        // blur and card cannot disagree by a frame.
        let x = (f32::from(panel.left() - map_bounds.left()).max(0.0)).round();
        let y = (f32::from(panel.top() - map_bounds.top()).max(0.0)).round();
        let w = f32::from(panel.size.width).round();
        let h = f32::from(panel.size.height).round();
        if w < 8.0 || h < 8.0 {
            return None;
        }
        let key = [x as i64, y as i64, w as i64, h as i64];
        let gkey = self.globe_cache.as_ref().map(|(k, _)| k.clone())?;
        if let Some((k, r, img)) = &self.panel_blur_cache
            && *k == gkey
            && *r == key
        {
            return Some((img.clone(), (x, y, w, h)));
        }
        let bytes = frame.as_bytes(0)?;
        let sx = dev_w as f32 / f32::from(map_bounds.size.width);
        let sy = dev_h as f32 / f32::from(map_bounds.size.height);
        let dx = (x * sx).floor().max(0.0) as u32;
        let dy = (y * sy).floor().max(0.0) as u32;
        let dw = ((w * sx).ceil() as u32).min(dev_w.saturating_sub(dx)).max(8);
        let dh = ((h * sy).ceil() as u32).min(dev_h.saturating_sub(dy)).max(8);
        let radius = (12.0 * sx / 8.0).max(1.5);
        let (bw, bh, bgra) =
            crate::globe::blur_region_bgra(bytes, dev_w, dev_h, dx, dy, dw, dh, radius)?;
        let img = crate::globe::render_image(bw, bh, bgra);
        self.panel_blur_cache = Some((gkey, key, img.clone()));
        Some((img, (x, y, w, h)))
    }

    /// Rasterized globe frame for the given device-pixel size, from cache
    /// when the (quantized) camera and size haven't changed.
    pub fn globe_frame(
        &mut self,
        camera: crate::globe::GlobeCamera,
        w: u32,
        h: u32,
    ) -> std::sync::Arc<gpui::RenderImage> {
        let key = GlobeCacheKey {
            lat: (camera.center_lat * 500.0) as i64,
            lon: (camera.center_lon * 500.0) as i64,
            dist: (camera.dist * 500.0) as i64,
            w,
            h,
        };
        if let Some((k, img)) = &self.globe_cache {
            if *k == key {
                return img.clone();
            }
        }
        let buf = crate::globe::render_globe(w, h, camera, crate::map::CENTER_Y_FRAC);
        let img = crate::globe::render_image(w, h, buf);
        self.globe_cache = Some((key, img.clone()));
        img
    }

    /// The origin marker (chain start) while connected: our real
    /// location. `None` when it would collide with an existing server
    /// dot (then the city's own marker stands in, like the official
    /// clients do for users living in a relay city).
    pub fn origin_marker_pos(&self) -> Option<(f64, f64)> {
        let origin = self.offline_location?;
        if !self
            .tunnel_state
            .as_ref()
            .is_some_and(|t| t.is_connected() || matches!(t, TunnelState::Connecting { .. }))
        {
            return None;
        }
        // Piggyback on an existing server dot when a relay city sits on
        // our location; before the relay list arrives we just draw it.
        if let Some(list) = self.relay_list.as_ref() {
            let near = |lat: f64, lon: f64| {
                (lat - origin.0).abs() < 0.35 && (lon - origin.1).abs() < 0.35
            };
            for country in &list.countries {
                for city in &country.cities {
                    if near(city.latitude, city.longitude) {
                        return None;
                    }
                }
            }
        }
        Some(origin)
    }

    /// Entry (multihop) relay coordinates for the current connection,
    /// resolved from the relay list by hostname, else by entry city/country.
    pub fn entry_location(&self) -> Option<(f64, f64)> {
        let ts = self.tunnel_state.as_ref()?;
        let loc = ts.get_location()?;
        let list = self.relay_list.as_ref()?;
        if let Some(host) = &loc.entry_hostname {
            for country in &list.countries {
                for city in &country.cities {
                    if city.relays.iter().any(|r| &r.inner.hostname == host) {
                        return Some((city.latitude, city.longitude));
                    }
                }
            }
        }
        if let (Some(cc), Some(ci)) = (&loc.entry_country, &loc.entry_city) {
            for country in &list.countries {
                if country.code.as_str() == cc.as_str() {
                    for city in &country.cities {
                        if city.code.as_str() == ci.as_str() {
                            return Some((city.latitude, city.longitude));
                        }
                    }
                }
            }
        }
        None
    }

    /// Hop chain drawn on the globe, mirroring Android's ConnectionPath:
    /// [last disconnected location, entry relay, exit relay], consecutive
    /// pairs, too-close hops filtered out.
    pub fn connection_hops(&self) -> Vec<((f64, f64), (f64, f64))> {
        let Some(ts) = &self.tunnel_state else {
            return Vec::new();
        };
        if !(ts.is_connected() || matches!(ts, TunnelState::Connecting { .. })) {
            return Vec::new();
        }
        let Some(loc) = ts.get_location() else {
            return Vec::new();
        };
        let mut chain: Vec<(f64, f64)> = Vec::new();
        if let Some(off) = self.offline_location {
            chain.push(off);
        }
        if let Some(entry) = self.entry_location() {
            chain.push(entry);
        }
        chain.push((loc.latitude, loc.longitude));
        chain
            .windows(2)
            .map(|w| (w[0], w[1]))
            .filter(|(a, b)| crate::globe::hop_visible(*a, *b))
            .collect()
    }

    // ---------- Map camera ----------

    pub fn sync_goal(&mut self) {
        self.goal_lat = self.map_center_lat;
        self.goal_lon = self.map_center_lon;
        self.goal_zoom = self.map_zoom;
    }

    pub fn effective_camera(&self) -> (f64, f64, f64) {
        if let Some(a) = &self.map_anim {
            let elapsed = a.start.elapsed().as_millis() as f64;
            let t = (elapsed / a.duration_ms as f64).clamp(0.0, 1.0);
            let e = ease_in_out(t as f32) as f64;
            let lat = a.from_lat + (a.to_lat - a.from_lat) * e;
            let lon = a.from_lon + (a.to_lon - a.from_lon) * e;
            let zoom = (a.from_zoom.ln() + (a.to_zoom.ln() - a.from_zoom.ln()) * e).exp();
            (lat, lon, zoom)
        } else {
            (self.map_center_lat, self.map_center_lon, self.map_zoom)
        }
    }

    pub fn map_go_to(&mut self, lat: f64, lon: f64, zoom: f64, cx: &mut Context<Self>) {
        let zoom = zoom.clamp(1.0, 14.0);
        self.touch_map();
        self.goal_lat = lat;
        self.goal_lon = lon;
        self.goal_zoom = zoom;
        let (from_lat, from_lon, from_zoom) = self.effective_camera();
        if cx.reduce_motion() || !self.gui.animate_map {
            self.map_center_lat = lat;
            self.map_center_lon = lon;
            self.map_zoom = zoom;
            self.map_anim = None;
            cx.notify();
            return;
        }
        // Shortest-path longitude interpolation.
        let mut to_lon = lon;
        while to_lon - from_lon > 180.0 {
            to_lon -= 360.0;
        }
        while to_lon - from_lon < -180.0 {
            to_lon += 360.0;
        }
        let dist = ((lat - from_lat).powi(2) + (to_lon - from_lon).powi(2)).sqrt();
        let duration_ms = (900.0 + dist * 7.0).clamp(900.0, 2500.0) as u64;
        self.map_anim = Some(MapAnim {
            from_lat,
            from_lon,
            from_zoom,
            to_lat: lat,
            to_lon,
            to_zoom: zoom,
            start: Instant::now(),
            duration_ms,
        });
        cx.notify();
    }

    pub fn settle_map_animation(&mut self) {
        if let Some(a) = &self.map_anim
            && a.start.elapsed().as_millis() as u64 >= a.duration_ms
        {
            let mut lon = a.to_lon % 360.0;
            if lon > 180.0 {
                lon -= 360.0;
            } else if lon < -180.0 {
                lon += 360.0;
            }
            self.map_center_lat = a.to_lat;
            self.map_center_lon = lon;
            self.map_zoom = a.to_zoom;
            self.map_anim = None;
            self.sync_goal();
        }
    }

    pub fn on_map_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        self.touch_map();
        self.map_anim = None;
        let dy: f32 = match ev.delta {
            ScrollDelta::Lines(p) => p.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / 16.0,
        };
        if dy == 0.0 {
            return;
        }

            // Wheel up (dy > 0) zooms in: shrink the camera distance.
            let factor = (1.0 + dy as f64 * 0.08).clamp(0.5, 2.0);
            let (clat, clon, cz) = (self.goal_lat, self.goal_lon, self.goal_zoom);
            let new_zoom = (cz * factor).clamp(1.0, 14.0);
            self.goal_lat = clat;
            self.goal_lon = clon;
            // Keep the surface point under the cursor anchored (one
            // iteration: shift the center by the lat/lon drift the zoom
            // change introduces at the cursor pixel).
            if let Some(b) = self.map_bounds {
                let old_cam = crate::globe::GlobeCamera {
                    center_lat: clat,
                    center_lon: clon,
                    dist: crate::globe::dist_for_zoom(cz),
                };
                let new_cam = crate::globe::GlobeCamera {
                    center_lat: clat,
                    center_lon: clon,
                    dist: crate::globe::dist_for_zoom(new_zoom),
                };
                if let (Some(p), Some(q)) = (
                    old_cam.unproject(ev.position, b, crate::map::CENTER_Y_FRAC),
                    new_cam.unproject(ev.position, b, crate::map::CENTER_Y_FRAC),
                ) {
                    self.goal_lat = (clat + (p.0 - q.0)).clamp(-62.0, 78.0);
                    let dlon = ((p.1 - q.1 + 540.0) % 360.0) - 180.0;
                    self.goal_lon = clon + dlon;
                }
            }
            self.goal_zoom = new_zoom;
            cx.notify();
        }

    pub fn on_map_drag_start(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        self.touch_map();
        // Pin the tooltip to the hovered marker so it tracks the
        // marker while the globe is dragged (see on_map_mouse_move).
        if let Some((la, lo)) = self.hover_city {
            self.tooltip_pin = Some((la, lo));
        }
        if self.panel_bounds.is_some_and(|b| {
            ev.position.x >= b.left()
                && ev.position.x < b.right()
                && ev.position.y >= b.top()
                && ev.position.y < b.bottom()
        }) {
            return;
        }
        self.map_anim = None;
        let (lat, lon, _) = self.effective_camera();
        self.map_drag = Some((ev.position, lat, lon));
        self.globe_last = Some(ev.position);
        cx.notify();
    }

    /// Every pointer move over the window funnels here: updates panel
    /// hover state (minimize-on-hover), the idle timer, then drags.
    pub fn on_map_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = ev.position;
        let contains = |b: Option<Bounds<Pixels>>| {
            b.is_some_and(|b| {
                pos.x >= b.left() && pos.x < b.right() && pos.y >= b.top() && pos.y < b.bottom()
            })
        };
        let in_map = contains(self.map_bounds);
        if in_map {
            self.touch_map();
        }
        let on_panel = contains(self.panel_bounds);
        // Panel level state machine (hover the panel -> Middle, hover
        // the globe -> Strip, click toggles Full). Leaving the window
        // (in_map == false) never changes the level.
        let hover_globe = in_map && !on_panel;
        let mut panel_changed = false;
        if on_panel != self.panel_hover {
            self.panel_hover = on_panel;
            panel_changed = true;
        }
        match self.panel_level {
            PanelLevel::Middle if hover_globe => {
                self.panel_level = PanelLevel::Strip;
                panel_changed = true;
            }
            PanelLevel::Strip if on_panel => {
                self.panel_level = PanelLevel::Middle;
                panel_changed = true;
            }
            _ => {}
        }
        self.map_hover = hover_globe;
        if panel_changed {
            cx.notify();
        }
        // Tooltip follows the pinned marker during a drag: recompute
        // its screen position from the (moving) camera each move.
        if self.map_drag.is_some() {
            if let Some(pin) = self.tooltip_pin {
                if let Some(tip) = self.tooltip_for_pin(pin) {
                    if self.hover_tooltip.as_ref() != Some(&tip) {
                        self.hover_tooltip = Some(tip);
                        cx.notify();
                    }
                }
            }
            self.on_map_drag_move(ev, cx);
            // Camera moved: the pinned marker's projection changed.
            if let Some(pin) = self.tooltip_pin
                && let Some(tip) = self.tooltip_for_pin(pin)
                && self.hover_tooltip.as_ref() != Some(&tip)
            {
                self.hover_tooltip = Some(tip);
                cx.notify();
            }
            return;
        }
        if in_map && !contains(self.panel_bounds) {
            let found = self.nearest_marker(ev.position);
            let city = found.as_ref().map(|(la, lo, ..)| (*la, *lo));
            let tip = found
                .as_ref()
                .map(|(_, _, _, label, sp)| (label.clone(), *sp));
            if city != self.hover_city || tip != self.hover_tooltip {
                self.hover_city = city;
                self.hover_tooltip = tip;
                cx.notify();
            }
        } else if self.hover_city.is_some() || self.hover_tooltip.is_some() {
            self.hover_city = None;
            self.hover_tooltip = None;
            cx.notify();
        }
    }

    /// Tooltip (label + map-local screen point) for a pinned marker
    /// lat/lon under the current camera, if it is still on the cap.
    fn tooltip_for_pin(
        &self,
        pin: (f64, f64),
    ) -> Option<(String, gpui::Point<Pixels>)> {
        let bounds = self.map_bounds?;
        let (clat, clon, zoom) = self.effective_camera();
        let cam = crate::globe::GlobeCamera {
            center_lat: clat,
            center_lon: clon,
            dist: crate::globe::dist_for_zoom(zoom),
        };
        let p = cam.project_lat_lon(pin.0, pin.1, bounds, crate::map::CENTER_Y_FRAC)?;
        let label = if self.origin_marker_pos() == Some(pin) {
            self.offline_label
                .clone()
                .unwrap_or_else(|| self.tr("Your location"))
        } else {
            // Relay city label from the relay list.
            let mut found = None;
            if let Some(list) = &self.relay_list {
                for country in &list.countries {
                    for city in &country.cities {
                        if city.latitude == pin.0 && city.longitude == pin.1 {
                            found = Some(format!(
                                "{}, {}",
                                crate::i18n::translate_relay(
                                    &self.effective_locale(),
                                    &city.name
                                ),
                                self.country_name(&country.code)
                            ));
                            break;
                        }
                    }
                    if found.is_some() {
                        break;
                    }
                }
            }
            found?
        };
        Some((label, point(p.x - bounds.left(), p.y - bounds.top())))
    }

    pub fn on_map_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.map_drag.is_none() {
            return;
        }
        // Yaw/pitch pan by pixel delta (north stays up, works even
        // when the cursor leaves the disc mid-drag).
        let last = self.globe_last;
        self.globe_last = Some(ev.position);
        if let (Some(last), Some(b)) = (last, self.map_bounds) {
            let dx = f32::from(ev.position.x - last.x);
            let dy = f32::from(ev.position.y - last.y);
            if dx != 0.0 || dy != 0.0 {
                let center = crate::globe::lat_lon_to_vec3(
                    self.map_center_lat,
                    self.map_center_lon,
                );
                let focal = crate::globe::focal_px(b.size.height);
                let rotated = crate::globe::pan_center(
                    center,
                    dx,
                    dy,
                    focal,
                    crate::globe::dist_for_zoom(self.map_zoom),
                );
                let (lat, lon) = crate::globe::vec3_to_lat_lon(rotated);
                // Lock the poles off-screen: nothing lives above
                // ~80N or below ~62S, so dragging there only ever
                // showed empty ocean.
                self.map_center_lat = lat.clamp(-62.0, 78.0);
                self.map_center_lon = lon;
                self.sync_goal();
            }
        }
        cx.notify();
    }

    /// Mouse-up on the map: if the press barely moved, treat it as a click
    /// and select the nearest city dot to the cursor.
    pub fn on_map_mouse_up(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        self.globe_last = None;
        self.tooltip_pin = None;
        let Some((start, _, _)) = self.map_drag.take() else {
            return;
        };
        let moved = (ev.position.x - start.x).abs() + (ev.position.y - start.y).abs();
        if moved < px(6.) {
            self.on_map_click(ev.position, cx);
        }
        cx.notify();
    }

    /// Nearest pickable marker to a screen point within the (generous)
    /// hit radius: a relay city, or the origin marker. Returns
    /// (lat, lon, constraint, tooltip label, screen position in
    /// map-area coordinates); the constraint is `None` for the origin.
    pub fn nearest_marker(
        &self,
        pos: Point<Pixels>,
    ) -> Option<(f64, f64, Option<LocationConstraint>, String, Point<Pixels>)> {
        self.nearest_city(pos)
            .map(|(la, lo, c, l, p)| (la, lo, Some(c), l, p))
            .or_else(|| self.nearest_origin(pos))
    }

    fn nearest_origin(
        &self,
        pos: Point<Pixels>,
    ) -> Option<(f64, f64, Option<LocationConstraint>, String, Point<Pixels>)> {
        let bounds = self.map_bounds?;
        let origin = self.origin_marker_pos()?;
        let cam = crate::globe::GlobeCamera {
            center_lat: self.effective_camera().0,
            center_lon: self.effective_camera().1,
            dist: crate::globe::dist_for_zoom(self.effective_camera().2),
        };
        let p = cam.project_lat_lon(origin.0, origin.1, bounds, crate::map::CENTER_Y_FRAC)?;
        let dx = f32::from(p.x - pos.x);
        let dy = f32::from(p.y - pos.y);
        if (dx * dx + dy * dy).sqrt() > 18.0 {
            return None;
        }
        let label = self
            .offline_label
            .clone()
            .unwrap_or_else(|| self.tr("Your location"));
        Some((
            origin.0,
            origin.1,
            None,
            label,
            point(p.x - bounds.left(), p.y - bounds.top()),
        ))
    }

    /// Nearest relay city to a screen point within the (generous) hit
    /// radius. Returns (lat, lon, constraint, label, screen pos).
    #[allow(clippy::type_complexity)]
    pub fn nearest_city(
        &self,
        pos: Point<Pixels>,
    ) -> Option<(f64, f64, LocationConstraint, String, Point<Pixels>)> {
        let bounds = self.map_bounds?;
        let list = self.relay_list.as_ref()?;
        let (clat, clon, zoom) = self.effective_camera();
        let globe_cam = crate::globe::GlobeCamera {
            center_lat: clat,
            center_lon: clon,
            dist: crate::globe::dist_for_zoom(zoom),
        };
        let proj = crate::globe::GlobeProjector::new(
            &globe_cam,
            bounds,
            crate::map::CENTER_Y_FRAC,
        );
        let mut best: Option<(f32, f64, f64, LocationConstraint, String, Point<Pixels>)> =
            None;
        for country in &list.countries {
            for city in &country.cities {
                let Some(p) = proj.project_lat_lon(city.latitude, city.longitude) else {
                    continue;
                };
                let dx = f32::from(p.x - pos.x);
                let dy = f32::from(p.y - pos.y);
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < 22.0 && best.as_ref().is_none_or(|(bd, ..)| dist < *bd) {
                    let label = format!(
                        "{}, {}",
                        crate::i18n::translate_relay(
                            &self.effective_locale(),
                            &city.name
                        ),
                        self.country_name(&country.code)
                    );
                    best = Some((
                        dist,
                        city.latitude,
                        city.longitude,
                        LocationConstraint::Location(GeographicLocationConstraint::City(
                            country.code.clone(),
                            city.code.clone(),
                        )),
                        label,
                        point(p.x - bounds.left(), p.y - bounds.top()),
                    ));
                }
            }
        }
        best.map(|(_, la, lo, c, label, sp)| (la, lo, c, label, sp))
    }

    pub fn on_map_click(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        self.touch_map();
        if self.panel_bounds.is_some_and(|b| {
            pos.x >= b.left() && pos.x < b.right() && pos.y >= b.top() && pos.y < b.bottom()
        }) {
            return;
        }
        if self.map_bounds.is_none() || self.relay_list.is_none() {
            return;
        }
        if let Some((_, _, loc, _, _)) = self.nearest_marker(pos)
            && let Some(loc) = loc
        {
            self.set_location_constraint(loc);
            cx.notify();
        }
    }

    pub fn connect(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        self.send(DaemonCmd::Connect);
        cx.notify();
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        self.busy = false;
        self.send(DaemonCmd::Disconnect);
        cx.notify();
    }

    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        self.send(DaemonCmd::Reconnect);
        cx.notify();
    }

    // ---------- Tray ----------

    pub fn touch_map(&mut self) {
        self.last_map_use = Instant::now();
    }

    /// Wheel over a page container: move the smooth-scroll goal instead
    /// of jumping; the render loop glides `self.scroll` toward it.
    /// Propagation is stopped so the container's built-in line-jump
    /// scroll does not also apply the delta.
    pub fn on_page_wheel(
        &mut self,
        ev: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dy = match ev.delta {
            ScrollDelta::Lines(p) => p.y * f32::from(window.line_height()),
            ScrollDelta::Pixels(p) => f32::from(p.y),
        };
        if dy == 0.0 {
            return;
        }
        let max = self.scroll.max_offset();
        let cur = self.scroll.offset();
        let base = self.smooth_scroll_target.unwrap_or(cur);
        // GPUI scroll offsets live in [-max, 0] (0 = top); the wheel
        // delta has the same sign convention (down = negative), so the
        // goal accumulates directly in offset space.
        let ty = (f32::from(base.y) + dy).clamp(-f32::from(max.y), 0.0);
        self.smooth_scroll_target = Some(point(base.x, px(ty)));
        // Stamp the chase clock now: no renders happen while idle, so
        // the first post-wheel frame would otherwise see a huge dt and
        // teleport straight to the goal.
        self.smooth_scroll_last = Instant::now();
        cx.stop_propagation();
        cx.notify();
    }

    /// Tray lock frame target per connection state (upstream
    /// tray-icon-controller: unsecured walks to 0, securing walks UP
    /// through the lock animation toward 9 (lock-10), secured holds
    /// 8 (lock-9)). The ticker walks the current frame toward the
    /// target at 100ms/frame; the icon honors state.frame for both
    /// Securing and Secured, so reconnecting plays the full locking
    /// animation and lands on lock-9 only once actually connected.
    pub fn tray_target_frame(&self) -> u8 {
        match &self.tunnel_state {
            Some(TunnelState::Connected { .. }) => 8,
            Some(TunnelState::Connecting { .. }) => 9,
            _ => 0,
        }
    }

    pub fn tray_tick(&mut self) {
        let target = self.tray_target_frame();
        if self.tray_frame < target {
            self.tray_frame += 1;
            self.push_tray_state();
        } else if self.tray_frame > target {
            self.tray_frame -= 1;
            self.push_tray_state();
        }
    }

    /// Where the camera should return after 10s idle: the connected
    /// server, or your real location when disconnected.
    pub fn idle_target(&self) -> Option<(f64, f64, f64)> {
        if let Some(ts) = &self.tunnel_state {
            if ts.is_connected() || matches!(ts, TunnelState::Connecting { .. }) {
                if let Some(loc) = ts.get_location() {
                    return Some((loc.latitude, loc.longitude, 5.0));
                }
            }
        }
        self.offline_location.map(|(lat, lon)| (lat, lon, 4.0))
    }

    pub fn idle_map_check(&mut self, cx: &mut Context<Self>) {
        if self.screen != Screen::Main
            || self.map_anim.is_some()
            || self.map_drag.is_some()
            || self.last_map_use.elapsed() < std::time::Duration::from_secs(10)
        {
            return;
        }
        let Some((tlat, tlon, tzoom)) = self.idle_target() else {
            return;
        };
        let dlon = ((tlon - self.map_center_lon + 540.0) % 360.0) - 180.0;
        if (tlat - self.map_center_lat).abs() > 0.5
            || dlon.abs() > 0.5
            || (tzoom - self.map_zoom).abs() > 0.3
        {
            self.map_go_to(tlat, tlon, tzoom, cx);
        }
    }

    pub fn compute_tray_state(&self) -> TrayState {
        let (mut icon, connected, connecting, disconnected) = match &self.tunnel_state {
            Some(TunnelState::Connected { .. }) => (TrayIconState::Secured, true, false, false),
            Some(TunnelState::Connecting { .. }) => (TrayIconState::Securing, false, true, false),
            Some(TunnelState::Error(_)) => (TrayIconState::Notification, false, false, true),
            _ => (TrayIconState::Unsecured, false, false, true),
        };
        // While the lock frame is walking toward its target, show the
        // animation frames (upstream KeyframeAnimation behavior).
        if icon != TrayIconState::Notification && self.tray_frame != self.tray_target_frame() {
            icon = TrayIconState::Securing;
        }
        let mut tooltip = "Mullvad VPN".to_string();
        if connected || connecting {
            tooltip = format!("Mullvad VPN - {}", self.selected_location_label());
        } else if let Some(ts) = &self.tunnel_state
            && ts.is_disconnected()
        {
            tooltip = "Mullvad VPN - Disconnected".into();
        }
        TrayState {
            icon,
            frame: self.tray_frame,
            tooltip,
            connected,
            connecting,
            disconnected,
            monochrome: self.gui.monochromatic_icon,
        }
    }

    pub fn push_tray_state(&self) {
        if let Some(tx) = &self.tray_tx {
            let _ = tx.send(self.compute_tray_state());
        }
    }

    pub fn handle_tray_action(&mut self, action: TrayAction, cx: &mut Context<Self>) {
        match action {
            TrayAction::Activate { x, y, .. } => {
                crate::set_tray_placement(cx, x, y);
                self.toggle_window(cx);
            }
            TrayAction::Connect => self.connect(cx),
            TrayAction::Disconnect => self.disconnect(cx),
            TrayAction::Reconnect => self.reconnect(cx),
            TrayAction::Quit => self.quit_disconnect(cx),
            TrayAction::QuitGui => self.quit_gui(cx),
        }
    }

    /// Quit the GUI only. The daemon keeps running and the tunnel stays up.
    pub fn quit_gui(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        self.gui.save();
        // Destroy the window(s) while the Wayland connection is still
        // alive, then quit: dropping the app with windows open segfaults
        // in the platform teardown (gpui issue #229). Deferred to a task
        // so we are not removing the window from inside its own listener.
        cx.spawn(async move |_this, cx| {
            cx.update(|app| {
                crate::remove_all_windows(app);
                app.quit();
            })
        })
        .detach();
    }

    /// Disconnect the tunnel, then quit the GUI.
    pub fn quit_disconnect(&mut self, cx: &mut Context<Self>) {
        self.send(DaemonCmd::Disconnect);
        self.quit_gui(cx);
    }

    pub fn quit(&mut self, cx: &mut Context<Self>) {
        self.quit_gui(cx);
    }

    pub fn show_window(&mut self, cx: &mut Context<Self>) {
        self.window_visible = true;
        crate::show_main_window(cx);
        cx.notify();
    }

    pub fn hide_window(&mut self, cx: &mut Context<Self>) {
        self.window_visible = false;
        // Snapshot our state for the next open BEFORE destroying the
        // window. This must happen here, on `self`: the App-level hide
        // used to fetch the snapshot via `view.update()`, which panicked
        // ("cannot update while already being updated") whenever hide
        // was triggered from inside an update - i.e. every tray click.
        crate::store_window_cache(
            cx,
            crate::WindowCache::new(
                self.tunnel_state.clone(),
                self.settings.clone(),
                self.relay_list.clone(),
                self.offline_location,
                self.feature_indicators.clone(),
                (self.map_center_lat, self.map_center_lon, self.map_zoom),
                (self.goal_lat, self.goal_lon, self.goal_zoom),
            ),
        );
        crate::hide_main_window(cx);
        cx.notify();
    }

    pub fn toggle_window(&mut self, cx: &mut Context<Self>) {
        // One tray click, one toggle: visible hides, hidden shows.
        // Layer-shell popups sit on the top layer and cannot be buried,
        // and gating the hide on `window_active` made the first click
        // a no-op (it only re-activated a window that was already up).
        if self.window_visible {
            self.hide_window(cx);
        } else {
            self.show_window(cx);
        }
    }

    // ---------- Notifications ----------

    pub fn system_notify(&self, summary: &str, body: &str, _cx: &mut Context<Self>) {
        if !self.gui.enable_system_notifications {
            return;
        }
        let summary = summary.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            let _ = notify_rust::Notification::new()
                .summary(&summary)
                .body(&body)
                .appname("Mullvad VPN")
                .icon("mullvad-vpn")
                .show();
        });
    }

    // ---------- Daemon event application ----------

    pub fn apply_ui_event(&mut self, ev: UiEvent, cx: &mut Context<Self>) {
        match ev {
            UiEvent::DaemonConnected => {
                self.daemon_connected = true;
                self.ever_connected = true;
                self.daemon_status = "Connected to daemon".into();
            }
            UiEvent::DaemonDisconnected(msg) => {
                self.daemon_connected = false;
                self.daemon_status = msg;
                // Launch is only the initial screen; a daemon drop never
                // navigates (the bridge keeps retrying in the background,
                // and the user may already have moved on to Login).
            }
            UiEvent::Daemon(event) => {
                self.apply_daemon_event(event, cx);
            }
            UiEvent::LoginResult(Ok(())) => {
                self.busy = false;
                // Device event will route us; nothing else needed.
            }
            UiEvent::LoginResult(Err(LoginError::TooManyDevices)) => {
                self.busy = false;
                self.replace_screen(Screen::TooManyDevices, cx);
                return;
            }
            UiEvent::LoginResult(Err(LoginError::InvalidAccount)) => {
                self.busy = false;
                self.set_banner(
                    "The account number is invalid. Check that you typed it correctly.",
                    "error",
                );
            }
            UiEvent::LoginResult(Err(LoginError::Other(msg))) => {
                self.busy = false;
                self.set_banner(format!("Login failed: {msg}"), "error");
            }
            UiEvent::CreatedAccount(Ok(number)) => {
                self.busy = false;
                self.created_account = Some(number.clone());
                self.just_created_account = true;
                let text = number.clone();
                self.login_input
                    .update(cx, |i, cx| i.set_content(&text, cx));
                self.replace_screen(Screen::SetupFinished, cx);
                return;
            }
            UiEvent::CreatedAccount(Err(msg)) => {
                self.busy = false;
                self.set_banner(format!("Failed to create account: {msg}"), "error");
            }
            UiEvent::AccountData(Ok(data)) => {
                let expired = data.is_expired();
                self.account_data = Some(data);
                if expired && matches!(self.screen, Screen::Main | Screen::Launch | Screen::Account)
                {
                    self.replace_screen(Screen::Expired, cx);
                    return;
                }
            }
            UiEvent::AccountData(Err(_)) => {}
            UiEvent::AccountHistory(Ok(Some(number))) => {
                let n = number;
                if !self.account_history.contains(&n) {
                    self.account_history.push(n);
                }
                if self.input_text(&self.login_input, cx).is_empty() {
                    self.login_input.update(cx, |i, cx| {
                        i.set_content(
                            &self.account_history.last().cloned().unwrap_or_default(),
                            cx,
                        )
                    });
                }
            }
            UiEvent::AccountHistory(Ok(None)) => {}
            UiEvent::AccountHistory(Err(_)) => {}
            UiEvent::VoucherResult(Ok(v)) => {
                self.busy = false;
                self.voucher_result = Some(v);
                if let Some(acc) = self.current_account_number() {
                    self.send(DaemonCmd::FetchAccountData(acc));
                }
                self.navigate(Screen::VoucherSuccess, cx);
                return;
            }
            UiEvent::VoucherResult(Err(msg)) => {
                self.busy = false;
                self.set_banner(format!("Voucher rejected: {msg}"), "error");
            }
            UiEvent::Devices(Ok(devices)) => {
                self.devices = devices;
            }
            UiEvent::Devices(Err(msg)) => {
                self.set_banner(format!("Failed to list devices: {msg}"), "error");
            }
            UiEvent::AccessMethods(Ok(methods)) => {
                self.api_methods = methods;
            }
            UiEvent::AccessMethods(Err(msg)) => {
                self.set_banner(format!("Failed to load API access methods: {msg}"), "error");
            }
            UiEvent::AccessMethodTest(Ok(ok)) => {
                self.api_test_result = Some(if ok {
                    "Connection succeeded".into()
                } else {
                    "Connection failed".into()
                });
            }
            UiEvent::AccessMethodTest(Err(msg)) => {
                self.api_test_result = Some(format!("Test failed: {msg}"));
            }
            UiEvent::WireguardKey(Ok(key)) => {
                self.wireguard_key = Some(key);
            }
            UiEvent::WireguardKey(Err(msg)) => {
                self.set_banner(format!("Failed to load WireGuard key: {msg}"), "error");
            }
            UiEvent::SplitProcesses(Ok(pids)) => {
                self.excluded_pids = pids;
            }
            UiEvent::SplitProcesses(Err(_)) => {}
            UiEvent::ExportedJsonSettings(Ok(json)) => {
                self.exported_json = Some(json);
                self.set_banner(
                    "Settings JSON loaded below. Copy it or save it to a file.",
                    "info",
                );
            }
            UiEvent::ExportedJsonSettings(Err(msg)) => {
                self.set_banner(format!("Settings export failed: {msg}"), "error");
            }
            UiEvent::ShadowsocksCiphers(list) => {
                self.shadowsocks_ciphers = list;
            }
            UiEvent::WwwAuthToken(Ok(token)) => {
                crate::linux::open_url(&format!("https://mullvad.net/account/?token={token}"));
            }
            UiEvent::WwwAuthToken(Err(_)) => {
                crate::linux::open_url("https://mullvad.net/account/");
            }
            UiEvent::MigrationPending(pending) => {
                if pending
                    && !self
                        .gui
                        .completed_settings_migrations
                        .iter()
                        .any(|v| v == "split-filter-migration")
                {
                    self.migration_pending = true;
                    self.navigate(Screen::MigratedSettings, cx);
                    return;
                }
            }
            UiEvent::CommandError(msg) => {
                self.busy = false;
                self.set_banner(msg, "error");
            }
        }
        self.push_tray_state();
        cx.notify();
    }

    fn apply_daemon_event(&mut self, event: DaemonEvent, cx: &mut Context<Self>) {
        match event {
            DaemonEvent::TunnelState(state) => {
                let first_state = self.tunnel_state.is_none();
                let prev_connected = self.tunnel_state.as_ref().is_some_and(|s| s.is_connected());
                let was_connecting = self
                    .tunnel_state
                    .as_ref()
                    .is_some_and(|s| matches!(s, TunnelState::Connecting { .. }));
                self.busy = false;
                match &state {
                    TunnelState::Connected {
                        feature_indicators,
                        location,
                        ..
                    } => {
                        self.feature_indicators = Some(feature_indicators.clone());
                        if !prev_connected {
                            if self.tunnel_state.is_some() {
                                // A real connect transition (not the initial
                                // snapshot after launch/window recreation):
                                // notify once and fly the camera in.
                                let loc = location
                                    .as_ref()
                                    .map(|l| {
                                        format!(
                                            "{}, {}",
                                            l.city.clone().unwrap_or_default(),
                                            l.country
                                        )
                                    })
                                    .unwrap_or_else(|| self.selected_location_label());
                                self.system_notify("Connected to Mullvad", &loc, cx);
                                if let Some(gloc) = location {
                                    let (lat, lon) = (gloc.latitude, gloc.longitude);
                                    self.map_go_to(lat, lon, 5.0, cx);
                                }
                            } else if let Some(gloc) = location {
                                // Initial snapshot: place the camera on the
                                // server instantly, without animation/notify.
                                self.map_anim = None;
                                self.map_center_lat = gloc.latitude;
                                self.map_center_lon = gloc.longitude;
                                self.map_zoom = 5.0;
                                self.sync_goal();
                            }
                        }
                    }
                    TunnelState::Connecting {
                        feature_indicators,
                        location,
                        ..
                    } => {
                        self.feature_indicators = Some(feature_indicators.clone());
                        if !was_connecting && self.tunnel_state.is_some() {
                            self.system_notify("Connecting to Mullvad", "", cx);
                            if let Some(gloc) = location {
                                let (lat, lon) = (gloc.latitude, gloc.longitude);
                                self.map_go_to(lat, lon, 4.0, cx);
                            }
                        }
                    }
                    TunnelState::Disconnected {
                        location,
                        locked_down,
                    } => {
                        if let Some(loc) = location {
                            let (la, lo) = (loc.latitude, loc.longitude);
                            self.offline_location = Some((la, lo));
                            // Label for the origin marker tooltip: city,
                            // country (resolved from the relay list when
                            // the daemon reports bare codes).
                            self.offline_label = {
                                let country =
                                    self.geo_country_label(&loc.country);
                                match &loc.city {
                                    Some(ci) => {
                                        let city = self.city_name(&loc.country, ci);
                                        Some(format!("{city}, {country}"))
                                    }
                                    None => Some(country),
                                }
                            };
                            let changed = self
                                .gui
                                .last_known_location
                                .map(|(a, b)| (a - la).abs() > 0.05 || (b - lo).abs() > 0.05)
                                .unwrap_or(true);
                            if changed {
                                self.gui.last_known_location = Some((la, lo));
                                self.gui.save();
                            }
                            // Initial snapshot while disconnected: place
                            // the camera on our real location right away
                            // (like the official client's default view).
                            if self.tunnel_state.is_none() {
                                self.map_anim = None;
                                self.map_center_lat = la;
                                self.map_center_lon = lo;
                                self.map_zoom = 4.0;
                                self.sync_goal();
                            }
                        }
                        if prev_connected || was_connecting {
                            if *locked_down {
                                self.system_notify(
                                    "Disconnected - network locked down",
                                    "Lockdown mode is blocking all network traffic.",
                                    cx,
                                );
                            } else {
                                self.system_notify("Disconnected from Mullvad", "", cx);
                            }
                            match self.offline_location {
                                Some((la, lo)) => self.map_go_to(la, lo, 4.0, cx),
                                None => self.map_go_to(0.0, 0.0, 1.0, cx),
                            }
                        }
                    }
                    TunnelState::Error(err) => {
                        if prev_connected || was_connecting {
                            self.map_go_to(0.0, 0.0, 1.0, cx);
                        }
                        self.set_banner(format!("Connection error: {err:?}"), "error");
                        self.system_notify("Mullvad connection error", &format!("{err:?}"), cx);
                    }
                    TunnelState::Disconnecting(_) => {}
                }
                self.tunnel_state = Some(state);
                if first_state {
                    // Startup detection: snap straight to the steady
                    // frame of the already-known state (a fresh window
                    // must not replay the locking animation). Real
                    // transitions after this walk via tray_tick.
                    self.tray_frame = self.tray_target_frame();
                    self.push_tray_state();
                }
            }
            DaemonEvent::Settings(settings) => {
                self.settings = Some(settings);
            }
            DaemonEvent::RelayList(list) => {
                self.relay_list = Some(list);
            }
            DaemonEvent::AppVersionInfo(_) => {
                // Not surfaced: this is a thin client, not the app
                // distribution (no App info / upgrade screens).
            }
            DaemonEvent::Device(dev_event) => {
                self.device_state = dev_event.new_state;
                match &self.device_state {
                    DeviceState::LoggedIn(ad) => {
                        let acc = ad.account_number.to_string();
                        if !self.account_history.contains(&acc) {
                            self.account_history.push(acc.clone());
                        }
                        self.send(DaemonCmd::FetchAccountData(acc));
                        if self.just_created_account {
                            self.just_created_account = false;
                            self.replace_screen(Screen::SetupFinished, cx);
                            return;
                        }
                        if matches!(
                            self.screen,
                            Screen::Launch
                                | Screen::Login
                                | Screen::TooManyDevices
                                | Screen::DeviceRevoked
                        ) {
                            self.replace_screen(Screen::Main, cx);
                            self.push_tray_state();
                            return;
                        }
                    }
                    DeviceState::LoggedOut => {
                        self.account_data = None;
                        if !matches!(self.screen, Screen::Login | Screen::Launch) {
                            self.replace_screen(Screen::Login, cx);
                            self.push_tray_state();
                            return;
                        }
                    }
                    DeviceState::Revoked => {
                        if !matches!(self.screen, Screen::DeviceRevoked) {
                            self.replace_screen(Screen::DeviceRevoked, cx);
                            self.push_tray_state();
                            return;
                        }
                    }
                }
            }
            DaemonEvent::RemoveDevice(ev) => {
                self.devices = ev.new_devices;
            }
            DaemonEvent::NewAccessMethod(method) => {
                if let Some(existing) = self
                    .api_methods
                    .iter_mut()
                    .find(|m| m.get_id() == method.get_id())
                {
                    *existing = method;
                } else {
                    self.api_methods.push(method);
                }
            }
            DaemonEvent::LeakDetected(info) => {
                self.system_notify(
                    "Mullvad leak detected",
                    &format!("A leak was detected: {info:?}"),
                    cx,
                );
                self.set_banner(
                    "Warning: a traffic leak was detected by the daemon.",
                    "warning",
                );
            }
        }
    }
}

impl gpui::Render for MullvadApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window_scale = window.scale_factor();
        if let Some(g) = cx.try_global::<crate::WindowGlobal>() {
            let mut st = g.0.lock().unwrap();
            if (st.last_scale - self.window_scale).abs() > 0.001 {
                st.last_scale = self.window_scale;
            }
        }
        self.window_active = window.is_window_active();
        if !self.ticker_started {
            self.ticker_started = true;
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    let cont = this
                        .update(cx, |this, cx| {
                            this.tray_tick();
                            this.idle_map_check(cx);
                        })
                        .is_ok();
                    if !cont {
                        break;
                    }
                }
            })
            .detach();
        }
        self.settle_map_animation();
        // Smooth wheel scrolling: damp the rendered camera toward the
        // goal (exponential decay, ~70ms time constant).
        if self.map_anim.is_none() && self.map_drag.is_none() {
            let dt = self.smoothing_last.elapsed().as_secs_f32();
            self.smoothing_last = Instant::now();
            let dlon = ((self.goal_lon - self.map_center_lon + 540.0) % 360.0) - 180.0;
            self.goal_zoom = self.goal_zoom.clamp(1.0, 14.0);
            self.map_zoom = self.map_zoom.clamp(1.0, 14.0);
            let done = (self.goal_lat - self.map_center_lat).abs() < 0.002
                && dlon.abs() < 0.002
                && (self.goal_zoom - self.map_zoom).abs() < 0.001;
            if done {
                self.map_center_lat = self.goal_lat;
                self.map_center_lon = ((self.goal_lon + 540.0) % 360.0) - 180.0;
                self.map_zoom = self.goal_zoom;
            } else {
                let f = 1.0 - (-dt * 14.0).exp();
                self.map_center_lat += (self.goal_lat - self.map_center_lat) * f as f64;
                self.map_center_lon += dlon * f as f64;
                let lz = self.map_zoom.ln()
                    + (self.goal_zoom.ln() - self.map_zoom.ln()) * f as f64;
                self.map_zoom = lz.exp();
                window.request_animation_frame();
            }
        }
        // Smooth page scrolling: damp the container offset toward the
        // wheel goal (exponential, ~80ms time constant).
        if let Some(target) = self.smooth_scroll_target {
            let cur = self.scroll.offset();
            let dt = self.smooth_scroll_last.elapsed().as_secs_f32().min(0.05);
            self.smooth_scroll_last = Instant::now();
            if (f32::from(target.y - cur.y)).abs() < 0.5 {
                self.scroll.set_offset(target);
                self.smooth_scroll_target = None;
            } else {
                let f = 1.0 - (-dt * 16.0).exp();
                let ny = f32::from(cur.y) + f32::from(target.y - cur.y) * f;
                self.scroll.set_offset(point(cur.x, px(ny)));
                window.request_animation_frame();
            }
        } else {
            self.smooth_scroll_last = Instant::now();
        }
        if self.map_anim.is_some()
            || matches!(
                self.tunnel_state,
                Some(TunnelState::Connecting { .. }) | Some(TunnelState::Disconnecting(_))
            )
        {
            window.request_animation_frame();
        }
        let nav_dur = std::time::Duration::from_millis(450);
        let transitioning =
            self.nav_prev.is_some() && self.nav_start.elapsed() < nav_dur;
        if self.nav_prev.is_some() && !transitioning {
            self.nav_prev = None;
        }
        let screen_el: gpui::Div = if transitioning {
            // Slide distances are in content-box space (inside the
            // border/shadow frame).
            let win_w = f32::from(window.bounds().size.width) - WINDOW_FRAME * 2.0;
            let win_h = f32::from(window.bounds().size.height) - WINDOW_FRAME * 2.0;
            // (new_from, old_to, old_in_front) per upstream
            // transition-hooks.ts transforms.
            let (new_from, old_to, old_front) = match self.nav_kind {
                NavKind::Show => ((0.0, win_h), (0.0, 0.0), false),
                NavKind::Push => ((win_w, 0.0), (-0.33 * win_w, 0.0), false),
                NavKind::Pop => ((-0.33 * win_w, 0.0), (win_w, 0.0), true),
                NavKind::Dismiss => ((0.0, 0.0), (0.0, win_h), true),
            };
            window.request_animation_frame();
            let prev_screen = self.nav_prev.clone().unwrap();
            let current = self.screen.clone();
            let serial = self.nav_serial;
            let new_el = div()
                .absolute()
                .w(px(win_w))
                .h(px(win_h))
                .with_animation(
                    ("nav-new", serial),
                    Animation::new(nav_dur).with_easing(ease_in_out),
                    move |el, delta| {
                        let r = 1.0 - delta;
                        el.left(px(new_from.0 * r)).top(px(new_from.1 * r))
                    },
                )
                .child(self.render_screen_for(current, cx));
            // Namespace the outgoing screen's element ids for the
            // duration of the slide: both screens render simultaneously,
            // and shared stateful ids (page containers, rows, buttons)
            // made hover/press state flicker between the layers.
            crate::components::push_id_scope("nav-old");
            let prev_el = self.render_screen_for(prev_screen, cx);
            crate::components::pop_id_scope();
            let old_el = div()
                .absolute()
                .w(px(win_w))
                .h(px(win_h))
                .with_animation(
                    ("nav-old", serial),
                    Animation::new(nav_dur).with_easing(ease_in_out),
                    move |el, delta| el.left(px(old_to.0 * delta)).top(px(old_to.1 * delta)),
                )
                .child(prev_el);
            let mut wrap = div().size_full().relative();
            if old_front {
                wrap = wrap.child(new_el).child(old_el);
            } else {
                wrap = wrap.child(old_el).child(new_el);
            }
            wrap
        } else {
            div().size_full().child(self.render_screen(cx))
        };
        div()
            .size_full()
            .font_family(FONT_FAMILY)
            .text_color(rgb(WHITE))
            .on_action(cx.listener(|this, _: &crate::QuitApp, _, cx| {
                this.quit(cx);
            }))
            // Root-level drag tracking: during a button press the pointer
            // is grabbed by the window, so moves keep arriving even when
            // the cursor leaves the map (or the window) mid-drag.
            .on_mouse_move(cx.listener(|this, ev, window, cx| {
                this.on_map_mouse_move(ev, window, cx);
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, ev, _, cx| {
                    if this.map_drag.is_some() {
                        this.on_map_mouse_up(ev, cx);
                    }
                }),
            )
            // App card: the window surface itself is transparent, so the
            // border and drop shadow are drawn by the card in its frame
            // margin (layer-shell windows get neither from the
            // compositor). Contents clip to the rounded corners.
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .m(px(WINDOW_FRAME))
                    .border_1()
                    .border_color(a(WHITE, 0.18))
                    .shadow_lg()
                    .overflow_hidden()
                    .bg(rgb(DARK_BLUE))
                    .child(screen_el),
            )
    }
}
