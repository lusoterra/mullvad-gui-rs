//! Settings screens (hub, VPN, multihop, DAITA, interface, anti-censorship
//! and port pickers, split tunneling, API access methods, devices, app info,
//! support/problem report, settings import/export, debug, upgrade).

use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use gpui::{
    AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement,
    Styled, div, img, linear_color_stop, linear_gradient, prelude::FluentBuilder, px, rgb,
};
use mullvad_types::access_method::{AccessMethod, AccessMethodSetting};
use mullvad_types::constraints::Constraint;
use mullvad_types::relay_constraints::{
    LocationConstraint, LwoSettings, RelaySettings, SelectedObfuscation, ShadowsocksSettings,
    Udp2TcpObfuscationSettings, WireguardPortSettings,
};
use mullvad_types::settings::{DnsOptions, DnsState, SettingsKey, SettingsKeyList};
use mullvad_types::wireguard::{DaitaSettings, QuantumResistantState};
use talpid_types::net::proxy::{
    CustomProxy, Shadowsocks, ShadowsocksCipher, Socks5Local, Socks5Remote, SocksAuth,
};
use talpid_types::net::{Endpoint, IpVersion, TransportProtocol};

use crate::app::{MullvadApp, Screen};
use crate::components::*;
use crate::daemon::DaemonCmd;
use crate::theme::*;
use crate::views::fmt_date;

impl MullvadApp {
    fn scaffold(&mut self, cx: &mut Context<Self>, title: &str, children: Vec<AnyElement>) -> Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(screen_header(cx, title, true, None, None))
            .child(self.page(children))
    }

    fn nav_label_for_multihop(&self) -> &'static str {
        match self.relay_constraints() {
            Some(c) if c.wireguard_constraints.use_multihop => "On",
            _ => "Off",
        }
    }

    fn current_api_method_name(&self) -> String {
        match &self.current_api_method_id {
            Some(id) => self
                .api_methods
                .iter()
                .find(|m| m.get_id() == *id)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "Custom".into()),
            None => "Automatic".into(),
        }
    }

    pub fn settings_hub_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        let gap = |children: &mut Vec<AnyElement>| {
            children.push(div().h(px(12.)).into_any_element());
        };
        // Official grouping: [DAITA, Multihop, VPN settings, User
        // interface] in one card, then solo cards, then
        // [Support, App info] in one card.
        children.push(nav_group(vec![
            nav_group_row(
                cx,
                "s-daita",
                "DAITA",
                Some(if s.tunnel_options.wireguard.daita.enabled {
                    "On".into()
                } else {
                    "Off".into()
                }),
                Screen::DaitaSettings,
            ),
            nav_group_row(
                cx,
                "s-multihop",
                &self.tr("Multihop"),
                Some(self.nav_label_for_multihop().into()),
                Screen::MultihopSettings,
            ),
            nav_group_row(
                cx,
                "s-vpn",
                &self.tr("VPN settings"),
                None,
                Screen::VpnSettings,
            ),
            nav_group_row(
                cx,
                "s-interface",
                "User interface",
                None,
                Screen::InterfaceSettings,
            ),
        ]));
        gap(&mut children);
        children.push(nav_card_row(
            cx,
            "s-split",
            "Split tunneling",
            None,
            Screen::SplitTunneling,
        ));
        gap(&mut children);
        children.push(nav_card_row(
            cx,
            "s-api",
            "API access methods",
            Some(self.current_api_method_name()),
            Screen::ApiAccessMethods,
        ));
        gap(&mut children);
        children.push(nav_group(vec![
            nav_group_row(cx, "s-support", &self.tr("Support"), None, Screen::Support),
            nav_group_row(
                cx,
                "s-appinfo",
                &self.tr("App info"),
                Some(if self.daemon_version.is_empty() {
                    "…".into()
                } else {
                    self.daemon_version.clone()
                }),
                Screen::AppInfo,
            ),
        ]));
        gap(&mut children);
        children.push(nav_card_row(
            cx,
            "s-debug",
            "Developer tools",
            None,
            Screen::Debug,
        ));
        children.push(div().h(px(16.)).into_any_element());
        children.push(
            button(
                cx,
                "settings-quit",
                &self.tr("Disconnect & quit"),
                BtnKind::Danger,
                true,
                handler(|this, _, cx| this.quit_disconnect(cx)),
            )
            .into_any_element(),
        );
        self.scaffold(cx, &self.tr("Settings"), children)
    }

    pub fn interface_settings_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        let notif = self.gui.enable_system_notifications;
        children.push(
            toggle_row(
                cx,
                "ui-notifications",
                "System notifications",
                Some("Show desktop notifications for connection state changes".into()),
                notif,
                true,
                handler(|this, _, cx| {
                    this.gui.enable_system_notifications = !this.gui.enable_system_notifications;
                    this.gui.save();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        let mono = self.gui.monochromatic_icon;
        children.push(
            toggle_row(
                cx,
                "ui-mono-icon",
                &self.tr("Monochromatic tray icon"),
                None,
                mono,
                true,
                handler(|this, _, cx| {
                    this.gui.monochromatic_icon = !this.gui.monochromatic_icon;
                    this.gui.save();
                    this.push_tray_state();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        let animate = self.gui.animate_map;
        children.push(
            toggle_row(
                cx,
                "ui-animate-map",
                &self.tr("Animate map"),
                None,
                animate,
                true,
                handler(|this, _, cx| {
                    this.gui.animate_map = !this.gui.animate_map;
                    this.gui.save();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        let start_min = self.gui.start_minimized;
        children.push(
            toggle_row(
                cx,
                "ui-start-min",
                &self.tr("Start minimized"),
                Some("Start with the window hidden in the tray".into()),
                start_min,
                true,
                handler(|this, _, cx| {
                    this.gui.start_minimized = !this.gui.start_minimized;
                    this.gui.save();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        children.push(
            nav_row(
                cx,
                "ui-language",
                &self.tr("Language"),
                Some("English".into()),
                None,
                Screen::Language,
            )
            .into_any_element(),
        );
        children.push(div().h(px(12.)).into_any_element());
        children.push(
            small_text(
                "On Linux the window always behaves as “unpinned”: closing it hides it to the \
             tray instead of quitting. Use the tray menu or Settings → Quit to exit.",
            )
            .into_any_element(),
        );
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, "User interface", children)
    }

    pub fn language_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        // Rows for the locales upstream ships (see desktop locale dirs).
        const LOCALES: &[(&str, &str)] = &[
            ("system", "System default (English)"),
            ("en", "English"),
            ("ar", "العربية"),
            ("da", "Dansk"),
            ("de", "Deutsch"),
            ("es", "Español"),
            ("fa", "فارسی"),
            ("fi", "Suomi"),
            ("fr", "Français"),
            ("it", "Italiano"),
            ("ja", "日本語"),
            ("ko", "한국어"),
            ("my", "မြန်မာ"),
            ("nb", "Norsk bokmål"),
            ("nl", "Nederlands"),
            ("pl", "Polski"),
            ("pt", "Português"),
            ("ru", "Русский"),
            ("sv", "Svenska"),
            ("th", "ไทย"),
            ("tr", "Türkçe"),
            ("uk", "Українська"),
            ("zh-CN", "简体中文"),
            ("zh-TW", "繁體中文"),
        ];
        for (code, name) in LOCALES {
            let selected = (self.gui.preferred_locale == *code)
                || (self.gui.preferred_locale == "system" && *code == "system");
            let code_s = code.to_string();
            children.push(
                radio_row(
                    cx,
                    &format!("lang-{code}"),
                    name,
                    None,
                    selected,
                    handler(move |this, _, cx| {
                        this.gui.preferred_locale = code_s.clone();
                        this.gui.save();
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, &self.tr("Language"), children)
    }

    pub fn vpn_settings_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));

        // Auto-start / auto-connect (Electron semantics)
        children.push(section_title("Startup").into_any_element());
        let autostart = self.autostart;
        children.push(
            toggle_row(
                cx,
                "vpn-autostart",
                "Auto-start Mullvad VPN",
                Some("Launch the app when you log in to your computer".into()),
                autostart,
                true,
                handler(|this, _, cx| {
                    let v = !this.autostart;
                    this.set_autostart(v);
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        let gui_auto = self.gui.auto_connect;
        children.push(
            toggle_row(
                cx,
                "vpn-autoconnect",
                &self.tr("Auto-connect"),
                Some("Connect automatically when the app starts".into()),
                gui_auto,
                true,
                handler(|this, _, cx| {
                    this.gui.auto_connect = !this.gui.auto_connect;
                    this.gui.save();
                    this.recompute_auto_connect();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );

        children.push(section_title("Network").into_any_element());
        let allow_lan = s.allow_lan;
        children.push(
            toggle_row(
                cx,
                "vpn-lan",
                "Allow LAN",
                Some("Allow communication with devices on your local network".into()),
                allow_lan,
                true,
                handler(|this, _, cx| {
                    let v = !this.settings_or_default().allow_lan;
                    this.send(DaemonCmd::SetAllowLan(v));
                    if let Some(st) = &mut this.settings {
                        st.allow_lan = v;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());

        // DNS content blockers
        children.push(section_title(&self.tr("DNS content blockers")).into_any_element());
        let dns = &s.tunnel_options.dns_options;
        let blockers: [(&str, &str, bool); 6] = [
            ("block_ads", "Block ads", dns.default_options.block_ads),
            (
                "block_trackers",
                "Block trackers",
                dns.default_options.block_trackers,
            ),
            (
                "block_malware",
                "Block malware",
                dns.default_options.block_malware,
            ),
            (
                "block_adult",
                "Block adult content",
                dns.default_options.block_adult_content,
            ),
            (
                "block_gambling",
                "Block gambling",
                dns.default_options.block_gambling,
            ),
            (
                "block_social",
                "Block social media",
                dns.default_options.block_social_media,
            ),
        ];
        for (key, label, value) in blockers {
            let key_s = key.to_string();
            children.push(
                toggle_row(
                    cx,
                    &format!("dns-{key}"),
                    label,
                    None,
                    value,
                    true,
                    handler(move |this, _, cx| {
                        let mut opts = this.settings_or_default().tunnel_options.dns_options;
                        match key_s.as_str() {
                            "block_ads" => {
                                opts.default_options.block_ads = !opts.default_options.block_ads
                            }
                            "block_trackers" => {
                                opts.default_options.block_trackers =
                                    !opts.default_options.block_trackers
                            }
                            "block_malware" => {
                                opts.default_options.block_malware =
                                    !opts.default_options.block_malware
                            }
                            "block_adult" => {
                                opts.default_options.block_adult_content =
                                    !opts.default_options.block_adult_content
                            }
                            "block_gambling" => {
                                opts.default_options.block_gambling =
                                    !opts.default_options.block_gambling
                            }
                            _ => {
                                opts.default_options.block_social_media =
                                    !opts.default_options.block_social_media
                            }
                        }
                        this.send(DaemonCmd::SetDnsOptions(opts.clone()));
                        if let Some(st) = &mut this.settings {
                            st.tunnel_options.dns_options = opts;
                        }
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }

        // Custom DNS
        children.push(section_title("Custom DNS server").into_any_element());
        if dns.state == DnsState::Custom {
            children.push(
                small_text("Custom DNS servers are in use. Content blockers above are inactive.")
                    .into_any_element(),
            );
            for addr in &dns.custom_options.addresses {
                let addr_s = addr.to_string();
                let a = addr_s.clone();
                children.push(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .py(px(8.))
                        .px(px(16.))
                        .child(
                            div()
                                .text_size(px(15.))
                                .text_color(rgb(WHITE))
                                .child(addr_s),
                        )
                        .child(
                            div()
                                .id(sid(&format!("dns-del-{a}")))
                                .cursor_pointer()
                                .child(icon("icon-remove-circle", px(20.)).text_color(rgb(RED)))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        let mut opts =
                                            this.settings_or_default().tunnel_options.dns_options;
                                        opts.custom_options
                                            .addresses
                                            .retain(|x| x.to_string() != a);
                                        if opts.custom_options.addresses.is_empty() {
                                            opts.state = DnsState::Default;
                                        }
                                        this.send(DaemonCmd::SetDnsOptions(opts.clone()));
                                        if let Some(st) = &mut this.settings {
                                            st.tunnel_options.dns_options = opts;
                                        }
                                        cx.notify();
                                    }),
                                ),
                        )
                        .into_any_element(),
                );
            }
        } else {
            children.push(small_text("No custom DNS servers configured.").into_any_element());
        }
        children.push(div().h(px(6.)).into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .items_center()
                .child(div().flex_1().child(self.custom_dns_input.clone()))
                .child(
                    div()
                        .id(sid("dns-add"))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(px(4.))
                        .bg(rgb(GREEN_80))
                        .text_size(px(14.))
                        .text_color(rgb(WHITE))
                        .cursor_pointer()
                        .child(self.tr("Add"))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let text = this.input_text(&this.custom_dns_input.clone(), cx);
                                match IpAddr::from_str(text.trim()) {
                                    Ok(ip) => {
                                        let mut opts =
                                            this.settings_or_default().tunnel_options.dns_options;
                                        opts.state = DnsState::Custom;
                                        if !opts.custom_options.addresses.contains(&ip) {
                                            opts.custom_options.addresses.push(ip);
                                        }
                                        this.send(DaemonCmd::SetDnsOptions(opts.clone()));
                                        if let Some(st) = &mut this.settings {
                                            st.tunnel_options.dns_options = opts;
                                        }
                                        this.custom_dns_input
                                            .update(cx, |i, cx| i.set_content("", cx));
                                    }
                                    Err(_) => {
                                        this.set_banner(
                                            format!("“{text}” is not a valid IP address."),
                                            "error",
                                        );
                                    }
                                }
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),
        );

        children.push(section_title("Security & privacy").into_any_element());
        let lockdown = s.lockdown_mode;
        children.push(
            toggle_row(
                cx,
                "vpn-lockdown",
                &self.tr("Lockdown mode"),
                Some("Block all network traffic when the VPN is disconnected".into()),
                lockdown,
                true,
                handler(|this, _, cx| {
                    let v = !this.settings_or_default().lockdown_mode;
                    this.send(DaemonCmd::SetLockdownMode(v));
                    if let Some(st) = &mut this.settings {
                        st.lockdown_mode = v;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        let qr_on = s.tunnel_options.wireguard.quantum_resistant == QuantumResistantState::On;
        children.push(
            toggle_row(
                cx,
                "vpn-qr",
                &self.tr("Quantum-resistant tunnel"),
                Some("Protect against future quantum computers harvesting your traffic".into()),
                qr_on,
                true,
                handler(|this, _, cx| {
                    let cur = this
                        .settings_or_default()
                        .tunnel_options
                        .wireguard
                        .quantum_resistant;
                    let next = if cur == QuantumResistantState::On {
                        QuantumResistantState::Off
                    } else {
                        QuantumResistantState::On
                    };
                    this.send(DaemonCmd::SetQuantumResistant(next));
                    if let Some(st) = &mut this.settings {
                        st.tunnel_options.wireguard.quantum_resistant = next;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        children.push(
            nav_row(
                cx,
                "vpn-killswitch",
                &self.tr("Kill switch"),
                None,
                None,
                Screen::KillSwitch,
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        children.push(
            nav_row(
                cx,
                "vpn-anti",
                &self.tr("Anti-censorship"),
                None,
                Some(s.obfuscation_settings.selected_obfuscation.to_string()),
                Screen::AntiCensorship,
            )
            .into_any_element(),
        );

        children.push(section_title("WireGuard").into_any_element());
        let ipv6_on = s.tunnel_options.generic.enable_ipv6;
        children.push(
            toggle_row(
                cx,
                "vpn-ipv6",
                "Enable IPv6",
                None,
                ipv6_on,
                true,
                handler(|this, _, cx| {
                    let v = !this
                        .settings_or_default()
                        .tunnel_options
                        .generic
                        .enable_ipv6;
                    this.send(DaemonCmd::SetEnableIpv6(v));
                    if let Some(st) = &mut this.settings {
                        st.tunnel_options.generic.enable_ipv6 = v;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        // IP version radio
        children.push(
            div()
                .px(px(16.))
                .pt(px(8.))
                .child(
                    div()
                        .text_size(px(15.))
                        .text_color(rgb(WHITE))
                        .child("IP version"),
                )
                .into_any_element(),
        );
        let ipv = normal(&s.relay_settings).map(|c| c.wireguard_constraints.ip_version.clone());
        let ipv_options: [(Option<IpVersion>, &str); 3] = [
            (None, "Automatic"),
            (Some(IpVersion::V4), "IPv4"),
            (Some(IpVersion::V6), "IPv6"),
        ];
        for (value, label) in ipv_options {
            let selected = match (&ipv, value) {
                (Some(Constraint::Any), None) => true,
                (Some(Constraint::Only(v)), Some(w)) => *v == w,
                _ => false,
            };
            children.push(
                radio_row(
                    cx,
                    &format!("ipv-{label}"),
                    label,
                    None,
                    selected,
                    handler(move |this, _, cx| {
                        let v = value;
                        this.with_settings(|st| {
                            let c = MullvadApp::relay_constraints_mut(st);
                            c.wireguard_constraints.ip_version = match v {
                                Some(v) => Constraint::Only(v),
                                None => Constraint::Any,
                            };
                        });
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        // MTU
        children.push(div().h(px(8.)).into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .items_center()
                .child(div().flex_1().child(self.mtu_input.clone()))
                .child(
                    div()
                        .id(sid("mtu-save"))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(px(4.))
                        .bg(rgb(BLUE_80))
                        .text_size(px(14.))
                        .text_color(rgb(WHITE))
                        .cursor_pointer()
                        .child("Save MTU")
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let text = this.input_text(&this.mtu_input.clone(), cx);
                                let text = text.trim();
                                let parsed: Option<u16> = if text.is_empty() {
                                    None
                                } else {
                                    match text.parse::<u16>() {
                                        Ok(v) if v != 0 => Some(v),
                                        _ => {
                                            this.set_banner(
                                                format!("“{text}” is not a valid MTU value."),
                                                "error",
                                            );
                                            cx.notify();
                                            return;
                                        }
                                    }
                                };
                                this.send(DaemonCmd::SetWireguardMtu(parsed));
                                if let Some(st) = &mut this.settings {
                                    st.tunnel_options.wireguard.mtu = parsed;
                                }
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),
        );
        children.push(divider().into_any_element());

        // WireGuard key rotation
        children.push(section_title("WireGuard key").into_any_element());
        match &self.wireguard_key {
            Some(key) => {
                children.push(small_text("Public key:").into_any_element());
                children.push(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(CHALK))
                        .child(key.key.to_base64())
                        .into_any_element(),
                );
                children.push(
                    small_text(format!("Created {}", fmt_date(&key.created))).into_any_element(),
                );
            }
            None => children.push(small_text("Loading key…").into_any_element()),
        }
        let rotation = s.tunnel_options.wireguard.rotation_interval;
        let rotation_desc = match &rotation {
            Some(iv) => format!("Rotate every {} days", iv.as_duration().as_secs() / 86400),
            None => "Rotate every 30 days (default)".to_string(),
        };
        children.push(small_text(rotation_desc).into_any_element());
        children.push(div().h(px(6.)).into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .children(vec![
                    (div().flex_1().child(button(
                        cx,
                        "wg-rotate-now",
                        "Rotate now",
                        BtnKind::Ghost,
                        true,
                        handler(|this, _, cx| {
                            this.send(DaemonCmd::RotateWireguardKey);
                            this.send(DaemonCmd::GetWireguardKey);
                            this.set_banner("WireGuard key rotated.", "info");
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
                    (div().flex_1().child(button(
                        cx,
                        "wg-rotate-7d",
                        "Auto-rotate: 7 days",
                        BtnKind::Ghost,
                        true,
                        handler(|this, _, cx| {
                            this.send(DaemonCmd::SetRotationInterval(
                                std::time::Duration::from_secs(7 * 86400),
                            ));
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
                ])
                .into_any_element(),
        );
        children.push(
            div()
                .pt(px(8.))
                .child(button(
                    cx,
                    "wg-rotate-default",
                    "Auto-rotate: default (30 days)",
                    BtnKind::Ghost,
                    true,
                    handler(|this, _, cx| {
                        this.send(DaemonCmd::ResetRotationInterval);
                        cx.notify();
                    }),
                ))
                .into_any_element(),
        );

        children.push(section_title("Advanced").into_any_element());
        children.push(
            nav_row(
                cx,
                "vpn-server-override",
                &self.tr("Server IP override"),
                None,
                None,
                Screen::SettingsImport,
            )
            .into_any_element(),
        );
        let userspace = s.tunnel_options.wireguard.userspace;
        children.push(
            toggle_row(
                cx,
                "vpn-userspace-toggle",
                "Force userspace WireGuard",
                Some("Use the userspace WireGuard implementation instead of the kernel one".into()),
                userspace,
                true,
                handler(|this, _, cx| {
                    let v = !this
                        .settings_or_default()
                        .tunnel_options
                        .wireguard
                        .userspace;
                    this.send(DaemonCmd::SetUserspaceWireguard(v));
                    if let Some(st) = &mut this.settings {
                        st.tunnel_options.wireguard.userspace = v;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );

        self.scaffold(cx, &self.tr("VPN settings"), children)
    }

    pub fn multihop_settings_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let enabled = normal(&s.relay_settings)
            .map(|c| c.wireguard_constraints.use_multihop)
            .unwrap_or(false);
        let entry_label = normal(&s.relay_settings)
            .and_then(|c| match &c.wireguard_constraints.entry_location {
                Constraint::Only(l) => Some(this_label(self, l)),
                Constraint::Any => None,
            })
            .unwrap_or_else(|| "Automatic".into());
        let mut children: Vec<AnyElement> = vec![
            section_title(&self.tr("Multihop")).into_any_element(),
            div()
                .w_full()
                .child(img("images/multihop-illustration.svg").w_full().h(px(110.)))
                .into_any_element(),
            small_text(
                "Multihop routes your traffic into one WireGuard server and out another,                  making it harder to trace. This results in increased latency but                  increases anonymity online.",
            )
            .into_any_element(),
            div()
                .w_full()
                .rounded(px(8.))
                .bg(rgb(BLUE_20))
                .px(px(16.))
                .py(px(14.))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(15.))
                        .text_color(rgb(WHITE))
                        .child(self.tr("Enable")),
                )
                .child(switch(
                    cx,
                    "multihop-enable",
                    enabled,
                    true,
                    handler(|this, _, cx| {
                        let v = !this
                            .relay_constraints()
                            .map(|c| c.wireguard_constraints.use_multihop)
                            .unwrap_or(false);
                        this.with_settings(|st| {
                            MullvadApp::relay_constraints_mut(st)
                                .wireguard_constraints
                                .use_multihop = v;
                        });
                        cx.notify();
                    }),
                ))
                .into_any_element(),
            setting_row(
                "multihop-entry-location",
                row_label("Entry location", None),
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(text_secondary())
                            .child(entry_label.clone()),
                    )
                    .child(icon("icon-chevron-right", px(18.)).text_color(text_secondary())),
                Some(handler(|this, _, cx| {
                    this.picking_entry = true;
                    this.navigate(Screen::SelectLocation, cx);
                })),
                cx,
            )
            .into_any_element(),
            setting_row(
                "multihop-entry-filter",
                row_label("Entry server filter", None),
                icon("icon-chevron-right", px(18.)).text_color(text_secondary()),
                Some(handler(|this, _, cx| {
                    this.filter_entry = true;
                    this.navigate(Screen::LocationFilter, cx);
                })),
                cx,
            )
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, &self.tr("Multihop"), children)
    }

    pub fn daita_settings_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let daita: DaitaSettings = s.tunnel_options.wireguard.daita.clone();
        let multihop_on = normal(&s.relay_settings)
            .map(|c| c.wireguard_constraints.use_multihop)
            .unwrap_or(false);
        let mut children: Vec<AnyElement> = vec![section_title("DAITA").into_any_element()];
        if daita.enabled && multihop_on {
            children.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(icon("icon-info-circle", px(16.)).text_color(text_secondary()))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .text_size(px(12.))
                            .text_color(text_secondary())
                            .child(self.tr(
                                "Multihop is being used to enable DAITA for your selected location",
                            )),
                    )
                    .into_any_element(),
            );
        }

        // Information carousel, mirroring the official DAITA view: two
        // slides with Mullvad's own illustrations and the upstream
        // copy, prev/next controls and position dots.
        let slide = self.daita_slide % 2;
        let mut slide_texts: Vec<&str> = Vec::new();
        if slide == 0 {
            slide_texts.push(
                "Attention: This increases network traffic and will also negatively affect \
                 speed, latency, and battery usage. Use with caution on limited plans.",
            );
            slide_texts.push(
                "DAITA (Defence against AI-guided Traffic Analysis) hides patterns in your \
                 encrypted VPN traffic.",
            );
            slide_texts.push(
                "By using sophisticated AI it\u{2019}s possible to analyze the traffic of data \
                 packets going in and out of your device (even if the traffic is encrypted).",
            );
        } else {
            slide_texts.push(
                "If an observer monitors these data packets, DAITA makes it significantly \
                 harder for them to identify which websites you are visiting or with whom \
                 you are communicating.",
            );
            slide_texts.push(
                "DAITA does this by carefully adding network noise and making all network \
                 packets the same size.",
            );
            slide_texts.push(
                "Not all our servers are DAITA-enabled. Therefore, we use multihop \
                 automatically to enable DAITA with any server.",
            );
        }
        let slide_els: Vec<AnyElement> = slide_texts
            .iter()
            .map(|t| {
                div()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(rgb(CHALK))
                    .child(self.tr(t))
                    .into_any_element()
            })
            .collect();
        let next_slide = (slide + 1) % 2;
        let prev_slide = (slide + 2 - 1) % 2;
        children.push(
            div()
                .w_full()
                .rounded(px(8.))
                .bg(rgb(BLUE_10))
                .p(px(12.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .child(
                            img(if slide == 0 {
                                "images/daita-off-illustration.svg"
                            } else {
                                "images/daita-on-illustration.svg"
                            })
                            .h(px(96.)),
                        )
                        .into_any_element(),
                )
                .children(slide_els)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .child(icon_btn_with_id(
                            cx,
                            "daita-prev",
                            "icon-chevron-left",
                            px(18.),
                            handler(move |this, _, cx| {
                                this.daita_slide = prev_slide;
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(4.))
                                .child(if slide == 0 {
                                    div().size(px(6.)).rounded_full().bg(rgb(WHITE)).into_any_element()
                                } else {
                                    div()
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(a(WHITE, 0.3))
                                        .into_any_element()
                                })
                                .child(if slide == 1 {
                                    div().size(px(6.)).rounded_full().bg(rgb(WHITE)).into_any_element()
                                } else {
                                    div()
                                        .size(px(6.))
                                        .rounded_full()
                                        .bg(a(WHITE, 0.3))
                                        .into_any_element()
                                }),
                        )
                        .child(icon_btn_with_id(
                            cx,
                            "daita-next",
                            "icon-chevron-right",
                            px(18.),
                            handler(move |this, _, cx| {
                                this.daita_slide = next_slide;
                                cx.notify();
                            }),
                        ))
                        .into_any_element(),
                )
                .into_any_element(),
        );

        // The switches in one contiguous card, official style.
        let direct_only = !daita.use_multihop_if_necessary;
        let mut toggle_card: Vec<AnyElement> = Vec::new();
        toggle_card.push(
            setting_row(
                "daita-enable",
                row_label(&self.tr("Enable"), None),
                switch(
                    cx,
                    "daita-enable-switch",
                    daita.enabled,
                    true,
                    handler(|this, _, cx| {
                        let mut next = this
                            .settings_or_default()
                            .tunnel_options
                            .wireguard
                            .daita
                            .clone();
                        next.enabled = !next.enabled;
                        this.send(DaemonCmd::SetDaita(next.clone()));
                        if let Some(st) = &mut this.settings {
                            st.tunnel_options.wireguard.daita = next;
                        }
                        cx.notify();
                    }),
                ),
                None,
                cx,
            )
            .into_any_element(),
        );
        toggle_card.push(
            setting_row(
                "daita-direct-only",
                row_label(&self.tr("Direct only"), None),
                switch(
                    cx,
                    "daita-direct-only-switch",
                    direct_only,
                    daita.enabled,
                    handler(|this, _, cx| {
                        let mut next = this
                            .settings_or_default()
                            .tunnel_options
                            .wireguard
                            .daita
                            .clone();
                        next.use_multihop_if_necessary = !next.use_multihop_if_necessary;
                        this.send(DaemonCmd::SetDaita(next.clone()));
                        if let Some(st) = &mut this.settings {
                            st.tunnel_options.wireguard.daita = next;
                        }
                        cx.notify();
                    }),
                ),
                None,
                cx,
            )
            .into_any_element(),
        );
        children.push(
            div()
                .w_full()
                .rounded(px(8.))
                .bg(rgb(BLUE_20))
                .px(px(4.))
                .py(px(4.))
                .flex()
                .flex_col()
                .when(direct_only && daita.enabled, |card| {
                    card.child(
                        div()
                            .mx(px(12.))
                            .child(divider())
                            .child(
                                div()
                                    .px(px(0.))
                                    .py(px(10.))
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .text_color(text_secondary())
                                    .child(self.trf(
                                        "By enabling \u{201c}%(directOnly)s\u{201d} you will have to \
                                         manually select a server that is %(daita)s-enabled. This can cause you \
                                         to end up in a blocked state until you have selected a compatible \
                                         server in the \u{201c}Select location\u{201d} view.",
                                        &[
                                            ("daita", "DAITA".into()),
                                            ("directOnly", self.tr("Direct only")),
                                        ],
                                    )),
                            ),
                    )
                })
                .children(toggle_card)
                .into_any_element(),
        );
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, "DAITA", children)
    }

    pub fn kill_switch_view(&mut self, cx: &mut Context<Self>) -> Div {
        let children = vec![
            (body_text(
                "The kill switch is always active while Mullvad is connected: if the tunnel \
                 drops unexpectedly, all traffic outside the tunnel is blocked to prevent leaks.",
            ))
            .into_any_element(),
            (div().h(px(10.))).into_any_element(),
            (body_text(
                "For protection even while disconnected, enable Lockdown mode in VPN settings. \
                 It blocks all network traffic until you connect.",
            ))
            .into_any_element(),
        ];
        self.scaffold(cx, &self.tr("Kill switch"), children)
    }

    // ---------- Anti-censorship ----------

    fn obfuscation_label(&self, selected: &SelectedObfuscation) -> &'static str {
        match selected {
            SelectedObfuscation::Auto => "Automatic",
            SelectedObfuscation::Off => "Off",
            SelectedObfuscation::WireguardPort => "WireGuard port",
            SelectedObfuscation::Udp2Tcp => "UDP over TCP",
            SelectedObfuscation::Shadowsocks => "Shadowsocks",
            SelectedObfuscation::Quic => "QUIC",
            SelectedObfuscation::Lwo => "Lightweight WireGuard obfuscation",
        }
    }

    pub fn anti_censorship_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let current = s.obfuscation_settings.selected_obfuscation.clone();
        let mut children: Vec<AnyElement> = vec![
            (body_text(
                "Obfuscation methods disguise WireGuard traffic so it can pass networks that \
                 try to block or throttle VPN connections.",
            ))
            .into_any_element(),
            (div().h(px(8.))).into_any_element(),
        ];
        let methods: [SelectedObfuscation; 7] = [
            SelectedObfuscation::Auto,
            SelectedObfuscation::Off,
            SelectedObfuscation::WireguardPort,
            SelectedObfuscation::Udp2Tcp,
            SelectedObfuscation::Shadowsocks,
            SelectedObfuscation::Quic,
            SelectedObfuscation::Lwo,
        ];
        for method in methods {
            let label = self.obfuscation_label(&method);
            let selected = current == method;
            let m = method.clone();
            let port_screen = match method {
                SelectedObfuscation::WireguardPort => Some(Screen::WireguardPort),
                SelectedObfuscation::Udp2Tcp => Some(Screen::Udp2Tcp),
                SelectedObfuscation::Shadowsocks => Some(Screen::Shadowsocks),
                SelectedObfuscation::Lwo => Some(Screen::Lwo),
                _ => None,
            };
            let mut row: AnyElement = radio_row(
                cx,
                &format!("obf-{label}"),
                label,
                match method {
                    SelectedObfuscation::Auto => Some("Let Mullvad pick the best method".into()),
                    SelectedObfuscation::Off => Some("Connect directly with WireGuard".into()),
                    SelectedObfuscation::Quic => Some("Hide WireGuard inside QUIC traffic".into()),
                    _ => None,
                },
                selected,
                handler(move |this, _, cx| {
                    let m = m.clone();
                    if let Some(st) = &mut this.settings {
                        st.obfuscation_settings.selected_obfuscation = m.clone();
                    }
                    let mut obs = this.settings_or_default().obfuscation_settings;
                    obs.selected_obfuscation = m;
                    this.send(DaemonCmd::SetObfuscationSettings(obs));
                    cx.notify();
                }),).into_any_element();
            if let Some(screen) = port_screen {
                row = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().child(row))
                    .child(
                        div()
                            .id(sid(&format!("obf-port-{label}")))
                            .px(px(8.))
                            .cursor_pointer()
                            .child(icon("icon-chevron-right", px(20.)).text_color(text_secondary()))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.navigate(screen.clone(), cx);
                                }),
                            ),
                    )
                    .into_any_element();
            }
            children.push(row);
        }
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, &self.tr("Anti-censorship"), children)
    }

    pub fn port_picker_view(&mut self, cx: &mut Context<Self>, title: &str) -> Div {
        let s = self.settings_or_default();
        let obs = &s.obfuscation_settings;
        let (method, current_port) = match self.screen {
            Screen::WireguardPort => (SelectedObfuscation::WireguardPort, obs.wireguard_port.get()),
            Screen::Udp2Tcp => (SelectedObfuscation::Udp2Tcp, obs.udp2tcp.port),
            Screen::Shadowsocks => (SelectedObfuscation::Shadowsocks, obs.shadowsocks.port),
            _ => (SelectedObfuscation::Lwo, obs.lwo.port),
        };
        let mut ports: Vec<u16> = Vec::new();
        if let Some(list) = &self.relay_list {
            let ed = &list.wireguard;
            match method {
                SelectedObfuscation::WireguardPort => {
                    for r in &ed.port_ranges {
                        for p in r.clone() {
                            ports.push(p);
                        }
                    }
                }
                SelectedObfuscation::Shadowsocks => {
                    for r in &ed.shadowsocks_port_ranges {
                        for p in r.clone() {
                            ports.push(p);
                        }
                    }
                }
                SelectedObfuscation::Udp2Tcp => ports.extend(ed.udp2tcp_ports.iter().copied()),
                _ => {
                    // LWO has no dedicated port list in EndpointData; offer
                    // the common WireGuard ports plus the current one.
                    ports.extend([51820u16, 53, 1194, 443, 80]);
                    if let Constraint::Only(p) = current_port
                        && !ports.contains(&p)
                    {
                        ports.push(p);
                    }
                }
            }
        }
        ports.sort();
        ports.dedup();

        let mut children: Vec<AnyElement> = vec![
            (radio_row(
                cx,
                "port-auto",
                &self.tr("Automatic"),
                Some("Let Mullvad choose the port".into()),
                current_port == Constraint::Any,
                handler(move |this, _, cx| {
                    this.set_obfuscation_port(None);
                    cx.notify();
                }),
            ))
            .into_any_element(),
            (divider()).into_any_element(),
        ];
        for &port in &ports {
            let selected = current_port == Constraint::Only(port);
            children.push(
                radio_row(
                    cx,
                    &format!("port-{port}"),
                    &port.to_string(),
                    None,
                    selected,
                    handler(move |this, _, cx| {
                        this.set_obfuscation_port(Some(port));
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        if ports.is_empty() {
            children.push(
                small_text("Loading available ports from the relay list…").into_any_element(),
            );
        }
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, title, children)
    }

    fn set_obfuscation_port(&mut self, port: Option<u16>) {
        let constraint = match port {
            Some(p) => Constraint::Only(p),
            None => Constraint::Any,
        };
        let mut obs = self.settings_or_default().obfuscation_settings;
        match self.screen {
            Screen::WireguardPort => {
                obs.selected_obfuscation = SelectedObfuscation::WireguardPort;
                obs.wireguard_port = WireguardPortSettings::from(constraint);
            }
            Screen::Udp2Tcp => {
                obs.selected_obfuscation = SelectedObfuscation::Udp2Tcp;
                obs.udp2tcp = Udp2TcpObfuscationSettings { port: constraint };
            }
            Screen::Shadowsocks => {
                obs.selected_obfuscation = SelectedObfuscation::Shadowsocks;
                obs.shadowsocks = ShadowsocksSettings { port: constraint };
            }
            _ => {
                obs.selected_obfuscation = SelectedObfuscation::Lwo;
                obs.lwo = LwoSettings { port: constraint };
            }
        }
        self.send(DaemonCmd::SetObfuscationSettings(obs.clone()));
        if let Some(st) = &mut self.settings {
            st.obfuscation_settings = obs;
        }
    }

    // ---------- Split tunneling (Linux) ----------

    pub fn split_tunneling_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        // Official Linux copy: launch an app from the list to run it
        // outside the tunnel. (The daemon-side `mullvad-exclude`
        // command keeps working independently of this view.)
        children.push(
            body_text(self.tr(
                "Click on an app to launch it. Its traffic will bypass the VPN tunnel \
                 until you close it.",
            ))
            .into_any_element(),
        );
        children.push(
            small_text("Tip: the mullvad-exclude command works too: mullvad-exclude firefox")
                .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(self.split_search_input.clone().into_any_element());

        let query = self.input_text(&self.split_search_input, cx).to_lowercase();
        children.push(section_title("Applications").into_any_element());
        if !self.desktop_apps_loaded || self.desktop_apps.is_empty() {
            children.push(small_text("Loading applications…").into_any_element());
        }
        const PROBLEMATIC: &[&str] = &[
            "brave",
            "chromium",
            "firefox",
            "google-chrome",
            "opera",
            "mate-terminal",
            "xfce4-terminal",
            "gnome-terminal",
        ];
        for app in self
            .desktop_apps
            .iter()
            .filter(|a| query.is_empty() || a.name.to_lowercase().contains(&query))
            .take(200)
        {
            let problematic = PROBLEMATIC.iter().any(|p| {
                app.exec.to_lowercase().contains(p) || app.name.to_lowercase().contains(p)
            });
            let app_name = app.name.clone();
            let app_exec = app.exec.clone();
            let mut row = div()
                .w_full()
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .py(px(8.))
                .px(px(8.));
            if let Some(icon_path) = &app.icon_path {
                row = row.child(img(icon_path.clone()).size(px(28.)));
            } else {
                row = row.child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("icon-device", px(20.)).text_color(text_secondary())),
                );
            }
            row = row.child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(15.))
                            .text_color(rgb(WHITE))
                            .truncate()
                            .child(app_name.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(text_secondary())
                            .truncate()
                            .child(if problematic {
                                "Warning: may launch in an existing process"
                            } else {
                                "Launch without VPN"
                            }),
                    ),
            );
            // Gradient fade so long names dissolve under the Launch button
            // (which sits on top of the text, like in the official client).
            row = row.child(
                div()
                    .absolute()
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .w(px(120.))
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(Hsla::from(rgb(DARK_BLUE)).alpha(0.), 0.),
                        linear_color_stop(Hsla::from(rgb(DARK_BLUE)).alpha(1.), 1.),
                    )),
            );
            // Launch button (absolute, on top of the fading text)
            let launch_app = crate::linux::DesktopApp {
                id: app.id.clone(),
                name: app.name.clone(),
                exec: app_exec.clone(),
                icon: app.icon.clone(),
                icon_path: app.icon_path.clone(),
                path: app.path.clone(),
            };
            row = row.child(
                div()
                    .id(sid(&format!("split-launch-{}", app.id)))
                    .absolute()
                    .right(px(8.))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(GREEN_80))
                            .text_size(px(13.))
                            .text_color(rgb(WHITE))
                            .cursor_pointer()
                            .child(self.tr("Launch"))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |_this, _, _, cx| {
                                    let app = launch_app.clone();
                                    cx.spawn(async move |this, cx| {
                                        let result = cx
                                            .background_executor()
                                            .spawn(
                                                async move { crate::linux::launch_excluded(&app) },
                                            )
                                            .await;
                                        let _ = this.update(cx, |this, cx| {
                                            match result {
                                                Ok(()) => {}
                                                Err(e) => this.set_banner(e, "error"),
                                            }
                                            this.send(DaemonCmd::GetSplitTunnelProcesses);
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                }),
                            ),
                    ),
            );
            let _ = app_name;
            children.push(row.into_any_element());
            children.push(divider().into_any_element());
        }

        // Browse for a binary
        children.push(div().h(px(8.)).into_any_element());
        children.push(
            button(
                cx,
                "split-browse",
                "Browse for application…",
                BtnKind::Ghost,
                true,
                handler(|_this, _, cx| {
                    let me = cx.entity().clone();
                    cx.spawn(async move |_this, cx| {
                        let rx = cx.update(|app| {
                            app.prompt_for_paths(gpui::PathPromptOptions {
                                files: true,
                                directories: false,
                                multiple: false,
                                prompt: Some("Select application".into()),
                            })
                        });
                        if let Ok(Ok(Some(paths))) = rx.await {
                            let _ = me.update(cx, |this, cx| {
                                for path in paths {
                                    let name = path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_else(|| path.display().to_string());
                                    this.desktop_apps.push(crate::linux::DesktopApp {
                                        id: format!("browse-{}", path.display()),
                                        name,
                                        exec: path.display().to_string(),
                                        icon: None,
                                        icon_path: None,
                                        path: path.clone(),
                                    });
                                    this.gui
                                        .browsed_for_split_tunneling_applications
                                        .push(path.display().to_string());
                                }
                                this.gui.save();
                                cx.notify();
                            });
                        }
                    })
                    .detach();
                }),
            )
            .into_any_element(),
        );

        // Running excluded processes
        children.push(section_title("Running excluded apps").into_any_element());
        if self.excluded_pids.is_empty() {
            children.push(small_text("No apps are currently excluded.").into_any_element());
        }
        for pid in self.excluded_pids.clone() {
            let cmdline = std::fs::read_to_string(format!("/proc/{pid}/cmdline"))
                .map(|s| {
                    s.trim_end_matches('\0')
                        .split('\0')
                        .next()
                        .unwrap_or("unknown")
                        .to_string()
                })
                .unwrap_or_else(|_| "process ended".into());
            let exe_name = std::path::Path::new(&cmdline)
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or(cmdline);
            children.push(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py(px(8.))
                    .px(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .text_color(rgb(WHITE))
                                    .child(exe_name),
                            )
                            .child(small_text(format!("PID {pid}"))),
                    )
                    .child(
                        div()
                            .id(sid(&format!("split-remove-{pid}")))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(RED_80))
                            .text_size(px(13.))
                            .text_color(rgb(WHITE))
                            .cursor_pointer()
                            .child("Include in VPN")
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.send(DaemonCmd::RemoveSplitTunnelProcess(pid));
                                    this.send(DaemonCmd::GetSplitTunnelProcesses);
                                    cx.notify();
                                }),
                            ),
                    )
                    .into_any_element(),
            );
            children.push(divider().into_any_element());
        }

        self.scaffold(cx, "Split tunneling", children)
    }

    // ---------- API access methods ----------

    pub fn api_access_methods_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        children.push(
            body_text(
                "API access methods control how the app reaches the Mullvad API to fetch relays \
             and account data. This matters on networks that block Mullvad's servers.",
            )
            .into_any_element(),
        );
        if let Some(result) = &self.api_test_result {
            children.push(div().h(px(8.)).into_any_element());
            children.push(info_banner(result, "info").into_any_element());
        }
        children.push(section_title("Methods").into_any_element());
        if self.api_methods.is_empty() {
            children.push(small_text("Loading API access methods…").into_any_element());
        }
        let current_id = self.current_api_method_id;
        for method in self.api_methods.clone() {
            let is_current = current_id == Some(method.get_id());
            let is_custom = method.as_custom().is_some();
            let kind_label = match method.as_custom() {
                None => match &method.access_method {
                    AccessMethod::BuiltIn(b) => b.canonical_name(),
                    _ => "Built-in".into(),
                },
                Some(CustomProxy::Socks5Local(_)) => "SOCKS5 (local)".into(),
                Some(CustomProxy::Socks5Remote(_)) => "SOCKS5 (remote)".into(),
                Some(CustomProxy::Shadowsocks(_)) => "Shadowsocks".into(),
            };
            children.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(10.))
                    .px(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .text_color(rgb(WHITE))
                                    .child(method.name.clone()),
                            )
                            .child(if is_current {
                                div()
                                    .px(px(8.))
                                    .py(px(2.))
                                    .rounded(px(4.))
                                    .bg(rgb(GREEN_40))
                                    .text_size(px(12.))
                                    .text_color(rgb(WHITE))
                                    .child(self.tr("In use"))
                            } else {
                                div()
                                    .text_size(px(12.))
                                    .text_color(text_secondary())
                                    .child(kind_label.clone())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(14.))
                            .text_size(px(13.))
                            .text_color(rgb(CHALK))
                            .children({
                                let mut btns: Vec<AnyElement> = Vec::new();
                                let mid = method.get_id();
                                if !is_current {
                                    btns.push(
                                        div()
                                            .id(sid(&format!("api-use-{mid}")))
                                            .cursor_pointer()
                                            .text_color(rgb(CHALK))
                                            .child(self.tr("Use"))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.current_api_method_id = Some(mid);
                                                    this.send(DaemonCmd::SetAccessMethod(mid));
                                                    cx.notify();
                                                }),
                                            )
                                            .into_any_element(),
                                    );
                                }
                                let mid2 = method.get_id();
                                btns.push(
                                    div()
                                        .id(sid(&format!("api-test-{mid2}")))
                                        .cursor_pointer()
                                        .text_color(rgb(CHALK))
                                        .child(self.tr("Test"))
                                        .on_mouse_up(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.api_test_result = Some("Testing…".into());
                                                this.send(DaemonCmd::TestAccessMethod(mid2));
                                                cx.notify();
                                            }),
                                        )
                                        .into_any_element(),
                                );
                                if is_custom {
                                    let mid3 = method.get_id();
                                    let m_clone = method.clone();
                                    btns.push(
                                        div()
                                            .id(sid(&format!("api-edit-{mid3}")))
                                            .cursor_pointer()
                                            .text_color(rgb(CHALK))
                                            .child(self.tr("Edit"))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.editing_api_method_id = Some(mid3);
                                                    this.prefill_api_edit(&m_clone, cx);
                                                    this.navigate(Screen::EditApiAccessMethod, cx);
                                                }),
                                            )
                                            .into_any_element(),
                                    );
                                    let mid4 = method.get_id();
                                    btns.push(
                                        div()
                                            .id(sid(&format!("api-del-{mid4}")))
                                            .cursor_pointer()
                                            .text_color(rgb(RED))
                                            .child(self.tr("Delete"))
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.send(DaemonCmd::RemoveAccessMethod(mid4));
                                                    this.send(DaemonCmd::FetchAccessMethods);
                                                    cx.notify();
                                                }),
                                            )
                                            .into_any_element(),
                                    );
                                }
                                btns
                            }),
                    )
                    .into_any_element(),
            );
            children.push(divider().into_any_element());
        }
        children.push(div().h(px(10.)).into_any_element());
        if self.api_methods.iter().any(|m| m.as_custom().is_some()) {
            children.push(
                button(
                    cx,
                    "api-clear-custom",
                    "Remove all custom methods",
                    BtnKind::Danger,
                    true,
                    handler(|this, _, cx| {
                        this.send(DaemonCmd::ClearCustomAccessMethods);
                        this.send(DaemonCmd::FetchAccessMethods);
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
            children.push(div().h(px(10.)).into_any_element());
        }
        children.push(
            button(
                cx,
                "api-add",
                "Add custom method",
                BtnKind::Primary,
                true,
                handler(|this, _, cx| {
                    this.editing_api_method_id = None;
                    this.api_proxy_kind = 1;
                    this.api_test_result = None;
                    this.api_name_input
                        .update(cx, |i, cx| i.set_content("", cx));
                    this.api_address_input
                        .update(cx, |i, cx| i.set_content("", cx));
                    this.api_port_input
                        .update(cx, |i, cx| i.set_content("", cx));
                    this.api_username_input
                        .update(cx, |i, cx| i.set_content("", cx));
                    this.api_password_input
                        .update(cx, |i, cx| i.set_content("", cx));
                    this.navigate(Screen::EditApiAccessMethod, cx);
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, "API access methods", children)
    }

    fn prefill_api_edit(&mut self, method: &AccessMethodSetting, cx: &mut Context<Self>) {
        self.api_name_input
            .update(cx, |i, cx| i.set_content(&method.name, cx));
        match method.as_custom() {
            Some(CustomProxy::Socks5Remote(s)) => {
                self.api_proxy_kind = 1;
                self.api_address_input
                    .update(cx, |i, cx| i.set_content(&s.endpoint.ip().to_string(), cx));
                self.api_port_input.update(cx, |i, cx| {
                    i.set_content(&s.endpoint.port().to_string(), cx)
                });
                if let Some(auth) = &s.auth {
                    self.api_username_input
                        .update(cx, |i, cx| i.set_content(auth.username(), cx));
                    // Passwords are never returned by the daemon; leave blank.
                    self.api_password_input
                        .update(cx, |i, cx| i.set_content("", cx));
                }
            }
            Some(CustomProxy::Socks5Local(s)) => {
                self.api_proxy_kind = 0;
                self.api_address_input.update(cx, |i, cx| {
                    i.set_content(&s.remote_endpoint.address.ip().to_string(), cx)
                });
                self.api_port_input
                    .update(cx, |i, cx| i.set_content(&s.local_port.to_string(), cx));
            }
            Some(CustomProxy::Shadowsocks(s)) => {
                self.api_proxy_kind = 2;
                self.api_cipher = s.cipher.to_string();
                self.api_address_input
                    .update(cx, |i, cx| i.set_content(&s.endpoint.ip().to_string(), cx));
                self.api_port_input.update(cx, |i, cx| {
                    i.set_content(&s.endpoint.port().to_string(), cx)
                });
            }
            None => {}
        }
    }

    pub fn edit_api_access_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        if let Some(result) = &self.api_test_result {
            children.push(info_banner(result, "info").into_any_element());
            children.push(div().h(px(8.)).into_any_element());
        }
        children.push(section_title(&self.tr("Type")).into_any_element());
        for (kind, label) in [
            (0u8, "SOCKS5 (local)"),
            (1, "SOCKS5 (remote)"),
            (2, "Shadowsocks"),
        ] {
            children.push(
                radio_row(
                    cx,
                    &format!("api-kind-{kind}"),
                    label,
                    None,
                    self.api_proxy_kind == kind,
                    handler(move |this, _, cx| {
                        this.api_proxy_kind = kind;
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }
        children.push(section_title(&self.tr("Name")).into_any_element());
        children.push(self.api_name_input.clone().into_any_element());
        children.push(section_title("Server address").into_any_element());
        children.push(self.api_address_input.clone().into_any_element());
        children.push(
            section_title(if self.api_proxy_kind == 0 {
                "Local port"
            } else {
                "Server port"
            })
            .into_any_element(),
        );
        children.push(self.api_port_input.clone().into_any_element());

        if self.api_proxy_kind == 1 {
            children.push(section_title("Authentication (optional)").into_any_element());
            children.push(self.api_username_input.clone().into_any_element());
            children.push(div().h(px(6.)).into_any_element());
            children.push(self.api_password_input.clone().into_any_element());
        }
        if self.api_proxy_kind == 2 {
            children.push(section_title(&self.tr("Cipher")).into_any_element());
            if self.shadowsocks_ciphers.is_empty() {
                children.push(small_text("Loading ciphers…").into_any_element());
            }
            for cipher in self.shadowsocks_ciphers.clone() {
                let selected = self.api_cipher == cipher;
                let c = cipher.clone();
                children.push(
                    radio_row(
                        cx,
                        &format!("api-cipher-{cipher}"),
                        &cipher,
                        None,
                        selected,
                        handler(move |this, _, cx| {
                            this.api_cipher = c.clone();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                );
            }
            children.push(section_title(&self.tr("Password")).into_any_element());
            children.push(self.api_password_input.clone().into_any_element());
        }

        children.push(div().h(px(14.)).into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(10.))
                .children(vec![
                    (div().flex_1().child(button(
                        cx,
                        "api-test-custom",
                        &self.tr("Test"),
                        BtnKind::Ghost,
                        true,
                        handler(|this, _, cx| {
                            match this.build_custom_proxy(cx) {
                                Ok(proxy) => {
                                    this.api_test_result = Some("Testing…".into());
                                    this.send(DaemonCmd::TestCustomAccessMethod(proxy));
                                }
                                Err(e) => this.set_banner(e, "error"),
                            }
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
                    (div().flex_1().child(button(
                        cx,
                        "api-save",
                        &self.tr("Save"),
                        BtnKind::Primary,
                        true,
                        handler(|this, _, cx| {
                            let name = this
                                .input_text(&this.api_name_input.clone(), cx)
                                .trim()
                                .to_string();
                            if name.is_empty() {
                                this.set_banner("Give the method a name.", "warning");
                                cx.notify();
                                return;
                            }
                            match this.build_custom_proxy(cx) {
                                Ok(proxy) => {
                                    match this.editing_api_method_id {
                                        Some(id) => {
                                            let setting = AccessMethodSetting::with_id(
                                                id,
                                                name,
                                                true,
                                                AccessMethod::Custom(proxy),
                                            );
                                            this.send(DaemonCmd::UpdateAccessMethod(setting));
                                        }
                                        None => {
                                            this.send(DaemonCmd::AddAccessMethod {
                                                name,
                                                enabled: true,
                                                method: AccessMethod::Custom(proxy),
                                            });
                                        }
                                    }
                                    this.send(DaemonCmd::FetchAccessMethods);
                                    this.go_back(cx);
                                }
                                Err(e) => this.set_banner(e, "error"),
                            }
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
                ])
                .into_any_element(),
        );
        self.scaffold(cx, "API access method", children)
    }

    fn build_custom_proxy(&self, cx: &mut Context<Self>) -> Result<CustomProxy, String> {
        let addr_text = self.input_text(&self.api_address_input, cx);
        let port_text = self.input_text(&self.api_port_input, cx);
        let ip: IpAddr = IpAddr::from_str(addr_text.trim())
            .map_err(|_| format!("“{addr_text}” is not a valid IP address"))?;
        let port: u16 = port_text
            .trim()
            .parse()
            .map_err(|_| format!("“{port_text}” is not a valid port"))?;
        match self.api_proxy_kind {
            0 => Ok(CustomProxy::Socks5Local(Socks5Local {
                remote_endpoint: Endpoint::from_socket_address(
                    SocketAddr::new(ip, port),
                    TransportProtocol::Tcp,
                ),
                local_port: port,
            })),
            2 => {
                let default_cipher = self
                    .shadowsocks_ciphers
                    .first()
                    .cloned()
                    .unwrap_or_default();
                let cipher = ShadowsocksCipher::new(if self.api_cipher.is_empty() {
                    default_cipher.as_str()
                } else {
                    &self.api_cipher
                })
                .map_err(|e| format!("Invalid cipher: {e}"))?;
                let password = self.input_text(&self.api_password_input, cx);
                Ok(CustomProxy::Shadowsocks(Shadowsocks::new(
                    SocketAddr::new(ip, port),
                    cipher,
                    password,
                )))
            }
            _ => {
                let username = self.input_text(&self.api_username_input, cx);
                let password = self.input_text(&self.api_password_input, cx);
                let auth = if username.trim().is_empty() {
                    None
                } else {
                    Some(
                        SocksAuth::new(username, password)
                            .map_err(|e| format!("Invalid SOCKS5 authentication: {e}"))?,
                    )
                };
                Ok(CustomProxy::Socks5Remote(Socks5Remote {
                    endpoint: SocketAddr::new(ip, port),
                    auth,
                }))
            }
        }
    }

    // ---------- Devices ----------

    pub fn manage_devices_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (body_text(
                "Devices connected to your account. Removing a device revokes it immediately.",
            ))
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        let current_device_id = match &self.device_state {
            mullvad_types::device::DeviceState::LoggedIn(ad) => Some(ad.device.id.to_string()),
            _ => None,
        };
        if self.devices.is_empty() {
            children.push(div().h(px(10.)).into_any_element());
            children.push(small_text("Loading devices…").into_any_element());
        }
        for device in self.devices.clone() {
            let is_current = current_device_id.as_deref() == Some(device.id.to_string().as_str());
            let did = device.id.to_string();
            children.push(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py(px(12.))
                    .px(px(16.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .text_color(rgb(WHITE))
                                    .child(device.pretty_name()),
                            )
                            .child(small_text(format!("Created {}", fmt_date(&device.created)))),
                    )
                    .child(if is_current {
                        div()
                            .px(px(8.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(rgb(GREEN_40))
                            .text_size(px(12.))
                            .text_color(rgb(WHITE))
                            .child("This device")
                            .into_any_element()
                    } else {
                        div()
                            .id(sid(&format!("remove-device-{did}")))
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(4.))
                            .bg(rgb(RED_80))
                            .text_size(px(13.))
                            .text_color(rgb(WHITE))
                            .cursor_pointer()
                            .child(self.tr("Remove"))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(acc) = this.current_account_number() {
                                        this.send(DaemonCmd::RemoveDevice {
                                            account: acc.clone(),
                                            device_id: did.clone(),
                                        });
                                        this.send(DaemonCmd::ListDevices(acc));
                                    }
                                    cx.notify();
                                }),
                            )
                            .into_any_element()
                    })
                    .into_any_element(),
            );
            children.push(divider().into_any_element());
        }
        self.scaffold(cx, &self.tr("Manage devices"), children)
    }

    // ---------- App info / changelog / upgrade ----------

    pub fn app_info_view(&mut self, cx: &mut Context<Self>) -> Div {
        let s = self.settings_or_default();
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));

        if let Some(info) = &self.version_info {
            if !info.current_version_supported {
                children.push(info_banner(
                    "This Mullvad version is no longer supported. Please update as soon as possible.",
                    "error",
                ).into_any_element());
                children.push(div().h(px(8.)).into_any_element());
            }
            if let Some(upgrade) = &info.suggested_upgrade {
                children.push(
                    nav_row(
                        cx,
                        "appinfo-update",
                        &self.tr("Update available"),
                        Some(format!("Version {}", upgrade.version)),
                        None,
                        Screen::AppUpgrade,
                    )
                    .into_any_element(),
                );
                children.push(divider().into_any_element());
            }
        }
        children.push(
            nav_row(
                cx,
                "appinfo-changelog",
                "What's new",
                None,
                None,
                Screen::Changelog,
            )
            .into_any_element(),
        );
        children.push(divider().into_any_element());
        children.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(12.))
                .px(px(16.))
                .child(row_label(&self.tr("Version"), None))
                .child(div().text_size(px(15.)).text_color(rgb(WHITE)).child(
                    if self.daemon_version.is_empty() {
                        "…".into()
                    } else {
                        self.daemon_version.clone()
                    },
                ))
                .into_any_element(),
        );
        children.push(divider().into_any_element());
        children.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(12.))
                .px(px(16.))
                .child(row_label("GUI version", None))
                .child(
                    div()
                        .text_size(px(15.))
                        .text_color(rgb(WHITE))
                        .child(env!("CARGO_PKG_VERSION")),
                )
                .into_any_element(),
        );
        children.push(divider().into_any_element());
        let beta = s.show_beta_releases;
        children.push(
            toggle_row(
                cx,
                "appinfo-beta",
                "Beta releases",
                Some("Receive notifications about beta updates".into()),
                beta,
                true,
                handler(|this, _, cx| {
                    let v = !this.settings_or_default().show_beta_releases;
                    this.send(DaemonCmd::SetShowBetaReleases(v));
                    if let Some(st) = &mut this.settings {
                        st.show_beta_releases = v;
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(div().h(px(8.)).into_any_element());
        children.push(
            button(
                cx,
                "appinfo-check-updates",
                "Check for updates",
                BtnKind::Ghost,
                true,
                handler(|this, _, cx| {
                    this.send(DaemonCmd::FetchVersionInfo);
                    this.set_banner("Checking for updates…", "info");
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, &self.tr("App info"), children)
    }

    pub fn changelog_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        if let Some(upgrade) = self
            .version_info
            .as_ref()
            .and_then(|i| i.suggested_upgrade.as_ref())
        {
            children
                .push(section_title(&format!("Version {}", upgrade.version)).into_any_element());
            for line in upgrade.changelog.lines() {
                children.push(body_text(line.to_string()).into_any_element());
            }
        }
        children.push(
            section_title(&format!("Mullvad {} (daemon)", self.daemon_version)).into_any_element(),
        );
        children.push(
            body_text(
                "The changelog for the installed daemon release is published by Mullvad with \
             each release. This native GUI lists the full upstream changelog for the \
             suggested upgrade above when one is available.",
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            button(
                cx,
                "changelog-open-web",
                "Open full changelog on the web",
                BtnKind::Ghost,
                true,
                handler(|_, _, _| {
                    crate::linux::open_url(
                        "https://github.com/mullvad/mullvadvpn-app/blob/main/CHANGELOG.md",
                    );
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, "What's new", children)
    }

    pub fn app_upgrade_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        match self
            .version_info
            .as_ref()
            .and_then(|i| i.suggested_upgrade.as_ref())
        {
            Some(upgrade) => {
                children.push(
                    section_title(&format!("Version {}", upgrade.version)).into_any_element(),
                );
                for line in upgrade.changelog.lines().take(40) {
                    children.push(body_text(line.to_string()).into_any_element());
                }
                if let Some(progress) = &self.upgrade_progress {
                    children.push(div().h(px(8.)).into_any_element());
                    children.push(info_banner(progress, "info").into_any_element());
                }
                children.push(div().h(px(12.)).into_any_element());
                children.push(
                    small_text(
                        "On Linux, Mullvad updates are normally delivered through your system \
                     package manager. The daemon can still download and verify the update here.",
                    )
                    .into_any_element(),
                );
                children.push(div().h(px(10.)).into_any_element());
                children.push(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(10.))
                        .children(vec![
                            (div().flex_1().child(button(
                                cx,
                                "upgrade-abort",
                                "Abort",
                                BtnKind::Ghost,
                                true,
                                handler(|this, _, cx| {
                                    this.send(DaemonCmd::AppUpgradeAbort);
                                    cx.notify();
                                }),
                            )))
                            .into_any_element(),
                            (div().flex_1().child(button(
                                cx,
                                "upgrade-start",
                                &self.tr("Upgrade"),
                                BtnKind::Primary,
                                true,
                                handler(|this, _, cx| {
                                    this.upgrade_progress = Some("Starting upgrade…".into());
                                    this.send(DaemonCmd::StartAppUpgradeEvents);
                                    this.send(DaemonCmd::AppUpgrade);
                                    cx.notify();
                                }),
                            )))
                            .into_any_element(),
                        ])
                        .into_any_element(),
                );
            }
            None => {
                children.push(
                    body_text("No update is available. You are running the latest version.")
                        .into_any_element(),
                );
            }
        }
        self.scaffold(cx, &self.tr("Update available"), children)
    }

    // ---------- Settings import/export ----------

    pub fn settings_import_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        children.push(
            body_text(
                "Server IP overrides pin a relay hostname to specific IP addresses. You can also \
             import or export the full daemon settings as JSON.",
            )
            .into_any_element(),
        );
        let overrides = self
            .settings
            .as_ref()
            .map(|s| s.relay_overrides.clone())
            .unwrap_or_default();
        if overrides.is_empty() {
            children.push(div().h(px(8.)).into_any_element());
            children.push(small_text("No server IP overrides configured.").into_any_element());
        } else {
            children.push(section_title("Current overrides").into_any_element());
            for o in overrides {
                children.push(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .py(px(10.))
                        .px(px(16.))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .text_color(rgb(WHITE))
                                        .child(o.hostname.to_string()),
                                )
                                .child(small_text(format!(
                                    "{}{}",
                                    o.ipv4_addr_in.map(|v| v.to_string()).unwrap_or_default(),
                                    o.ipv6_addr_in
                                        .map(|v| format!(" / {v}"))
                                        .unwrap_or_default()
                                ))),
                        )
                        .into_any_element(),
                );
                children.push(divider().into_any_element());
            }
        }
        let add_override_input = self.override_input.clone();
        children.push(section_title("Add override").into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(8.))
                .items_center()
                .child(div().flex_1().child(add_override_input))
                .child(
                    div()
                        .id(sid("override-add"))
                        .px(px(14.))
                        .py(px(9.))
                        .rounded(px(4.))
                        .bg(rgb(GREEN_80))
                        .text_size(px(14.))
                        .text_color(rgb(WHITE))
                        .cursor_pointer()
                        .child(self.tr("Add"))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                let text = this.input_text(&this.override_input.clone(), cx);
                                match parse_override(&text) {
                                    Ok(o) => {
                                        this.send(DaemonCmd::SetRelayOverride(o));
                                        this.override_input
                                            .update(cx, |i, cx| i.set_content("", cx));
                                    }
                                    Err(e) => this.set_banner(e, "error"),
                                }
                                cx.notify();
                            }),
                        ),
                )
                .into_any_element(),
        );
        children.push(
            small_text("Format: hostname:ipv4,ipv6 (both parts optional after the colon).")
                .into_any_element(),
        );
        children.push(div().h(px(8.)).into_any_element());
        children.push(
            button(
                cx,
                "override-clear",
                "Clear all server IP overrides",
                BtnKind::Danger,
                true,
                handler(|this, _, cx| {
                    this.send(DaemonCmd::ClearRelayOverrides);
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(section_title("Settings file").into_any_element());
        children.push(
            button(
                cx,
                "settings-import-file",
                "Import settings from file…",
                BtnKind::Ghost,
                true,
                handler(|_this, _, cx| {
                    let me = cx.entity().clone();
                    cx.spawn(async move |_this, cx| {
                        let rx = cx.update(|app| {
                            app.prompt_for_paths(gpui::PathPromptOptions {
                                files: true,
                                directories: false,
                                multiple: false,
                                prompt: Some("Select settings JSON".into()),
                            })
                        });
                        if let Ok(Ok(Some(paths))) = rx.await {
                            for path in paths {
                                match std::fs::read_to_string(&path) {
                                    Ok(json) => {
                                        let _ = me.update(cx, |this, cx| {
                                            this.send(DaemonCmd::ApplyJsonSettings(json));
                                            this.set_banner("Settings imported.", "info");
                                            cx.notify();
                                        });
                                    }
                                    Err(e) => {
                                        let _ = me.update(cx, |this, cx| {
                                            this.set_banner(
                                                format!("Could not read file: {e}"),
                                                "error",
                                            );
                                            cx.notify();
                                        });
                                    }
                                }
                            }
                        }
                    })
                    .detach();
                }),
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            nav_row(
                cx,
                "settings-import-text",
                "Import settings from text",
                None,
                None,
                Screen::SettingsTextImport,
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            button(
                cx,
                "settings-export",
                "Export settings",
                BtnKind::Ghost,
                true,
                handler(|this, _, cx| {
                    this.send(DaemonCmd::ExportJsonSettings);
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        if let Some(json) = &self.exported_json {
            children.push(div().h(px(10.)).into_any_element());
            children.push(info_banner(json, "info").into_any_element());
        }
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            button(
                cx,
                "settings-reset",
                "Reset settings to defaults",
                BtnKind::Danger,
                true,
                handler(|this, _, cx| {
                    this.send(DaemonCmd::ResetSettings(SettingsKeyList {
                        keys: Vec::new(),
                    }));
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, &self.tr("Server IP override"), children)
    }

    pub fn settings_text_import_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));
        children.push(
            body_text(
                "Paste a settings JSON document below and press Import. Invalid JSON is rejected \
             by the daemon.",
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(self.import_text_input.clone().into_any_element());
        children.push(div().h(px(12.)).into_any_element());
        children.push(
            button(
                cx,
                "settings-text-import-btn",
                &self.tr("Import"),
                BtnKind::Primary,
                true,
                handler(|this, _, cx| {
                    let json = this.input_text(&this.import_text_input.clone(), cx);
                    if json.trim().is_empty() {
                        this.set_banner("Paste settings JSON first.", "warning");
                    } else {
                        this.send(DaemonCmd::ApplyJsonSettings(json));
                        this.set_banner("Settings import sent to the daemon.", "info");
                    }
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, "Import settings", children)
    }

    // ---------- Support / problem report / debug ----------

    pub fn support_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (nav_row(
                cx,
                "support-report",
                "Problem report",
                None,
                None,
                Screen::ProblemReport,
            ))
            .into_any_element(),
            (divider()).into_any_element(),
            (div()
                .id(sid("support-faq"))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(12.))
                .px(px(16.))
                .cursor_pointer()
                .hover(|s| s.bg(a(WHITE, 0.04)))
                .child(row_label("FAQ and guides", None))
                .child(icon("icon-external", px(18.)).text_color(text_secondary()))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|_, _, _, _| {
                        crate::linux::open_url("https://mullvad.net/en/help");
                    }),
                ))
            .into_any_element(),
            (divider()).into_any_element(),
            (div()
                .id(sid("support-community"))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(12.))
                .px(px(16.))
                .cursor_pointer()
                .hover(|s| s.bg(a(WHITE, 0.04)))
                .child(row_label("Support chat", None))
                .child(icon("icon-external", px(18.)).text_color(text_secondary()))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|_, _, _, _| {
                        crate::linux::open_url("https://mullvad.net/en/account/support/");
                    }),
                ))
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, &self.tr("Support"), children)
    }

    pub fn problem_report_view(&mut self, cx: &mut Context<Self>) -> Div {
        let outdated = self
            .version_info
            .as_ref()
            .is_some_and(|i| !i.current_version_supported);
        let mut children: Vec<AnyElement> = Vec::new();
        if outdated {
            children.push(
                info_banner(
                    "You are using an outdated version of Mullvad. Updating may fix the problem.",
                    "warning",
                )
                .into_any_element(),
            );
            children.push(div().h(px(8.)).into_any_element());
        }
        children.extend(self.with_banner(Vec::new()));
        children.push(
            body_text(
                "Problem reports include daemon and GUI logs (email addresses are redacted). \
             Describe what happened and we will get back to you.",
            )
            .into_any_element(),
        );
        children.push(section_title("Email address").into_any_element());
        children.push(self.problem_email_input.clone().into_any_element());
        children.push(section_title("Message").into_any_element());
        children.push(self.problem_msg_input.clone().into_any_element());
        children.push(div().h(px(14.)).into_any_element());
        if self.problem_report_id.is_some() {
            children.push(
                div()
                    .id(sid("problem-view-log"))
                    .w_full()
                    .rounded(px(6.))
                    .bg(rgb(BLUE_10))
                    .py(px(14.))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(CHALK))
                            .child("View collected log"),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            if let Some(path) = &this.problem_report_log_path {
                                crate::linux::open_path(path);
                            }
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
            children.push(div().h(px(10.)).into_any_element());
        }
        children.push(
            button(
                cx,
                "problem-send",
                if self.busy {
                    "Sending…"
                } else {
                    "Send problem report"
                },
                BtnKind::Primary,
                !self.busy,
                handler(|this, _, cx| {
                    let email = this
                        .input_text(&this.problem_email_input.clone(), cx)
                        .trim()
                        .to_string();
                    let message = this
                        .input_text(&this.problem_msg_input.clone(), cx)
                        .trim()
                        .to_string();
                    if email.is_empty() || !email.contains('@') {
                        this.set_banner("Enter a valid email address so we can reply.", "warning");
                        cx.notify();
                        return;
                    }
                    this.busy = true;
                    cx.spawn(async move |this, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(
                                async move { crate::linux::send_problem_report(&email, &message) },
                            )
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.busy = false;
                            match result {
                                Ok((id, path)) => {
                                    this.problem_report_id = Some(id);
                                    this.problem_report_log_path = Some(path);
                                    this.set_banner("Problem report sent. Thank you!", "info");
                                }
                                Err(e) => {
                                    this.set_banner(format!("Failed to send report: {e}"), "error")
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        self.scaffold(cx, "Problem report", children)
    }

    pub fn debug_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (body_text("Live daemon log output (via the management interface log stream)."))
                .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        children.push(div().h(px(8.)).into_any_element());
        if self.logs.is_empty() {
            children.push(small_text("Waiting for log lines from the daemon…").into_any_element());
        }
        for line in self.logs.iter().rev().take(200).rev() {
            children.push(
                div()
                    .text_size(px(11.))
                    .font_family("DejaVu Sans Mono")
                    .text_color(rgb(CHALK))
                    .child(line.clone())
                    .into_any_element(),
            );
        }
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(10.))
                .children(vec![
                    (div().flex_1().child(button(
                        cx,
                        "debug-clear-logs",
                        "Clear logs",
                        BtnKind::Ghost,
                        true,
                        handler(|this, _, cx| {
                            this.logs.clear();
                            cx.notify();
                        }),
                    )))
                    .into_any_element(),
                    (div().flex_1().child(button(
                        cx,
                        "debug-throw",
                        "Throw error (test)",
                        BtnKind::Danger,
                        true,
                        handler(|_, _, _| panic!("Intentional test panic from the debug screen")),
                    )))
                    .into_any_element(),
                ])
                .into_any_element(),
        );
        self.scaffold(cx, "Developer tools", children)
    }

    pub fn migrated_settings_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (div()
                .pt(px(16.))
                .flex()
                .justify_center()
                .child(icon("icon-info-circle", px(56.)).text_color(rgb(CHALK))))
            .into_any_element(),
            (section_title("Your settings were migrated")).into_any_element(),
            (body_text(
                "Mullvad recently changed how multihop and server filters work. Your previous \
                 settings have been migrated automatically: the multihop setting is now \
                 tri-state (Always / When needed / Never), and any server filters you had \
                 were copied to both the entry and exit filters.",
            ))
            .into_any_element(),
            (div().h(px(12.))).into_any_element(),
            (button(
                cx,
                "migration-continue",
                &self.tr("Continue"),
                BtnKind::Primary,
                true,
                handler(|this, _, cx| {
                    this.migration_pending = false;
                    if !this
                        .gui
                        .completed_settings_migrations
                        .iter()
                        .any(|v| v == "split-filter-migration")
                    {
                        this.gui
                            .completed_settings_migrations
                            .push("split-filter-migration".into());
                    }
                    this.gui.save();
                    this.send(DaemonCmd::ClearMigrationMessage);
                    this.replace_screen(Screen::Main, cx);
                }),
            ))
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        self.scaffold(cx, "Settings migrated", children)
    }
}

fn normal(s: &RelaySettings) -> Option<&mullvad_types::relay_constraints::RelayConstraints> {
    match s {
        RelaySettings::Normal(c) => Some(c),
        RelaySettings::CustomTunnelEndpoint(_) => None,
    }
}

fn this_label(app: &MullvadApp, loc: &LocationConstraint) -> String {
    app.location_label(loc)
}

fn parse_override(text: &str) -> Result<mullvad_types::relay_constraints::RelayOverride, String> {
    use mullvad_types::relay_constraints::RelayOverride;
    let text = text.trim();
    let (host, rest) = text
        .split_once(':')
        .ok_or_else(|| "Expected format hostname:ipv4,ipv6".to_string())?;
    if host.trim().is_empty() {
        return Err("Hostname is empty".into());
    }
    let mut ipv4 = None;
    let mut ipv6 = None;
    for part in rest.split(',').map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if let Ok(v4) = std::net::Ipv4Addr::from_str(part) {
            ipv4 = Some(v4);
        } else if let Ok(v6) = std::net::Ipv6Addr::from_str(part) {
            ipv6 = Some(v6);
        } else {
            return Err(format!("“{part}” is not a valid IP address"));
        }
    }
    if ipv4.is_none() && ipv6.is_none() {
        return Err("Provide at least one IP address after the colon".into());
    }
    Ok(RelayOverride {
        hostname: host.trim().to_string().into(),
        ipv4_addr_in: ipv4,
        ipv6_addr_in: ipv6,
    })
}

#[allow(dead_code)]
fn _unused(_: &dyn std::fmt::Debug) {
    let _ = DnsOptions::default();
    let _ = SettingsKey::RelaySettings;
}
