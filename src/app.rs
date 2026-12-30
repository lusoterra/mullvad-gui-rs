//! Root GPUI entity: application state, daemon-event application, navigation
//! and the top-level render dispatch. Individual screens live in `views.rs`.

use std::collections::HashSet;
use std::time::Instant;

use gpui::{
    AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    ScrollHandle, Styled, Window, div, rgb,
};
use mullvad_management_interface::client::DaemonEvent;
use mullvad_types::access_method::AccessMethodSetting;
use mullvad_types::account::{AccountData, VoucherSubmission};
use mullvad_types::constraints::Constraint;
use mullvad_types::device::{Device, DeviceState};
use mullvad_types::features::FeatureIndicators;
use mullvad_types::relay_constraints::{
    GeographicLocationConstraint, LocationConstraint, Ownership, RelayConstraints,
    RelaySettings,
};
use mullvad_types::relay_list::RelayList;
use mullvad_types::settings::Settings;
use mullvad_types::states::TunnelState;
use mullvad_types::version::AppVersionInfo;
use mullvad_types::wireguard::PublicKey;

use crate::daemon::{CmdTx, DaemonCmd, LoginError, UiEvent};
use crate::guisettings::GuiSettings;
use crate::linux::DesktopApp;
use crate::textinput::TextInput;
use crate::theme::*;
use crate::tray::{TrayAction, TrayIconState, TrayState};

#[derive(Debug, Clone, PartialEq, Eq)]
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
    TimeAdded,
    SetupFinished,
    Settings,
    InterfaceSettings,
    Language,
    VpnSettings,
    MultihopSettings,
    DaitaSettings,
    AntiCensorship,
    WireguardPort,
    Udp2Tcp,
    Shadowsocks,
    Lwo,
    KillSwitch,
    SplitTunneling,
    ApiAccessMethods,
    EditApiAccessMethod,
    ManageDevices,
    AppInfo,
    Changelog,
    AppUpgrade,
    SettingsImport,
    SettingsTextImport,
    Support,
    ProblemReport,
    Debug,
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
            | Screen::TimeAdded
            | Screen::SetupFinished
            | Screen::Settings
            | Screen::MigratedSettings => Screen::Main,
            Screen::InterfaceSettings
            | Screen::Language
            | Screen::VpnSettings
            | Screen::MultihopSettings
            | Screen::DaitaSettings
            | Screen::AntiCensorship
            | Screen::WireguardPort
            | Screen::Udp2Tcp
            | Screen::Shadowsocks
            | Screen::Lwo
            | Screen::KillSwitch
            | Screen::SplitTunneling
            | Screen::ApiAccessMethods
            | Screen::EditApiAccessMethod
            | Screen::ManageDevices
            | Screen::AppInfo
            | Screen::Changelog
            | Screen::AppUpgrade
            | Screen::SettingsImport
            | Screen::SettingsTextImport
            | Screen::Support
            | Screen::ProblemReport
            | Screen::Debug => Screen::Settings,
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
            Screen::TimeAdded => "Time added",
            Screen::SetupFinished => "Account created",
            Screen::Settings => "Settings",
            Screen::InterfaceSettings => "User interface",
            Screen::Language => "Language",
            Screen::VpnSettings => "VPN settings",
            Screen::MultihopSettings => "Multihop",
            Screen::DaitaSettings => "DAITA",
            Screen::AntiCensorship => "Anti-censorship",
            Screen::WireguardPort => "WireGuard port",
            Screen::Udp2Tcp => "UDP over TCP",
            Screen::Shadowsocks => "Shadowsocks",
            Screen::Lwo => "Lightweight WireGuard obfuscation",
            Screen::KillSwitch => "Kill switch",
            Screen::SplitTunneling => "Split tunneling",
            Screen::ApiAccessMethods => "API access methods",
            Screen::EditApiAccessMethod => "API access method",
            Screen::ManageDevices => "Manage devices",
            Screen::AppInfo => "App info",
            Screen::Changelog => "What's new",
            Screen::AppUpgrade => "Update available",
            Screen::SettingsImport => "Server IP override",
            Screen::SettingsTextImport => "Import settings",
            Screen::Support => "Support",
            Screen::ProblemReport => "Problem report",
            Screen::Debug => "Developer tools",
            Screen::MigratedSettings => "Settings migrated",
        }
    }
}

pub struct MullvadApp {
    pub cmd_tx: CmdTx,
    pub tray_tx: Option<tokio::sync::mpsc::UnboundedSender<TrayState>>,
    pub gui: GuiSettings,
    pub screen: Screen,
    pub history: Vec<Screen>,
    pub scroll: ScrollHandle,

    // Daemon state (source of truth lives in the daemon; these mirror it).
    pub daemon_connected: bool,
    pub ever_connected: bool,
    pub daemon_status: String,
    pub tunnel_state: Option<TunnelState>,
    pub settings: Option<Settings>,
    pub relay_list: Option<RelayList>,
    pub version_info: Option<AppVersionInfo>,
    pub daemon_version: String,
    pub device_state: DeviceState,
    pub account_history: Vec<String>,
    pub account_data: Option<AccountData>,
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
    pub creating_custom_list_for: Option<LocationConstraint>,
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

    // Split tunneling (Linux)
    pub desktop_apps: Vec<DesktopApp>,
    pub desktop_apps_loaded: bool,
    pub excluded_pids: Vec<i32>,

    // Problem report / debug / upgrade
    pub problem_report_id: Option<String>,
    pub problem_report_log_path: Option<std::path::PathBuf>,
    pub logs: Vec<String>,
    pub upgrade_progress: Option<String>,
    pub exported_json: Option<String>,

    // Text inputs
    pub login_input: Entity<TextInput>,
    pub voucher_input: Entity<TextInput>,
    pub location_search_input: Entity<TextInput>,
    pub custom_dns_input: Entity<TextInput>,
    pub mtu_input: Entity<TextInput>,
    pub port_input: Entity<TextInput>,
    pub custom_list_name_input: Entity<TextInput>,
    pub api_name_input: Entity<TextInput>,
    pub api_address_input: Entity<TextInput>,
    pub api_port_input: Entity<TextInput>,
    pub api_username_input: Entity<TextInput>,
    pub api_password_input: Entity<TextInput>,
    pub problem_email_input: Entity<TextInput>,
    pub problem_msg_input: Entity<TextInput>,
    pub import_text_input: Entity<TextInput>,
    pub override_input: Entity<TextInput>,
    pub split_search_input: Entity<TextInput>,

    pub autostart: bool,
    pub started_at: Instant,
    pub tray_frame: u8,
    pub quitting: bool,
    pub window_visible: bool,
}

impl MullvadApp {
    pub fn new(
        cx: &mut Context<Self>,
        cmd_tx: CmdTx,
        tray_tx: Option<tokio::sync::mpsc::UnboundedSender<TrayState>>,
        gui: GuiSettings,
    ) -> Self {
        let input = |cx: &mut Context<Self>, ph: &str| cx.new(|cx| TextInput::new(cx, ph, ""));
        let mut this = Self {
            cmd_tx,
            tray_tx,
            gui,
            screen: Screen::Launch,
            history: Vec::new(),
            scroll: ScrollHandle::default(),
            daemon_connected: false,
            ever_connected: false,
            daemon_status: "Connecting to the Mullvad daemon…".into(),
            tunnel_state: None,
            settings: None,
            relay_list: None,
            version_info: None,
            daemon_version: String::new(),
            device_state: DeviceState::LoggedOut,
            account_history: Vec::new(),
            account_data: None,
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
            creating_custom_list_for: None,
            creating_list: false,
            editing_custom_list: None,
            api_proxy_kind: 1,
            api_cipher: String::new(),
            devices: Vec::new(),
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
            problem_report_id: None,
            problem_report_log_path: None,
            logs: Vec::new(),
            upgrade_progress: None,
            exported_json: None,
            login_input: input(cx, "Account number"),
            voucher_input: input(cx, "Voucher code"),
            location_search_input: input(cx, "Search"),
            custom_dns_input: input(cx, "DNS server IP address"),
            mtu_input: input(cx, "MTU (empty = automatic)"),
            port_input: input(cx, "Port (empty = automatic)"),
            custom_list_name_input: input(cx, "List name"),
            api_name_input: input(cx, "Name"),
            api_address_input: input(cx, "Address"),
            api_port_input: input(cx, "Port"),
            api_username_input: input(cx, "Username (Shadowsocks)"),
            api_password_input: input(cx, "Password (Shadowsocks)"),
            problem_email_input: input(cx, "Email address"),
            problem_msg_input: input(cx, "Describe the problem…"),
            import_text_input: input(cx, "Paste settings JSON"),
            override_input: input(cx, "hostname:ipv4,ipv6"),
            split_search_input: input(cx, "Search applications"),
            autostart: crate::linux::autostart_enabled(),
            started_at: Instant::now(),
            tray_frame: 0,
            quitting: false,
            window_visible: true,
        };
        this
    }

    pub fn send(&self, cmd: DaemonCmd) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn input_text(&self, entity: &Entity<TextInput>, cx: &gpui::App) -> String {
        entity.read(cx).content().to_string()
    }

    pub fn set_banner(&mut self, msg: impl Into<String>, kind: &str) {
        self.banner = Some((msg.into(), kind.to_string()));
    }

    pub fn navigate(&mut self, target: Screen, cx: &mut Context<Self>) {
        if target != self.screen {
            self.history.push(self.screen.clone());
            self.screen = target;
            self.scroll = ScrollHandle::default();
        }
        self.banner = None;
        self.on_enter_screen(cx);
        cx.notify();
    }

    pub fn replace_screen(&mut self, target: Screen, cx: &mut Context<Self>) {
        self.screen = target;
        self.history.clear();
        self.scroll = ScrollHandle::default();
        self.on_enter_screen(cx);
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        let target = self.history.pop().unwrap_or_else(|| self.screen.parent());
        self.screen = target;
        self.scroll = ScrollHandle::default();
        self.banner = None;
        self.on_enter_screen(cx);
        cx.notify();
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
            Screen::Debug => {
                self.send(DaemonCmd::StartLogStream);
            }
            Screen::AppUpgrade => {
                self.send(DaemonCmd::StartAppUpgradeEvents);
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
        if self.screen != Screen::Debug {
            self.send(DaemonCmd::StopLogStream);
        }
    }

    pub fn current_account_number(&self) -> Option<String> {
        match &self.device_state {
            DeviceState::LoggedIn(ad) => Some(ad.account_number.to_string()),
            _ => self.account_history.last().cloned(),
        }
    }

    pub fn logout_number(&self) -> Option<String> {
        match &self.device_state {
            DeviceState::LoggedIn(ad) => Some(ad.account_number.to_string()),
            _ => None,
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

    pub fn set_location_constraint(&mut self, loc: LocationConstraint) {
        if self.picking_entry {
            self.with_settings(|s| {
                let c = Self::relay_constraints_mut(s);
                c.wireguard_constraints.entry_location = Constraint::Only(loc);
                if c.wireguard_constraints.multihop
                    == mullvad_types::relay_constraints::Multihop::Auto
                {
                    // Picking an entry only makes sense with multihop on.
                }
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
            .map(|c| c.name.clone())
            .unwrap_or_else(|| code.to_uppercase())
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
            .map(|c| c.name.clone())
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

    pub fn compute_tray_state(&self) -> TrayState {
        let (icon, connected, connecting, disconnected) = match &self.tunnel_state {
            Some(TunnelState::Connected { .. }) => (TrayIconState::Secured, true, false, false),
            Some(TunnelState::Connecting { .. }) => (TrayIconState::Securing, false, true, false),
            Some(TunnelState::Error(_)) => (TrayIconState::Notification, false, false, true),
            _ => (TrayIconState::Unsecured, false, false, true),
        };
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
            TrayAction::Activate { .. } => {
                self.toggle_window(cx);
            }
            TrayAction::Connect => self.connect(cx),
            TrayAction::Disconnect => self.disconnect(cx),
            TrayAction::Reconnect => self.reconnect(cx),
            TrayAction::Quit => self.quit(cx),
        }
    }

    pub fn quit(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        self.gui.save();
        cx.quit();
    }

    pub fn show_window(&mut self, cx: &mut Context<Self>) {
        self.window_visible = true;
        if let Some(handle) = crate::window_handle(cx) {
            let _ = handle.update(cx, |_, window, _| {
                window.activate_window();
            });
        }
        cx.activate(true);
        cx.notify();
    }

    pub fn hide_window(&mut self, cx: &mut Context<Self>) {
        self.window_visible = false;
        if let Some(handle) = crate::window_handle(cx) {
            let _ = handle.update(cx, |_, window, _| {
                window.minimize_window();
            });
        }
        cx.notify();
    }

    pub fn toggle_window(&mut self, cx: &mut Context<Self>) {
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
            UiEvent::DaemonVersion(v) => {
                self.daemon_version = v;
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
            UiEvent::AppUpgradeProgress(text) => {
                self.upgrade_progress = Some(text);
            }
            UiEvent::LogLine(line) => {
                self.logs.push(line);
                if self.logs.len() > 500 {
                    self.logs.drain(..self.logs.len() - 500);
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
                let prev_connected = self.tunnel_state.as_ref().is_some_and(|s| s.is_connected());
                let was_connecting = self
                    .tunnel_state
                    .as_ref()
                    .is_some_and(|s| s.is_connecting());
                self.busy = false;
                match &state {
                    TunnelState::Connected {
                        feature_indicators,
                        location,
                        ..
                    } => {
                        self.feature_indicators = Some(feature_indicators.clone());
                        if !prev_connected {
                            let loc = location
                                .as_ref()
                                .map(|l| {
                                    format!("{}, {}", l.city.clone().unwrap_or_default(), l.country)
                                })
                                .unwrap_or_else(|| self.selected_location_label());
                            self.system_notify("Connected to Mullvad", &loc, cx);
                        }
                    }
                    TunnelState::Connecting {
                        feature_indicators, ..
                    } => {
                        self.feature_indicators = Some(feature_indicators.clone());
                        if !was_connecting {
                            self.system_notify("Connecting to Mullvad", "", cx);
                        }
                    }
                    TunnelState::Disconnected { locked_down, .. } => {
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
                        }
                    }
                    TunnelState::Error(err) => {
                        self.set_banner(format!("Connection error: {err:?}"), "error");
                        self.system_notify("Mullvad connection error", &format!("{err:?}"), cx);
                    }
                    TunnelState::Disconnecting(_) => {}
                }
                self.tunnel_state = Some(state);
            }
            DaemonEvent::Settings(settings) => {
                self.settings = Some(settings);
            }
            DaemonEvent::RelayList(list) => {
                self.relay_list = Some(list);
            }
            DaemonEvent::AppVersionInfo(info) => {
                self.version_info = Some(info);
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
            #[cfg(feature = "custom-vpn")]
            DaemonEvent::CustomVpnSettings(_) => {}
        }
    }
}

impl gpui::Render for MullvadApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(DARK_BLUE))
            .font_family(FONT_FAMILY)
            .text_color(rgb(WHITE))
            .on_action(cx.listener(|this, _: &crate::QuitApp, _, cx| {
                this.quit(cx);
            }))
            .child(self.render_screen(cx))
    }
}
