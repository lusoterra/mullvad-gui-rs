//! Core screens (launch, login, main, location selection, account) as
//! inherent methods on `MullvadApp`. Settings screens are in `settings_views.rs`.

use std::collections::HashSet;

use gpui::{
    AnyElement, ClipboardItem, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, ParentElement, Pixels, StatefulInteractiveElement, Styled,
    div, img,
    px, rgb, prelude::FluentBuilder,
};
use mullvad_types::constraints::Constraint;
use mullvad_types::relay_constraints::{
    GeographicLocationConstraint, LocationConstraint, Ownership, Providers,
};
use mullvad_types::states::TunnelState;

use crate::app::{MullvadApp, PanelLevel, Screen};
use crate::components::*;
use crate::daemon::DaemonCmd;
use crate::map::{CityMarker, MarkerKind};
use crate::theme::*;

pub fn fmt_date(ts: &chrono::DateTime<chrono::Utc>) -> String {
    ts.format("%Y-%m-%d").to_string()
}

pub fn fmt_datetime(ts: &chrono::DateTime<chrono::Utc>) -> String {
    ts.format("%-d %b %Y, %H:%M").to_string()
}

/// Display label for an active-feature pill (sentence-case like the
/// official client's connection panel).
fn feature_label(ind: &mullvad_types::features::FeatureIndicator) -> String {
    use mullvad_types::features::FeatureIndicator as F;
    match ind {
        F::QuantumResistance => "Quantum resistance".into(),
        F::Multihop => "Multihop".into(),
        F::SplitTunneling => "Split tunneling".into(),
        F::LockdownMode => "Lockdown mode".into(),
        F::WireguardPort => "WireGuard port".into(),
        F::Udp2Tcp => "UDP-over-TCP".into(),
        F::Shadowsocks => "Shadowsocks".into(),
        F::Quic => "QUIC".into(),
        F::Lwo => "LWO".into(),
        F::LanSharing => "Allow LAN".into(),
        F::DnsContentBlockers => "DNS content blockers".into(),
        F::CustomDns => "Custom DNS".into(),
        F::ServerIpOverride => "Server IP override".into(),
        F::CustomMtu => "Custom MTU".into(),
        F::Daita => "DAITA".into(),
        F::DaitaMultihop => "DAITA multihop".into(),
    }
}

/// Settings screen a feature pill navigates to when clicked.
fn feature_target(ind: &mullvad_types::features::FeatureIndicator) -> Screen {
    use mullvad_types::features::FeatureIndicator as F;
    match ind {
        F::Daita | F::DaitaMultihop => Screen::DaitaSettings,
        F::Multihop => Screen::MultihopSettings,
        F::WireguardPort | F::Udp2Tcp | F::Shadowsocks | F::Quic | F::Lwo => Screen::AntiCensorship,
        F::SplitTunneling => Screen::SplitTunneling,
        F::ServerIpOverride => Screen::SettingsImport,
        _ => Screen::VpnSettings,
    }
}

pub fn fmt_duration(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days} days, {hours} hours")
    } else if hours > 0 {
        format!("{hours} hours, {mins} minutes")
    } else {
        format!("{mins} minutes")
    }
}

impl MullvadApp {
    pub fn render_screen(&mut self, cx: &mut Context<Self>) -> Div {
        let screen = self.screen.clone();
        self.render_screen_for(screen, cx)
    }

    pub fn render_screen_for(&mut self, screen: Screen, cx: &mut Context<Self>) -> Div {
        match screen {
            Screen::Launch => self.launch_view(cx),
            Screen::Login => self.login_view(cx),
            Screen::TooManyDevices => self.too_many_devices_view(cx),
            Screen::DeviceRevoked => self.device_revoked_view(cx),
            Screen::Main => self.main_view(cx),
            Screen::SelectLocation => self.select_location_view(cx),
            Screen::LocationFilter => self.location_filter_view(cx),
            Screen::Account => self.account_view(cx),
            Screen::Expired => self.expired_view(cx),
            Screen::RedeemVoucher => self.redeem_voucher_view(cx),
            Screen::VoucherSuccess => self.voucher_success_view(cx),
            Screen::SetupFinished => self.setup_finished_view(cx),
            Screen::Settings => self.settings_hub_view(cx),
            Screen::InterfaceSettings => self.interface_settings_view(cx),
            Screen::Language => self.language_view(cx),
            Screen::VpnSettings => self.vpn_settings_view(cx),
            Screen::MultihopSettings => self.multihop_settings_view(cx),
            Screen::DaitaSettings => self.daita_settings_view(cx),
            Screen::AntiCensorship => self.anti_censorship_view(cx),
            Screen::KillSwitch => self.kill_switch_view(cx),
            Screen::SplitTunneling => self.split_tunneling_view(cx),
            Screen::ApiAccessMethods => self.api_access_methods_view(cx),
            Screen::EditApiAccessMethod => self.edit_api_access_view(cx),
            Screen::ManageDevices => self.manage_devices_view(cx),
            Screen::SettingsImport => self.settings_import_view(cx),
            Screen::SettingsTextImport => self.settings_text_import_view(cx),
            Screen::MigratedSettings => self.migrated_settings_view(cx),
        }
    }

    /// Scrollable page body used by most screens. The wheel is
    /// intercepted on the content wrapper (which registers after the
    /// scroll container, so it sees the event first) and routed to the
    /// smooth-scroll goal instead of the container's line-jump.
    pub fn page(&mut self, cx: &mut Context<Self>, children: Vec<AnyElement>) -> AnyElement {
        let scroll = self.scroll.clone();
        let mut col = div()
            .id(sid("page-scroll"))
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&scroll);
        col = col.child(
            div()
                .flex()
                .flex_col()
                .px(px(16.))
                .pt(px(8.))
                .pb(px(24.))
                .gap(px(4.))
                .on_scroll(cx.listener(|this, ev, window, cx| {
                    this.on_page_wheel(ev, window, cx);
                }))
                .children(children),
        );
        col.into_any_element()
    }

    pub fn banner_view(&self) -> Option<Div> {
        self.banner
            .as_ref()
            .map(|(msg, kind)| info_banner(msg, kind))
    }

    pub fn with_banner(&self, mut children: Vec<AnyElement>) -> Vec<AnyElement> {
        if let Some(b) = self.banner_view() {
            children.insert(0, b.into_any_element());
        }
        children
    }

    fn logo(&self, size: Pixels) -> Div {
        div()
            .size(size)
            .rounded_full()
            .overflow_hidden()
            .bg(rgb(DARK_BLUE))
            .child(img("images/logo-icon.png").size_full())
    }

    // ---------- Launch ----------

    pub fn launch_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children = vec![
            (div()
                .pt(px(90.))
                .flex()
                .justify_center()
                .child(self.logo(px(96.))))
            .into_any_element(),
            (div()
                .pt(px(16.))
                .flex()
                .justify_center()
                .child(spinner(px(28.))))
            .into_any_element(),
        ];
        if !self.daemon_connected {
            children.push(
                div()
                    .px(px(24.))
                    .pt(px(16.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(self.with_banner(vec![
                        (body_text(self.daemon_status.clone())).into_any_element(),
                        (small_text(
                            "Make sure the Mullvad daemon service is running, for example with \
                             `systemctl status mullvad-daemon`. This window reconnects automatically \
                             when the daemon becomes available.",
                        )).into_any_element(),
                        (button(
                            cx,
                            "launch-retry",
                            "Go to login screen",
                            BtnKind::Ghost,
                            true,
                            handler(|this, _, cx| {
                                this.replace_screen(Screen::Login, cx);
                            }),
                        )).into_any_element(),
                    ])).into_any_element(),
    );
        } else {
            children.push(
                div()
                    .flex()
                    .justify_center()
                    .pt(px(16.))
                    .child(small_text("Connecting to the Mullvad daemon…"))
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .children(children)
    }

    // ---------- Login ----------

    pub fn login_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (div()
                .flex()
                .justify_center()
                .pt(px(40.))
                .pb(px(8.))
                .child(self.logo(px(72.))))
            .into_any_element(),
            (div().flex().justify_center().pb(px(20.)).child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(WHITE))
                    .child("Log in to Mullvad"),
            ))
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        children.push(
            body_text(
                "Enter your account number to log in. It is 16 characters long and can be found \
             on the Mullvad account page.",
            )
            .into_any_element(),
        );
        children.push(div().h(px(8.)).into_any_element());
        children.push(self.login_input.clone().into_any_element());
        if !self.account_history.is_empty() {
            children.push(div().h(px(8.)).into_any_element());
            children.push(section_title("Account history").into_any_element());
            for acc in self
                .account_history
                .iter()
                .rev()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
            {
                let acc_clone = acc.clone();
                children.push(
                    div()
                        .id(sid(&format!("hist-{acc}")))
                        .py(px(8.))
                        .px(px(4.))
                        .text_size(px(14.))
                        .text_color(rgb(CHALK))
                        .cursor_pointer()
                        .hover(|s| s.bg(a(WHITE, 0.05)))
                        .child(acc)
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.login_input
                                    .update(cx, |i, cx| i.set_content(&acc_clone, cx));
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                );
            }
        }
        children.push(div().h(px(16.)).into_any_element());
        let login_label = if self.busy {
            self.tr("Logging in…")
        } else {
            self.tr("Log in")
        };
        children.push(
            button(
                cx,
                "login-btn",
                &login_label,
                BtnKind::Primary,
                !self.busy,
                handler(|this, _, cx| {
                    let text = this.input_text(&this.login_input.clone(), cx);
                    let text = text.trim().to_string();
                    if text.chars().count() < 10 {
                        this.set_banner(
                        "The account number looks too short. Account numbers are 16 characters.",
                        "warning",
                    );
                        cx.notify();
                        return;
                    }
                    this.busy = true;
                    this.send(DaemonCmd::Login(text));
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            button(
                cx,
                "create-account-btn",
                &self.tr("Create new account"),
                BtnKind::Ghost,
                !self.busy,
                handler(|this, _, cx| {
                    this.busy = true;
                    this.send(DaemonCmd::CreateAccount);
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        if !self.account_history.is_empty() {
            children.push(div().h(px(8.)).into_any_element());
            children.push(
                div()
                    .id(sid("clear-history"))
                    .flex()
                    .justify_center()
                    .py(px(8.))
                    .text_size(px(13.))
                    .text_color(text_secondary())
                    .cursor_pointer()
                    .child("Clear account history")
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.account_history.clear();
                            this.send(DaemonCmd::ClearAccountHistory);
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(self.page(cx, children))
    }

    pub fn too_many_devices_view(&mut self, cx: &mut Context<Self>) -> Div {
        let children = vec![
            (div()
                .pt(px(32.))
                .flex()
                .justify_center()
                .child(self.logo(px(64.))))
            .into_any_element(),
            (section_title(&self.tr("Too many devices"))).into_any_element(),
            (body_text(
                "Your account already has the maximum of five devices. Log in to your account \
                 page and remove a device you no longer use, then try again.",
            ))
            .into_any_element(),
            (div().h(px(12.))).into_any_element(),
            (button(
                cx,
                "open-account-page",
                "Open account page",
                BtnKind::Primary,
                true,
                handler(|_, _, _| {
                    crate::linux::open_url("https://mullvad.net/en/account");
                }),
            ))
            .into_any_element(),
            (div().h(px(10.))).into_any_element(),
            (button(
                cx,
                "too-many-back",
                "Back to login",
                BtnKind::Ghost,
                true,
                handler(|this, _, cx| this.replace_screen(Screen::Login, cx)),
            ))
            .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(self.page(cx, children))
    }

    pub fn device_revoked_view(&mut self, cx: &mut Context<Self>) -> Div {
        let children = vec![
            (div()
                .pt(px(32.))
                .flex()
                .justify_center()
                .child(self.logo(px(64.))))
            .into_any_element(),
            (section_title("Device revoked")).into_any_element(),
            (body_text(
                "This device was revoked and can no longer log in to your account. If you \
                 did not expect this, log in to the account page and add this device again.",
            ))
            .into_any_element(),
            (div().h(px(12.))).into_any_element(),
            (button(
                cx,
                "revoked-open-account",
                "Open account page",
                BtnKind::Primary,
                true,
                handler(|_, _, _| {
                    crate::linux::open_url("https://mullvad.net/en/account");
                }),
            ))
            .into_any_element(),
            (div().h(px(10.))).into_any_element(),
            (button(
                cx,
                "revoked-back",
                "Back to login",
                BtnKind::Ghost,
                true,
                handler(|this, _, cx| this.replace_screen(Screen::Login, cx)),
            ))
            .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(self.page(cx, children))
    }

    // ---------- Main ----------

    fn map_markers(&self) -> Vec<CityMarker> {
        let mut markers = Vec::new();
        let Some(list) = &self.relay_list else {
            return markers;
        };
        for country in &list.countries {
            for city in &country.cities {
                // A city whose relays are all inactive is marked red.
                let all_down = !city.relays.is_empty()
                    && city.relays.iter().all(|r| !r.inner.active);
                markers.push(CityMarker {
                    lat: city.latitude,
                    lon: city.longitude,
                    kind: if all_down {
                        MarkerKind::CityDown
                    } else {
                        MarkerKind::City
                    },
                });
            }
        }
        // Selected location highlight.
        let selected: Vec<(f64, f64)> = match self.relay_constraints().map(|c| &c.location) {
            Some(Constraint::Only(
                mullvad_types::relay_constraints::LocationConstraint::Location(
                    GeographicLocationConstraint::City(cc, ci),
                ),
            )) => self
                .relay_list
                .as_ref()
                .and_then(|l| {
                    l.countries
                        .iter()
                        .find(|c| c.code.as_str() == cc.as_str())
                        .and_then(|c| {
                            c.cities
                                .iter()
                                .find(|city| city.code.as_str() == ci.as_str())
                        })
                })
                .map(|city| vec![(city.latitude, city.longitude)])
                .unwrap_or_default(),
            Some(Constraint::Only(
                mullvad_types::relay_constraints::LocationConstraint::Location(
                    GeographicLocationConstraint::Country(cc),
                ),
            )) => self
                .relay_list
                .as_ref()
                .and_then(|l| l.countries.iter().find(|c| c.code.as_str() == cc.as_str()))
                .map(|c| {
                    c.cities
                        .iter()
                        .map(|city| (city.latitude, city.longitude))
                        .collect()
                })
                .unwrap_or_default(),
            Some(Constraint::Only(
                mullvad_types::relay_constraints::LocationConstraint::Location(
                    GeographicLocationConstraint::Hostname(cc, ci, _),
                ),
            )) => self
                .relay_list
                .as_ref()
                .and_then(|l| {
                    l.countries
                        .iter()
                        .find(|c| c.code.as_str() == cc.as_str())
                        .and_then(|c| {
                            c.cities
                                .iter()
                                .find(|city| city.code.as_str() == ci.as_str())
                        })
                })
                .map(|city| vec![(city.latitude, city.longitude)])
                .unwrap_or_default(),
            Some(Constraint::Only(
                mullvad_types::relay_constraints::LocationConstraint::CustomList { list_id },
            )) => self
                .settings
                .as_ref()
                .and_then(|s| {
                    s.custom_lists.iter().find(|l| l.id() == *list_id).map(|l| {
                        l.locations
                            .iter()
                            .filter_map(|loc| match loc {
                                GeographicLocationConstraint::City(cc2, ci2) => self
                                    .relay_list
                                    .as_ref()
                                    .and_then(|rl| {
                                        rl.countries
                                            .iter()
                                            .find(|c| c.code.as_str() == cc2.as_str())
                                            .and_then(|c| {
                                                c.cities
                                                    .iter()
                                                    .find(|city| city.code.as_str() == ci2.as_str())
                                            })
                                    })
                                    .map(|city| (city.latitude, city.longitude)),
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let current_coords = match &self.tunnel_state {
            Some(t)
                if t.is_connected() || matches!(t, TunnelState::Connecting { .. }) =>
            {
                t.get_location().map(|l| (l.latitude, l.longitude))
            }
            _ => None,
        };
        for (lat, lon) in selected {
            // The green current-endpoint marker already sits here when
            // connected to the selected city; don't overdraw it in red.
            if current_coords == Some((lat, lon)) {
                continue;
            }
            markers.push(CityMarker {
                lat,
                lon,
                kind: MarkerKind::Selected,
            });
        }
        // Our real location while disconnected (red marker, like the
        // official client's unsecured location marker).
        if matches!(self.tunnel_state, Some(TunnelState::Disconnected { .. }))
            && let Some((la, lo)) = self.offline_location
        {
            markers.push(CityMarker {
                lat: la,
                lon: lo,
                kind: MarkerKind::Selected,
            });
        }
        // Current endpoint.
        let mut current_pos: Option<(f64, f64)> = None;
        if let Some(ts) = &self.tunnel_state
            && let Some(loc) = ts.get_location()
            && (ts.is_connected() || matches!(ts, TunnelState::Connecting { .. }))
        {
            current_pos = Some((loc.latitude, loc.longitude));
            markers.push(CityMarker {
                lat: loc.latitude,
                lon: loc.longitude,
                kind: MarkerKind::Current,
            });
        }
        // Multihop entry relay: a yellow first-hop dot, skipped when it
        // shares the exit's city (one green dot says it better).
        if let Some(entry) = self.entry_location() {
            let same_city = current_pos
                .is_some_and(|c| !crate::globe::hop_visible(entry, c));
            if !same_city {
                markers.push(CityMarker {
                    lat: entry.0,
                    lon: entry.1,
                    kind: MarkerKind::Entry,
                });
            }
        }
        // The user's real location while connected: the origin the trace
        // starts from. Skipped when a relay city sits on top of it (the
        // city's own marker already says it, official-client style).
        if let Some((la, lo)) = self.origin_marker_pos() {
            markers.push(CityMarker {
                lat: la,
                lon: lo,
                kind: MarkerKind::Origin,
            });
        }
        markers
    }

    pub fn main_view(&mut self, cx: &mut Context<Self>) -> Div {
        let ts = self.tunnel_state.clone();
        let connected = ts.as_ref().is_some_and(|t| t.is_connected());
        let connecting = ts
            .as_ref()
            .is_some_and(|t| matches!(t, TunnelState::Connecting { .. }));
        let disconnecting = matches!(&ts, Some(TunnelState::Disconnecting(_)));

        // ----- Header (green when connected, like the official client) -----
        let mut header_children: Vec<AnyElement> = vec![
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .child(
                    div()
                        .size(px(44.))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(rgb(DARK_BLUE))
                        .child(img("images/logo-icon.png").size_full()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .text_size(px(18.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(WHITE))
                        .truncate()
                        .child("MULLVAD VPN"),
                )
                .child(icon_btn(
                    cx,
                    "icon-account-circle",
                    px(24.),
                    handler(|this, _, cx| {
                        this.navigate(Screen::Account, cx);
                    }),
                ))
                .child(icon_btn(
                    cx,
                    "icon-settings-filled",
                    px(24.),
                    handler(|this, _, cx| {
                        this.navigate(Screen::Settings, cx);
                    }),
                ))
                .into_any_element(),
        ];
        {
            let device_name = match &self.device_state {
                mullvad_types::device::DeviceState::LoggedIn(ad) => ad.device.pretty_name(),
                _ => String::new(),
            };
            let time_left = match &self.account_data {
                Some(data) => {
                    let secs = (data.expiry - chrono::Utc::now()).num_seconds();
                    if secs <= 0 {
                        "Out of time".to_string()
                    } else {
                        let days = (secs as f64 / 86400.0).ceil() as i64;
                        if days >= 1 {
                            format!(
                                "Time left: {}",
                                self.tr_plural("1 day left", "%d days left", days)
                            )
                        } else {
                            let hours = (secs as f64 / 3600.0).ceil() as i64;
                            format!("Time left: {hours} hours")
                        }
                    }
                }
                None => String::new(),
            };
            if !device_name.is_empty() || !time_left.is_empty() {
                header_children.push(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .px(px(4.))
                        .pt(px(6.))
                        .text_size(px(11.))
                        .text_color(a(WHITE, 0.8))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .child(format!("{}: {device_name}", self.tr("Device name"))),
                        )
                        .child(time_left)
                        .into_any_element(),
                );
            }
        }
        let header_color = match &ts {
            Some(TunnelState::Connected { .. }) | Some(TunnelState::Connecting { .. }) => GREEN,
            Some(TunnelState::Disconnecting(a)) => match a {
                talpid_types::tunnel::ActionAfterDisconnect::Nothing => RED,
                _ => GREEN,
            },
            Some(TunnelState::Disconnected { .. }) | Some(TunnelState::Error(_)) => RED,
            None => BLUE,
        };
        let header = div()
            .w_full()
            .flex()
            .flex_col()
            .bg(rgb(header_color))
            .px(px(12.))
            .pt(px(12.))
            .pb(px(10.))
            .children(header_children);

        // ----- Map with camera (zoom/pan, animated flights) -----
        let (center_lat, center_lon, zoom) = self.effective_camera();
        let elapsed = self.started_at.elapsed().as_millis() as f32;
        let pulse = ((elapsed % 1600.0) / 1600.0) * std::f32::consts::TAU.sin().abs();
        let markers = self.map_markers();
        let bounds = self.map_bounds.unwrap_or_else(|| {
            gpui::Bounds::new(gpui::point(px(0.), px(0.)), gpui::size(px(320.), px(300.)))
        });
        let weak = cx.entity().downgrade();
        // 3D globe: cached CPU-rasterized frame + projected overlay
            // (markers/hop arcs). Lower resolution while the camera moves,
            // full resolution (up to 2x) once settled.
            let camera = crate::globe::GlobeCamera {
                center_lat,
                center_lon,
                dist: crate::globe::dist_for_zoom(zoom),
            };
            let moving = self.map_anim.is_some() || self.map_drag.is_some();
            // Render at the window's device scale when settled, plain
            // 1x while the camera moves: forcing a minimum 2x here
            // quadrupled the per-frame raster cost on 1x displays and
            // made drags/zooms stutter (the reported scale catches up
            // within a frame or two, so settled frames stay crisp).
            let mut scale = if moving {
                1.0
            } else {
                self.window_scale.clamp(1.0, 2.0)
            };
            let bw = f32::from(bounds.size.width).max(1.0);
            let bh = f32::from(bounds.size.height).max(1.0);
            scale = scale.min(1280.0 / bw).min(1280.0 / bh);
            let dev_w = ((bw * scale) as u32).clamp(1, 1280);
            let dev_h = ((bh * scale) as u32).clamp(1, 1280);
            let frame = self.globe_frame(camera, dev_w, dev_h);
            let hops = self.connection_hops();
            let map_area = div()
                .id(sid("world-map"))
                .relative()
                .flex_1()
                .overflow_hidden()
                .bg(rgb(SPACE))
                .when(self.hover_city.is_some(), |d| d.cursor_pointer())
                .on_scroll(cx.listener(|this, ev, _, cx| {
                    this.on_map_wheel(ev, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev, _, cx| {
                        this.on_map_drag_start(ev, cx);
                    }),
                )
                .on_mouse_move(cx.listener(|this, ev, window, cx| {
                    this.on_map_mouse_move(ev, window, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, ev, _, cx| {
                        this.on_map_mouse_up(ev, cx);
                    }),
                )
                // NOTE: no on_mouse_up_out drag cancel here - drags
                // keep tracking at the window root (see render()) so
                // the globe keeps moving when the cursor leaves the
                // window mid-drag.
                .child(div().absolute().inset_0().child(img(frame.clone()).w_full().h_full()))
                .child(div().absolute().inset_0().child(crate::globe::globe_overlay(
                    markers,
                    hops,
                    pulse,
                    self.hover_city,
                    camera,
                    crate::map::CENTER_Y_FRAC,
                    Some(weak),
                )));
        // ----- Connection panel (translucent card over the map) -----
        // Official ConnectionStatus labels/colors.
        let (status_text, status_color) = match &ts {
            Some(TunnelState::Connected { .. }) => ("CONNECTED", GREEN),
            Some(TunnelState::Connecting { .. }) => ("CONNECTING...", WHITE),
            Some(TunnelState::Disconnecting(_)) => ("DISCONNECTING...", WHITE),
            Some(TunnelState::Disconnected { locked_down, .. }) => {
                if *locked_down {
                    ("DISCONNECTED", WHITE)
                } else {
                    ("DISCONNECTED", RED)
                }
            }
            Some(TunnelState::Error(err)) => {
                if err.is_blocking() {
                    ("BLOCKED CONNECTION", RED)
                } else {
                    ("FAILED TO SECURE CONNECTION", WHITE)
                }
            }
            None => ("UNSECURED", NEW_RED),
        };
        let location_title = match &ts {
            Some(TunnelState::Connected {
                location: Some(loc),
                ..
            })
            | Some(TunnelState::Connecting {
                location: Some(loc),
                ..
            }) => {
                let country = self.geo_country_label(&loc.country);
                match &loc.city {
                    Some(ci) => format!("{}, {}", country, self.city_name(&loc.country, ci)),
                    None => country,
                }
            }
            Some(TunnelState::Disconnected {
                location: Some(loc),
                ..
            }) => self.geo_country_label(&loc.country),
            _ => self.selected_location_label(),
        };
        let endpoint_line = match &ts {
            Some(TunnelState::Connected { location, .. })
            | Some(TunnelState::Connecting { location, .. }) => match location {
                Some(loc) => match (&loc.hostname, &loc.entry_hostname) {
                    (Some(exit), Some(entry)) => format!("{exit} via {entry}"),
                    (Some(exit), None) => exit.clone(),
                    _ => String::new(),
                },
                None => String::new(),
            },
            _ => String::new(),
        };

        // Panel levels: Strip while hovering the globe, Middle while
        // hovering the panel, Full when clicked. Leaving the window
        // never changes the level (see on_map_mouse_move).
        let level = self.panel_level;
        let minimized = level == PanelLevel::Strip;
        let full = level == PanelLevel::Full;
        let mut panel_children: Vec<AnyElement> = vec![];
        if minimized {
            // Thin strip while hovering the map: status + location +
            // down chevron; click anywhere on it to expand the panel.
            panel_children.push(
                div()
                    .id(sid("panel-strip"))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(status_color))
                            .child(status_text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(WHITE))
                            .child(location_title.clone()),
                    )
                    .child(icon("icon-chevron-down", px(18.)).text_color(text_secondary()))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.panel_level = PanelLevel::Middle;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
            // Server name stays visible even fully minimized.
            if !endpoint_line.is_empty() {
                panel_children.push(
                    div()
                        .text_size(px(11.))
                        .text_color(text_secondary())
                        .truncate()
                        .child(endpoint_line.clone())
                        .into_any_element(),
                );
            }
            panel_children.push(div().h(px(10.)).into_any_element());
        } else {
            panel_children.push(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(status_color))
                            .child(status_text),
                    )
                    .child(
                        div()
                            .id(sid("panel-toggle"))
                            .cursor_pointer()
                            .child(
                                icon(
                                    if full {
                                        "icon-chevron-down"
                                    } else {
                                        "icon-chevron-up"
                                    },
                                    px(18.),
                                )
                                .text_color(text_secondary()),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.panel_level = if this.panel_level == PanelLevel::Full {
                                        PanelLevel::Middle
                                    } else {
                                        PanelLevel::Full
                                    };
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                    .into_any_element(),
            );
            panel_children.push(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(WHITE))
                    .child(location_title)
                    .into_any_element(),
            );
            if !endpoint_line.is_empty() {
                panel_children.push(
                    div()
                        .text_size(px(13.))
                        .text_color(text_secondary())
                        .child(endpoint_line)
                        .into_any_element(),
                );
            }
            if let Some(b) = self.banner_view() {
                panel_children.push(b.into_any_element());
            }

            // Active feature pills: collapsed shows one fitted row with
            // "+N more..."; expanded wraps every pill.
            if connected || connecting {
                let indicators: Vec<mullvad_types::features::FeatureIndicator> = self
                    .feature_indicators
                    .as_ref()
                    .map(|f| f.active_features().collect())
                    .unwrap_or_default();
                let mut indicators = indicators;
                indicators.sort_by_key(|i| format!("{i}"));
                if !indicators.is_empty() {
                    panel_children.push(div().h(px(6.)).into_any_element());
                    panel_children.push(small_text(self.tr("Active features")).into_any_element());
                    let total = indicators.len();
                    let labels: Vec<String> = indicators.iter().map(feature_label).collect();
                    let est_w = |t: &str| t.chars().count() as f32 * 7.0 + 18.0;
                    let more_label = |n: usize| {
                        self.trf("%(amount)d more...", &[("amount", n.to_string())])
                    };
                    let inner_w = 16.0 * 2.0; // panel padding
                    let avail = f32::from(bounds.size.width) - 32.0 - inner_w;
                    let mut pill_row: Vec<AnyElement> = Vec::new();
                    if full {
                        for (ind, label) in indicators.iter().zip(labels.iter()) {
                            let target = feature_target(ind);
                            pill_row.push(pill(
                                cx,
                                &format!("pill-{label}"),
                                label,
                                Some(handler(move |this, _, cx| {
                                    this.navigate(target.clone(), cx);
                                })),
                            ));
                        }
                    } else {
                        let mut fit = 0usize;
                        let mut used = 0.0f32;
                        for (i, l) in labels.iter().enumerate() {
                            let w = est_w(l) + if i > 0 { 6.0 } else { 0.0 };
                            if used + w <= avail {
                                used += w;
                                fit += 1;
                            } else {
                                break;
                            }
                        }
                        if fit < total {
                            loop {
                                if fit == 0 {
                                    break;
                                }
                                let need = est_w(&more_label(total - fit)) + 6.0;
                                if used + need <= avail {
                                    break;
                                }
                                fit -= 1;
                                used -= est_w(&labels[fit]) + 6.0;
                            }
                        }
                        for (ind, label) in indicators[..fit].iter().zip(labels[..fit].iter()) {
                            let target = feature_target(ind);
                            pill_row.push(pill(
                                cx,
                                &format!("pill-{label}"),
                                label,
                                Some(handler(move |this, _, cx| {
                                    this.navigate(target.clone(), cx);
                                })),
                            ));
                        }
                        if fit < total {
                            pill_row.push(pill(
                                cx,
                                "pill-more",
                                &more_label(total - fit),
                                Some(handler(|this, _, cx| {
                                    this.panel_level = PanelLevel::Full;
                                    cx.notify();
                                })),
                            ));
                        }
                    }
                    let _ = avail;
                    let mut row = div().flex().gap(px(6.)).overflow_hidden();
                    if full {
                        row = row.flex_wrap();
                    }
                    panel_children.push(row.children(pill_row).into_any_element());
                }
                if full
                    && let Some(t) = &ts
                {
                    let mut det: Vec<AnyElement> = vec![
                        divider().into_any_element(),
                        small_text(self.tr("Connection details")).into_any_element(),
                        body_text("WireGuard").into_any_element(),
                    ];
                    if let Some(ep) = t.endpoint() {
                        let in_addr = ep.entry_endpoint.as_ref().unwrap_or(&ep.endpoint).clone();
                        let mut out_lines =
                            vec![format!("{} {}", ep.endpoint.address, ep.endpoint.protocol)];
                        if let Some(loc) = t.get_location() {
                            if let Some(ip) = loc.ipv4 {
                                out_lines.push(ip.to_string());
                            }
                            if let Some(ip) = loc.ipv6 {
                                out_lines.push(ip.to_string());
                            }
                        }
                        let row_label = |txt: String| {
                            div()
                                .w(px(76.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(a(WHITE, 0.85))
                                .child(txt)
                        };
                        det.push(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(row_label(self.tr("In")))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(px(13.))
                                        .text_color(rgb(WHITE))
                                        .child(format!("{} {}", in_addr.address, in_addr.protocol)),
                                )
                                .into_any_element(),
                        );
                        det.push(
                            div()
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap(px(10.))
                                .child(row_label(self.tr("Out")))
                                .child(
                                    div().flex_1().min_w(px(0.)).flex().flex_col().children(
                                        out_lines
                                            .into_iter()
                                            .map(|l| {
                                                div()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .text_color(rgb(WHITE))
                                                    .child(l)
                                                    .into_any_element()
                                            })
                                            .collect::<Vec<_>>(),
                                    ),
                                )
                                .into_any_element(),
                        );
                    }
                    panel_children.push(
                        div()
                            .flex_1()
                            .min_h(px(0.))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(det)
                            .into_any_element(),
                    );
                }
            }
            panel_children.push(div().h(px(12.)).into_any_element());
        }

        if self.reconnect_hover {
            panel_children.push(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .rounded(px(4.))
                            .bg(a(0x101823, 0.95))
                            .border_1()
                            .border_color(a(WHITE, 0.15))
                            .text_size(px(11.))
                            .text_color(rgb(WHITE))
                            .shadow_md()
                            .child(self.tr("Reconnect to the same server")),
                    )
                    .into_any_element(),
            );
        }
        // Location buttons: the official `MultiButton` - "Switch
        // location" fused with a square reconnect button (1px seam) while
        // connected; the selected location's name while disconnected.
        panel_children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(1.))
                .child(if connected || connecting {
                    div()
                        .id(sid("switch-location-btn"))
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(32.))
                        .rounded(px(4.))
                        .rounded_tr(px(0.))
                        .rounded_br(px(0.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(WHITE))
                        .bg(rgb(BLUE))
                        .border_1()
                        .border_color(a(WHITE, 0.22))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(BLUE_60)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_center()
                                .truncate()
                                .px(px(8.))
                                .child(self.tr("Switch location")),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.picking_entry = false;
                                this.navigate(Screen::SelectLocation, cx);
                            }),
                        )
                        .into_any_element()
                } else {
                    // Official SelectLocationButton: shows the selected
                    // location's name when disconnected.
                    let sel = self.selected_location_label();
                    div()
                        .id(sid("select-location-btn"))
                        .flex_1()
                        .min_w(px(0.))
                        .h(px(32.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(WHITE))
                        .bg(rgb(BLUE))
                        .border_1()
                        .border_color(a(WHITE, 0.22))
                        .cursor_pointer()
                        .hover(move |s| s.bg(rgb(BLUE_60)))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_center()
                                .truncate()
                                .px(px(8.))
                                .child(sel),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.picking_entry = false;
                                this.navigate(Screen::SelectLocation, cx);
                            }),
                        )
                        .into_any_element()
                })
                .when(connected || connecting, |row| {
                    row.child(
                        div()
                            .id(sid("reconnect-btn"))
                            .w(px(40.))
                            .h(px(32.))
                            .rounded(px(4.))
                            .rounded_tl(px(0.))
                            .rounded_bl(px(0.))
                            .bg(rgb(BLUE_80))
                            .border_1()
                            .border_color(a(WHITE, 0.22))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(BLUE_60)))
                            .child(icon("icon-reconnect", px(18.)).text_color(rgb(WHITE)).into_any_element())
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.reconnect(cx);
                                }),
                            )
                            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                this.reconnect_hover = *hovered;
                                cx.notify();
                            }))
                    )
                })
                .into_any_element(),
        );
        panel_children.push(
            if connected || connecting {
                button_sm(
                    cx,
                    "disconnect-btn",
                    &self.tr("Disconnect"),
                    BtnKind::Danger,
                    true,
                    handler(|this, _, cx| this.disconnect(cx)),
                )
            } else {
                button_sm(
                    cx,
                    "connect-btn",
                    if self.busy {
                        "Connecting…"
                    } else {
                        "Connect"
                    },
                    BtnKind::Green,
                    true,
                    handler(|this, _, cx| this.connect(cx)),
                )
            }
            .into_any_element(),
        );

        // Official panel metrics: 16px margins/padding, radius 12, over a
        // software-blurred copy of the globe (the backdrop-filter the
        // Electron panel gets from Chromium).
        let panel_bg: Hsla = rgb(0x101823).into();
        let panel_alpha = if full { 0.62 } else { 0.45 };
        let panel = div()
            .absolute()
            .left(px(16.))
            .right(px(16.))
            .bottom(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(a(WHITE, 0.08))
            .bg(panel_bg.alpha(panel_alpha))
            // Clicking the panel toggles Middle <-> Full. (Child
            // buttons handle their own clicks first.)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.panel_level = match this.panel_level {
                        PanelLevel::Full => PanelLevel::Middle,
                        _ => PanelLevel::Full,
                    };
                    cx.notify();
                }),
            )
            .px(px(16.))
            .py(px(14.))
            .max_h(px(f32::from(bounds.size.height) - 32.))
            .flex()
            .flex_col()
            .gap(px(5.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(crate::map::panel_backdrop_canvas(
                        frame.clone(),
                        dev_w,
                        dev_h,
                        bounds,
                        cx.entity().downgrade(),
                    )),
            )
            .children(panel_children);

        // City-name tooltip for the hovered marker.
        let tooltip_el = self.hover_tooltip.clone().map(|(label, sp)| {
            let w_est = label.chars().count() as f32 * 6.6 + 18.0;
            let bw = f32::from(bounds.size.width);
            let mut tx = f32::from(sp.x) - w_est / 2.0;
            tx = tx.clamp(6.0, (bw - w_est - 6.0).max(6.0));
            let sy = f32::from(sp.y);
            let ty = if sy > 40.0 { sy - 32.0 } else { sy + 16.0 };
            div()
                .absolute()
                .left(px(tx))
                .top(px(ty))
                .px(px(8.))
                .py(px(4.))
                .rounded(px(4.))
                .bg(a(0x101823, 0.92))
                .text_size(px(11.))
                .text_color(rgb(WHITE))
                .shadow_md()
                .child(label)
                .into_any_element()
        });

        let map_area = if connecting || disconnecting {
            let phase = ((elapsed % 900.0) / 900.0) as f32;
            map_area.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(94.))
                    .flex()
                    .justify_center()
                    .child(crate::map::spinner_overlay(phase, px(38.))),
            )
        } else {
            map_area
        };

        let map_area = map_area.child(panel);
        let map_area = match tooltip_el {
            Some(t) => map_area.child(t),
            None => map_area,
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(header)
            .child(map_area)
    }

    // ---------- Location selection ----------

    /// Whether this row's location is the one currently selected for
    /// the active (entry/exit) target.
    fn loc_selected(&self, entry: bool, loc: &LocationConstraint) -> bool {
        self.is_selected_for(entry, loc)
    }

    /// Custom-list membership of a geo constraint (for the + toggle).
    fn geo_in_list(&self, list: &mullvad_types::custom_list::CustomList, geo: &GeographicLocationConstraint) -> bool {
        list.locations.contains(geo)
    }

    /// The "..." button on a location row: toggles this row's context
    /// menu (official client behaviour).
    fn loc_more_btn(
        &self,
        cx: &mut Context<MullvadApp>,
        row_key: &str,
        size: f32,
        danger: bool,
    ) -> AnyElement {
        let key = row_key.to_string();
        let open = self.loc_ctx_menu.as_deref() == Some(row_key);
        div()
            .id(sid(&format!("loc-more-{row_key}")))
            .size(px(24.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(
                icon("icon-more-horizontal", px(size))
                    .text_color(if open && danger {
                        rgb(RED).into()
                    } else {
                        text_secondary()
                    }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.loc_ctx_menu = if this.loc_ctx_menu.as_deref() == Some(key.as_str()) {
                        None
                    } else {
                        Some(key.clone())
                    };
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// Context menu card rendered under a row when its "..." is open:
    /// "Set as multihop entry" (disabled with reason when DAITA
    /// overrides entry, or in Entry mode), "Add <place> to list" per
    /// custom list + New list, and "Remove from list" when the row is
    /// a member of the list being edited or viewed.
    #[allow(clippy::too_many_arguments)]
    fn loc_ctx_card(
        &self,
        cx: &mut Context<MullvadApp>,
        row_key: &str,
        geo: GeographicLocationConstraint,
        place_label: &str,
        remove_from: Option<mullvad_types::custom_list::Id>,
        remove_label: &str,
        daita_override: bool,
        _entry_mode: bool,
        overlay: bool,
    ) -> AnyElement {
        let popup_id = format!("loc-ctx-{row_key}");
        let mut items: Vec<AnyElement> = Vec::new();
        // --- Set as multihop entry (official first item) ---
        {
            let loc = LocationConstraint::Location(geo.clone());
            let is_entry = self.current_entry_constraint().as_ref() == Some(&loc);
            let blocked = daita_override;
            let label = if is_entry {
                "Current multihop entry".to_string()
            } else {
                "Set as multihop entry".to_string()
            };
            let sub = if daita_override {
                Some("(Incompatible)".to_string())
            } else {
                None
            };
            let mut row = div()
                .id(sid(&format!("{popup_id}-entry")))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(9.))
                .cursor_pointer()
                .hover(|st| st.bg(a(WHITE, 0.06)))
                .child(
                    icon("icon-add-circle", px(18.)).text_color(
                        if blocked || is_entry {
                            text_secondary()
                        } else {
                            rgb(WHITE).into()
                        },
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(14.))
                                .text_color(if blocked { text_secondary() } else if is_entry { rgb(GREEN).into() } else { rgb(WHITE).into() })
                                .child(label),
                        )
                        .children(sub.into_iter().map(|t| {
                            div()
                                .text_size(px(12.))
                                .text_color(text_secondary())
                                .child(t)
                                .into_any_element()
                        })),
                );
            if !blocked && !is_entry {
                let loc_c = loc.clone();
                row = row.on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.set_entry_constraint(loc_c.clone());
                        this.loc_ctx_menu = None;
                        cx.notify();
                    }),
                );
            }
            items.push(row.into_any_element());
            items.push(div().mx(px(14.)).child(divider()).into_any_element());
        }
        // --- Add to list / remove ---
        let lists: Vec<_> = self
            .settings
            .as_ref()
            .map(|st| st.custom_lists.iter().cloned().collect())
            .unwrap_or_default();
        for list in &lists {
            let list_id = list.id();
            let in_list = self.geo_in_list(list, &geo);
            let geo_c = geo.clone();
            let lname = list.name.clone();
            let item_label = if in_list {
                format!("Remove {place_label} from {}", list.name)
            } else {
                format!("Add {place_label} to {}", list.name)
            };
            items.push(
                div()
                    .id(sid(&format!("{popup_id}-list-{list_id:?}")))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(9.))
                    .cursor_pointer()
                    .hover(|st| st.bg(a(WHITE, 0.06)))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(if in_list { rgb(GREEN) } else { rgb(WHITE) })
                            .child(item_label),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .child(if in_list {
                                        icon("icon-checkmark", px(16.)).text_color(rgb(GREEN)).into_any_element()
                                    } else {
                                        div().into_any_element()
                                    }),
                            ),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_list_membership(list_id, geo_c.clone());
                            this.loc_ctx_menu = None;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
            let _ = lname;
        }
        // --- New list ---
        items.push(
            div()
                .id(sid(&format!("{popup_id}-newlist")))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .px(px(14.))
                .py(px(9.))
                .cursor_pointer()
                .hover(|st| st.bg(a(WHITE, 0.06)))
                .child(icon("icon-add", px(18.)).text_color(rgb(WHITE)))
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(rgb(WHITE))
                        .child("+ New list"),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.loc_ctx_menu = None;
                        this.creating_list = true;
                        cx.notify();
                    }),
                )
                .into_any_element(),
        );
        // --- Remove from list (member rows) ---
        if let Some(list_id) = remove_from {
            let geo_c = geo.clone();
            items.push(div().mx(px(14.)).child(divider()).into_any_element());
            items.push(
                div()
                    .id(sid(&format!("{popup_id}-remove")))
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .px(px(14.))
                    .py(px(9.))
                    .cursor_pointer()
                    .hover(|st| st.bg(a(WHITE, 0.06)))
                    .child(icon("icon-trash", px(18.)).text_color(rgb(RED)))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(rgb(WHITE))
                            .child(remove_label.to_string()),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_list_membership(list_id, geo_c.clone());
                            this.loc_ctx_menu = None;
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            );
        }
        let card = div()
            .w(px(210.))
            .rounded(px(8.))
            .bg(rgb(BLUE_40))
            .border_1()
            .border_color(a(WHITE, 0.12))
            .shadow_lg()
            .flex()
            .flex_col()
            .py(px(6.))
            .children(items);
        if overlay {
            // Floating popup anchored at the row (official client):
            // absolutely positioned at the top-right of the row's
            // relative wrapper, overlapping content below instead of
            // pushing it down.
            div()
                .absolute()
                .top(px(0.))
                .right(px(8.))
                .child(card)
                .into_any_element()
        } else {
            card.w_full().mx(px(8.)).mt(px(2.)).mb(px(8.)).into_any_element()
        }
    }

    pub fn select_location_view(&mut self, cx: &mut Context<Self>) -> Div {
        let search = self
            .input_text(&self.location_search_input, cx)
            .to_lowercase();
        let editing_list = self.editing_custom_list;
        let query = !search.is_empty();
        let entry_mode = self.picking_entry;

        // DAITA locks the entry side: the toggle stays but selecting
        // an entry is disabled while DAITA can fall back to multihop.
        let daita_enabled = self
            .settings
            .as_ref()
            .is_some_and(|s| s.tunnel_options.wireguard.daita.enabled);
        let daita_direct_only = self.settings.as_ref().is_some_and(|s| {
            !s.tunnel_options.wireguard.daita.use_multihop_if_necessary
        });
        let daita_override = daita_enabled && !daita_direct_only;

        let mut children: Vec<AnyElement> = Vec::new();

        // Entry / Exit segmented toggle (official SelectLocationHeader).
        let seg = |id: &'static str, label: &str, active: bool, cx: &mut Context<MullvadApp>| {
            div()
                .id(sid(id))
                .flex_1()
                .h(px(36.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(WHITE))
                .bg(rgb(if active { GREEN } else { BLUE_20 }))
                .cursor_pointer()
                .child(label.to_string())
                .on_mouse_up(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                    this.picking_entry = id == "loc-mode-entry";
                    cx.notify();
                }))
                .into_any_element()
        };
        children.push(
            div()
                .flex()
                .flex_row()
                .gap(px(2.))
                .rounded_full()
                .bg(rgb(BLUE_10))
                .child(seg("loc-mode-entry", "Entry", entry_mode, cx))
                .child(seg("loc-mode-exit", "Exit", !entry_mode, cx))
                .into_any_element(),
        );
        children.push(div().h(px(8.)).into_any_element());

        if entry_mode && daita_override {
            children.push(
                body_text(self.tr(
                    "The entry server for Multihop is currently overridden by DAITA. \
                     To select an entry server, please first enable “Direct only” or \
                     disable “DAITA” in the settings.",
                ))
                .into_any_element(),
            );
            children.push(div().h(px(12.)).into_any_element());
            children.push(
                button(
                    cx,
                    "loc-open-daita",
                    "Open DAITA settings",
                    BtnKind::Primary,
                    true,
                    handler(|this, _, cx| this.navigate(Screen::DaitaSettings, cx)),
                )
                .into_any_element(),
            );
            return self.location_scaffold(cx, children);
        }

        if self.creating_list {
            children.push(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(8.))
                    .items_center()
                    .child(div().flex_1().child(self.custom_list_name_input.clone()))
                    .child(
                        div()
                            .id(sid("create-list-confirm"))
                            .px(px(14.))
                            .py(px(9.))
                            .rounded_full()
                            .bg(rgb(GREEN_80))
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(WHITE))
                            .cursor_pointer()
                            .child(self.tr("Create"))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let name = this
                                        .input_text(&this.custom_list_name_input.clone(), cx)
                                        .trim()
                                        .to_string();
                                    if name.is_empty() {
                                        this.set_banner("Give the list a name first.", "warning");
                                        cx.notify();
                                        return;
                                    }
                                    this.creating_list = false;
                                    this.send(DaemonCmd::CreateCustomList(name));
                                    cx.notify();
                                }),
                            ),
                    )
                    .into_any_element(),
            );
            children.push(div().h(px(8.)).into_any_element());
        }

        // ---- Recents + custom lists (hidden while searching) ----
        if !query {
            if let Some(recents) = self.settings.as_ref().and_then(|s| s.recents.clone()) {
                let entries: Vec<LocationConstraint> = if entry_mode {
                    recents
                        .iter()
                        .filter_map(|r| match r {
                            mullvad_types::settings::Recent::Multihop { entry, .. } => {
                                Some(entry.clone())
                            }
                            _ => None,
                        })
                        .collect()
                } else {
                    recents
                        .iter()
                        .map(|r| match r {
                            mullvad_types::settings::Recent::Singlehop(l) => l.clone(),
                            mullvad_types::settings::Recent::Multihop { exit, .. } => exit.clone(),
                        })
                        .collect()
                };
                if !entries.is_empty() {
                    // Section header with a fading rule, official style.
                    children.push(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .pb(px(8.))
                            .child(div().text_size(px(14.)).text_color(rgb(WHITE)).child("Recents"))
                            .child(div().flex_1().h(px(1.)).bg(a(WHITE, 0.2)))
                            .into_any_element(),
                    );
                    let rec_parent = div()
                        .w_full()
                        .rounded(px(8.))
                        .bg(rgb(BLUE_20))
                        .px(px(4.))
                        .py(px(4.))
                        .flex()
                        .flex_col();
                    let mut recs: Vec<AnyElement> = Vec::new();
                    for (i, loc) in entries.into_iter().enumerate() {
                        if i > 0 {
                            recs.push(
                                div()
                                    .mx(px(12.))
                                    .child(divider())
                                    .into_any_element(),
                            );
                        }
                        let label = self.location_label(&loc);
                        let selected = self.loc_selected(entry_mode, &loc);
                        let loc_c = loc.clone();
                        recs.push(
                            div()
                                .id(sid(&format!("loc-recent-{label}")))
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.))
                                .rounded(px(6.))
                                .hover(|s| s.bg(a(WHITE, 0.04)))
                                .px(px(12.))
                                .py(px(12.))
                                .cursor_pointer()
                                .child(if selected {
                                    icon("icon-checkmark", px(18.)).text_color(rgb(GREEN)).into_any_element()
                                } else {
                                    div().w(px(18.)).into_any_element()
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .truncate()
                                        .text_size(px(15.))
                                        .text_color(rgb(if selected { GREEN } else { WHITE }))
                                        .child(label),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.set_location_constraint(loc_c.clone());
                                        this.go_back(cx);
                                    }),
                                )
                                .into_any_element(),
                        );
                    }
                    children.push(rec_parent.children(recs).into_any_element());
                    children.push(div().h(px(14.)).into_any_element());
                }
            }

            children.push(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.))
                    .pb(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(14.))
                            .text_color(rgb(WHITE))
                            .child(self.tr("Custom lists")),
                    )
                    .child(
                        div()
                            .id(sid("new-custom-list"))
                            .flex()
                            .cursor_pointer()
                            .child(icon("icon-add", px(20.)).text_color(rgb(WHITE)))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.creating_list = !this.creating_list;
                                    cx.notify();
                                }),
                            ),
                    )
                    .into_any_element(),
            );

            if let Some(settings) = self.settings.clone() {
                let lists: Vec<_> = settings.custom_lists.iter().cloned().collect();
                for list in &lists {
                    let list_id = list.id();
                    let is_editing = editing_list == Some(list_id);
                    let expanded = self
                        .expanded_country
                        .as_deref()
                        .is_some_and(|c| c == &format!("__list_{list_id:?}"));
                    let loc = LocationConstraint::CustomList { list_id };
                    let selected = self.loc_selected(entry_mode, &loc);
                    let name_label = list.name.clone();
                    let exp_id = format!("__list_{list_id:?}");
                    let chev = div()
                        .id(sid(&format!("list-expand-{list_id:?}")))
                        .cursor_pointer()
                        .child(
                            icon(
                                if expanded {
                                    "icon-chevron-up"
                                } else {
                                    "icon-chevron-down"
                                },
                                px(20.),
                            )
                            .text_color(text_secondary()),
                        )
                        .on_mouse_up(MouseButton::Left, {
                            let exp_id = exp_id.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.expanded_country =
                                    if this.expanded_country.as_deref() == Some(exp_id.as_str()) {
                                        None
                                    } else {
                                        Some(exp_id.clone())
                                    };
                                cx.notify();
                            })
                        });
                    let more = div()
                        .id(sid(&format!("list-more-{list_id:?}")))
                        .cursor_pointer()
                        .child(icon("icon-more-horizontal", px(20.)).text_color(text_secondary()))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.editing_custom_list =
                                    if this.editing_custom_list == Some(list_id) {
                                        None
                                    } else {
                                        Some(list_id)
                                    };
                                cx.notify();
                            }),
                        );
                    let mut header_children: Vec<AnyElement> = vec![
                        div()
                            .id(sid(&format!("loc-list-{list_id:?}")))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(15.))
                                    .text_color(rgb(if selected { GREEN } else { WHITE }))
                                    .child(name_label.clone()),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if this.editing_custom_list == Some(list_id) {
                                        this.editing_custom_list = None;
                                        cx.notify();
                                    } else {
                                        this.set_location_constraint(loc.clone());
                                        this.go_back(cx);
                                    }
                                }),
                            )
                            .into_any_element(),
                        more.into_any_element(),
                        chev.into_any_element(),
                    ];
                    if is_editing {
                        header_children.push(
                            div()
                                .id(sid(&format!("list-del-{list_id:?}")))
                                .cursor_pointer()
                                .child(icon("icon-trash", px(18.)).text_color(rgb(RED)))
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.editing_custom_list = None;
                                        this.send(DaemonCmd::DeleteCustomList(list_id));
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                        );
                    }
                    let mut card_children: Vec<AnyElement> = vec![div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .px(px(12.))
                        .py(px(12.))
                        .children(header_children)
                        .into_any_element()];
                    if expanded {
                        card_children.push(
                            div().mx(px(12.)).child(divider()).into_any_element(),
                        );
                        // Members: every geo constraint, grouped by country/city.
                        let mut members: Vec<AnyElement> = Vec::new();
                        for geo in list.locations.iter() {
                            let (cc, ci, host) = match geo {
                                GeographicLocationConstraint::Country(cc) => {
                                    (cc.clone(), None, None)
                                }
                                GeographicLocationConstraint::City(cc, ci) => {
                                    (cc.clone(), Some(ci.clone()), None)
                                }
                                GeographicLocationConstraint::Hostname(cc, ci, h) => (
                                    cc.clone(),
                                    Some(ci.clone()),
                                    Some(h.to_string()),
                                ),
                            };
                            let label = match (&ci, &host) {
                                (Some(_), Some(h)) => h.clone(),
                                (Some(ci2), None) => format!(
                                    "{}, {}",
                                    self.city_name(&cc, ci2),
                                    self.country_name(&cc)
                                ),
                                _ => self.country_name(&cc),
                            };
                            let label_c = label.clone();
                            let geo_c = geo.clone();
                            let member_key = format!("member-{list_id:?}-{label}");
                            let member_open =
                                self.loc_ctx_menu.as_deref() == Some(member_key.as_str());
                            members.push(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(8.))
                                    .px(px(12.))
                                    .py(px(9.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.))
                                            .truncate()
                                            .text_size(px(14.))
                                            .text_color(rgb(WHITE))
                                            .child(label_c),
                                    )
                                    .child(self.loc_more_btn(cx, &member_key, 18.0, true))
                                    .child(
                                        div()
                                            .id(sid(&format!("list-remove-{list_id:?}-{label}")))
                                            .cursor_pointer()
                                            .child(
                                                icon("icon-remove-circle", px(18.))
                                                    .text_color(rgb(RED)),
                                            )
                                            .on_mouse_up(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.toggle_list_membership(list_id, geo_c.clone());
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                    .into_any_element(),
                            );
                            if member_open {
                                members.push(self.loc_ctx_card(
                                    cx,
                                    &member_key,
                                    geo.clone(),
                                    &label,
                                    Some(list_id),
                                    "Remove from list",
                                    daita_override,
                                    entry_mode,
                                    false,
                                ));
                            }
                        }
                        if members.is_empty() {
                            members.push(
                                small_text("This list is empty. Use + on a location below to add one.")
                                    .into_any_element(),
                            );
                        }
                        card_children.push(
                            div()
                                .flex()
                                .flex_col()
                                .children(members)
                                .into_any_element(),
                        );
                    }
                    children.push(
                        div()
                            .w_full()
                            .rounded(px(8.))
                            .bg(rgb(BLUE_20))
                            .flex()
                            .flex_col()
                            .children(card_children)
                            .into_any_element(),
                    );
                    children.push(div().h(px(8.)).into_any_element());
                }
            }
            children.push(
                small_text(
                    "Use “...” on a location to set a multihop entry or add it to a custom list.",
                )
                .into_any_element(),
            );
            children.push(div().h(px(10.)).into_any_element());
        }

        // ---- All locations ----
        let Some(list) = self.relay_list.clone() else {
            children.push(small_text("Loading relay list from the daemon…").into_any_element());
            return self.location_scaffold(cx, children);
        };

        children.push(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.))
                .pb(px(8.))
                .child(div().text_size(px(14.)).text_color(rgb(WHITE)).child("All locations"))
                .child(div().flex_1().h(px(1.)).bg(a(WHITE, 0.2)))
                .into_any_element(),
        );

        let mut rendered = 0usize;
        for country in &list.countries {
            let country_cities: Vec<_> = country
                .cities
                .iter()
                .filter(|city| {
                    search.is_empty() || {
                        let city_name = city.name.to_lowercase();
                        let country_name = country.name.to_lowercase();
                        city_name.contains(&search)
                            || country_name.contains(&search)
                            || city
                                .relays
                                .iter()
                                .any(|r| r.inner.hostname.to_lowercase().contains(&search))
                    }
                })
                .collect();
            if country_cities.is_empty() {
                continue;
            }
            let country_loc = LocationConstraint::Location(GeographicLocationConstraint::Country(
                country.code.clone(),
            ));
            let country_selected = self.loc_selected(entry_mode, &country_loc);
            let expanded =
                query || self.expanded_country.as_ref() == Some(&country.code.to_string());
            let code_s = country.code.to_string();

            // Country header row (the whole row selects the country;
            // chevron expands cities; + toggles list membership).
            let header = {
                let loc_c = country_loc.clone();
                let mut hc: Vec<AnyElement> = vec![div()
                    .id(sid(&format!("loc-country-{code_s}")))
                    .flex_1()
                    .min_w(px(0.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .cursor_pointer()
                    .child(if country_selected {
                        icon("icon-checkmark", px(18.)).text_color(rgb(GREEN)).into_any_element()
                    } else {
                        div().w(px(18.)).into_any_element()
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(15.))
                            .text_color(rgb(if country_selected { GREEN } else { WHITE }))
                            .child(country.name.clone()),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.set_location_constraint(loc_c.clone());
                            this.go_back(cx);
                        }),
                    )
                    .into_any_element()];
                if let Some(list_id) = editing_list {
                    let geo = GeographicLocationConstraint::Country(country.code.clone());
                    let in_list = self
                        .settings
                        .as_ref()
                        .and_then(|s| s.custom_lists.iter().find(|l| l.id() == list_id))
                        .is_some_and(|l| self.geo_in_list(l, &geo));
                    hc.push(
                        div()
                            .id(sid(&format!("loc-add-country-{code_s}")))
                            .cursor_pointer()
                            .child(
                                icon(
                                    if in_list {
                                        "icon-checkmark"
                                    } else {
                                        "icon-add"
                                    },
                                    px(20.),
                                )
                                .text_color(if in_list { rgb(GREEN).into() } else { text_secondary() }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.toggle_list_membership(list_id, geo.clone());
                                    cx.notify();
                                }),
                            )
                            .into_any_element(),
                    );
                }
                let code2 = code_s.clone();
                hc.push(
                    div()
                        .id(sid(&format!("loc-expand-{code_s}")))
                        .cursor_pointer()
                        .child(
                            icon(
                                if expanded {
                                    "icon-chevron-up"
                                } else {
                                    "icon-chevron-down"
                                },
                                px(20.),
                            )
                            .text_color(text_secondary()),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.expanded_country =
                                    if this.expanded_country.as_deref() == Some(code2.as_str()) {
                                        None
                                    } else {
                                        Some(code2.clone())
                                    };
                                cx.notify();
                            }),
                        )
                        .into_any_element(),
                );
                if editing_list.is_none() {
                    hc.push(self.loc_more_btn(cx, &format!("country-{code_s}"), 20.0, false));
                }
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .px(px(12.))
                    .py(px(12.))
                    .when(expanded || country_selected, |d| d.bg(rgb(BLUE_80)))
                    .rounded(px(8.))
                    .children(hc)
                    .into_any_element()
            };

            let country_key = format!("country-{code_s}");
            let mut header_wrap: Vec<AnyElement> = vec![header];
            if self.loc_ctx_menu.as_deref() == Some(country_key.as_str()) {
                header_wrap.push(self.loc_ctx_card(
                    cx,
                    &country_key,
                    GeographicLocationConstraint::Country(country.code.clone()),
                    &country.name,
                    None,
                    "",
                    daita_override,
                    entry_mode,
                    true,
                ));
            }
            let mut card_children: Vec<AnyElement> =
                vec![div().relative().children(header_wrap).into_any_element()];
            if expanded {
                card_children.push(div().mx(px(12.)).child(divider()).into_any_element());
                for city in &country_cities {
                    let city_loc = LocationConstraint::Location(
                        GeographicLocationConstraint::City(
                            country.code.clone(),
                            city.code.clone(),
                        ),
                    );
                    let city_selected = self.loc_selected(entry_mode, &city_loc);
                    let loc_c = city_loc.clone();
                    let mut crow: Vec<AnyElement> = vec![div()
                        .id(sid(&format!(
                            "loc-city-{}-{}",
                            country.code, city.code
                        )))
                        .flex_1()
                        .min_w(px(0.))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .cursor_pointer()
                        .child(if city_selected {
                            icon("icon-checkmark", px(18.)).text_color(rgb(GREEN)).into_any_element()
                        } else {
                            div().w(px(18.)).into_any_element()
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .truncate()
                                .text_size(px(15.))
                                .text_color(rgb(if city_selected { GREEN } else { LOC_CITY }))
                                .child(city.name.clone()),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.set_location_constraint(loc_c.clone());
                                this.go_back(cx);
                            }),
                        )
                        .into_any_element()];
                    let city_row_key = format!("city-{}/{}", country.code, city.code);
                    crow.push(self.loc_more_btn(cx, &city_row_key, 20.0, false));
                    {
                        let city_key = format!("{}/{}", country.code, city.code);
                        let city_expanded =
                            query || self.expanded_city.as_deref() == Some(city_key.as_str());
                        let city_key_c = city_key.clone();
                        crow.push(
                            div()
                                .id(sid(&format!("loc-expand-city-{city_key}")))
                                .cursor_pointer()
                                .child(
                                    icon(
                                        if city_expanded {
                                            "icon-chevron-up"
                                        } else {
                                            "icon-chevron-down"
                                        },
                                        px(20.),
                                    )
                                    .text_color(text_secondary()),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.expanded_city =
                                            if this.expanded_city.as_deref()
                                                == Some(city_key_c.as_str())
                                            {
                                                None
                                            } else {
                                                Some(city_key_c.clone())
                                            };
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                        );
                    }
                    if let Some(list_id) = editing_list {
                        let geo = GeographicLocationConstraint::City(
                            country.code.clone(),
                            city.code.clone(),
                        );
                        let in_list = self
                            .settings
                            .as_ref()
                            .and_then(|s| s.custom_lists.iter().find(|l| l.id() == list_id))
                            .is_some_and(|l| self.geo_in_list(l, &geo));
                        crow.push(
                            div()
                                .id(sid(&format!(
                                    "loc-add-city-{}-{}",
                                    country.code, city.code
                                )))
                                .cursor_pointer()
                                .child(
                                    icon(
                                        if in_list {
                                            "icon-checkmark"
                                        } else {
                                            "icon-add"
                                        },
                                        px(20.),
                                    )
                                    .text_color(if in_list {
                                        rgb(GREEN).into()
                                    } else {
                                        text_secondary()
                                    }),
                                )
                                .on_mouse_up(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.toggle_list_membership(list_id, geo.clone());
                                        cx.notify();
                                    }),
                                )
                                .into_any_element(),
                        );
                    }
                    {
                        let mut row_kids: Vec<AnyElement> = vec![div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(6.))
                            .pl(px(24.))
                            .pr(px(12.))
                            .py(px(8.))
                            .when(city_selected, |d| d.bg(rgb(BLUE_80)))
                            .children(crow)
                            .into_any_element()];
                        if self.loc_ctx_menu.as_deref() == Some(city_row_key.as_str()) {
                            row_kids.push(self.loc_ctx_card(
                                cx,
                                &city_row_key,
                                GeographicLocationConstraint::City(
                                    country.code.clone(),
                                    city.code.clone(),
                                ),
                                &city.name,
                                None,
                                "",
                                daita_override,
                                entry_mode,
                                true,
                            ));
                        }
                        card_children.push(
                            div().relative().children(row_kids).into_any_element(),
                        );
                    }
                    // Servers in this city (pickable, official parity).
                    // Only shown when the city is expanded (or while
                    // searching): country -> cities -> servers, one
                    // level per dropdown like the official client.
                    let city_key2 = format!("{}/{}", country.code, city.code);
                    let show_servers = query
                        || self.expanded_city.as_deref() == Some(city_key2.as_str());
                    for relay in if show_servers { &city.relays } else { &[][..] } {
                        let host_loc = LocationConstraint::Location(
                            GeographicLocationConstraint::Hostname(
                                country.code.clone(),
                                city.code.clone(),
                                relay.inner.hostname.clone().into(),
                            ),
                        );
                        let host_selected = self.loc_selected(entry_mode, &host_loc);
                        let loc_c = host_loc.clone();
                        let host_label = relay.inner.hostname.clone();
                        let mut srow: Vec<AnyElement> = vec![div()
                            .id(sid(&format!(
                                "loc-host-{}-{}-{}",
                                country.code, city.code, host_label
                            )))
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .cursor_pointer()
                            .child(if host_selected {
                                icon("icon-checkmark", px(16.)).text_color(rgb(GREEN)).into_any_element()
                            } else {
                                div().w(px(16.)).into_any_element()
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .truncate()
                                    .text_size(px(14.))
                                    .text_color(rgb(if host_selected {
                                        GREEN
                                    } else if relay.inner.active {
                                        LOC_SERVER
                                    } else {
                                        LOC_SERVER_DOWN
                                    }))
                                    .child(host_label.clone()),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.set_location_constraint(loc_c.clone());
                                    this.go_back(cx);
                                }),
                            )
                            .into_any_element()];
                        if let Some(list_id) = editing_list {
                            let geo = GeographicLocationConstraint::Hostname(
                                country.code.clone(),
                                city.code.clone(),
                                relay.inner.hostname.clone().into(),
                            );
                            let in_list = self
                                .settings
                                .as_ref()
                                .and_then(|s| s.custom_lists.iter().find(|l| l.id() == list_id))
                                .is_some_and(|l| self.geo_in_list(l, &geo));
                            srow.push(
                                div()
                                    .id(sid(&format!(
                                        "loc-add-host-{}-{}-{}",
                                        country.code, city.code, host_label
                                    )))
                                    .cursor_pointer()
                                    .child(
                                        icon(
                                            if in_list {
                                                "icon-checkmark"
                                            } else {
                                                "icon-add"
                                            },
                                            px(18.),
                                        )
                                        .text_color(if in_list { rgb(GREEN).into() } else { text_secondary() }),
                                    )
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.toggle_list_membership(list_id, geo.clone());
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element(),
                            );
                        }
                        let host_row_key =
                            format!("host-{}/{}-{}", country.code, city.code, host_label);
                        if editing_list.is_none() {
                            srow.push(self.loc_more_btn(cx, &host_row_key, 18.0, false));
                        }
                        {
                            let mut row_kids: Vec<AnyElement> = vec![div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.))
                                .pl(px(56.))
                                .pr(px(12.))
                                .py(px(5.))
                                .when(host_selected, |d| d.bg(rgb(BLUE_80)))
                                .children(srow)
                                .into_any_element()];
                            if self.loc_ctx_menu.as_deref() == Some(host_row_key.as_str()) {
                                row_kids.push(self.loc_ctx_card(
                                    cx,
                                    &host_row_key,
                                    GeographicLocationConstraint::Hostname(
                                        country.code.clone(),
                                        city.code.clone(),
                                        host_label.clone().into(),
                                    ),
                                    &host_label,
                                    None,
                                    "",
                                    daita_override,
                                    entry_mode,
                                    true,
                                ));
                            }
                            card_children.push(
                                div().relative().children(row_kids).into_any_element(),
                            );
                        }
                    }
                }
            }
            children.push(
                div()
                    .w_full()
                    .rounded(px(8.))
                    .bg(rgb(BLUE_20))
                    .flex()
                    .flex_col()
                    .children(card_children)
                    .into_any_element(),
            );
            children.push(div().h(px(4.)).into_any_element());
            rendered += 1;
        }
        if rendered == 0 {
            children.push(small_text("No locations match your search.").into_any_element());
        }

        self.location_scaffold(cx, children)
    }

    fn location_scaffold(&mut self, cx: &mut Context<Self>, children: Vec<AnyElement>) -> Div {
        let right = div().flex().items_center().child(icon_btn(
            cx,
            "icon-filter-circle",
            px(24.),
            handler(|this, _, cx| {
                this.filter_entry = this.picking_entry;
                this.navigate(Screen::LocationFilter, cx);
            }),
        ));
        let header = screen_header(
            cx,
            &self.tr(Screen::SelectLocation.title()),
            true,
            None,
            Some(right),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(header)
            .child(
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .child(self.location_search_input.clone()),
            )
            .child(self.page(cx, children))
    }

    // ---------- Filter ----------

    pub fn location_filter_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        let entry = self.filter_entry;
        children.push(
            section_title(if entry {
                "Entry server filter"
            } else {
                "Exit server filter"
            })
            .into_any_element(),
        );
        children.push(
            small_text("Limit which servers can be selected by ownership and provider.")
                .into_any_element(),
        );

        children.push(section_title(&self.tr("Ownership")).into_any_element());
        let ownership_options: [(Option<Ownership>, &str); 3] = [
            (None, "Any"),
            (Some(Ownership::MullvadOwned), "Mullvad-owned"),
            (Some(Ownership::Rented), "Rented"),
        ];
        for (value, label) in ownership_options {
            let selected = self.filter_ownership == value;
            let v = value.clone();
            children.push(
                radio_row(
                    cx,
                    &format!("own-{label}"),
                    label,
                    None,
                    selected,
                    handler(move |this, _, cx| {
                        this.filter_ownership = v.clone();
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }

        children.push(section_title(&self.tr("Providers")).into_any_element());
        let mut providers: Vec<String> = Vec::new();
        if let Some(list) = &self.relay_list {
            for country in &list.countries {
                for city in &country.cities {
                    for relay in &city.relays {
                        let p = relay.provider.clone();
                        if !providers.contains(&p) {
                            providers.push(p);
                        }
                    }
                }
            }
        }
        providers.sort();
        if providers.is_empty() {
            children.push(small_text("Loading providers…").into_any_element());
        }
        let mut provider_rows: Vec<AnyElement> = Vec::new();
        for provider in providers {
            let checked = self.filter_providers.contains(&provider);
            let p = provider.clone();
            provider_rows.push(
                toggle_row(
                    cx,
                    &format!("prov-{provider}"),
                    &provider,
                    None,
                    checked,
                    true,
                    handler(move |this, _, cx| {
                        if this.filter_providers.contains(&p) {
                            this.filter_providers.remove(&p);
                        } else {
                            this.filter_providers.insert(p.clone());
                        }
                        cx.notify();
                    }),
                )
                .into_any_element(),
            );
        }

        children.push(nav_group(provider_rows));
        children.push(div().h(px(12.)).into_any_element());
        children.push(
            button(
                cx,
                "filter-apply",
                "Apply filter",
                BtnKind::Primary,
                true,
                handler(|this, _, cx| {
                    let ownership = this.filter_ownership.clone();
                    let providers: HashSet<String> = this.filter_providers.clone();
                    let entry = this.filter_entry;
                    this.with_settings(move |s| {
                        let c = MullvadApp::relay_constraints_mut(s);
                        let ownership_constraint = match ownership {
                            Some(o) => Constraint::Only(o),
                            None => Constraint::Any,
                        };
                        let providers_constraint = if providers.is_empty() {
                            Constraint::Any
                        } else {
                            match Providers::new(providers) {
                                Ok(p) => Constraint::Only(p),
                                Err(_) => Constraint::Any,
                            }
                        };
                        if entry {
                            c.wireguard_constraints.entry_ownership = ownership_constraint;
                            c.wireguard_constraints.entry_providers = providers_constraint;
                        } else {
                            c.ownership = ownership_constraint;
                            c.providers = providers_constraint;
                        }
                    });
                    this.go_back(cx);
                }),
            )
            .into_any_element(),
        );

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(screen_header(cx, "Filter servers", true, None, None))
            .child(self.page(cx, children))
    }

    // ---------- Account ----------

    pub fn account_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = Vec::new();
        children.extend(self.with_banner(Vec::new()));

        let device_name = match &self.device_state {
            mullvad_types::device::DeviceState::LoggedIn(ad) => ad.device.pretty_name(),
            _ => "Unknown device".into(),
        };
        children.push(small_text(self.tr("Device name")).into_any_element());
        children.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(4.))
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(rgb(WHITE))
                        .child(device_name),
                )
                .child(
                    div()
                        .id(sid("acc-manage-devices"))
                        .text_size(px(14.))
                        .text_color(rgb(WHITE))
                        .underline()
                        .cursor_pointer()
                        .child(self.tr("Manage devices"))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.navigate(Screen::ManageDevices, cx);
                            }),
                        ),
                )
                .into_any_element(),
        );

        let number = self.current_account_number().unwrap_or_default();
        let shown_number = if self.show_account_number {
            number.clone()
        } else {
            "\u{2022}".repeat(16)
        };
        let number_copy = number.clone();
        children.push(div().h(px(14.)).into_any_element());
        children.push(small_text(self.tr("Account number")).into_any_element());
        children.push(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .py(px(4.))
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(rgb(WHITE))
                        .child(shown_number),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.))
                        .child(icon_btn(
                            cx,
                            if self.show_account_number {
                                "icon-hide"
                            } else {
                                "icon-show"
                            },
                            px(22.),
                            handler(|this, _, cx| {
                                this.show_account_number = !this.show_account_number;
                                cx.notify();
                            }),
                        ))
                        .child(icon_btn(
                            cx,
                            "icon-copy",
                            px(20.),
                            handler(move |this, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    number_copy.clone(),
                                ));
                                this.set_banner("Account number copied to the clipboard.", "info");
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        );

        let (paid_until, expired) = match &self.account_data {
            Some(data) => (fmt_datetime(&data.expiry), data.is_expired()),
            None => ("…".into(), false),
        };
        children.push(div().h(px(14.)).into_any_element());
        children.push(small_text(self.tr("Paid until")).into_any_element());
        children.push(
            div()
                .pt(px(4.))
                .text_size(px(16.))
                .text_color(rgb(if expired { RED } else { WHITE }))
                .child(paid_until)
                .into_any_element(),
        );

        // Buy/Redeem/Log out pinned to the bottom of the screen
        // (official Account layout), outside the scroll page.
        let actions = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .px(px(16.))
            .pt(px(8.))
            .pb(px(16.))
            .child(
                div()
                    .id(sid("buy-more"))
                    .w_full()
                    .h(px(46.))
                    .rounded(px(4.))
                    .bg(rgb(GREEN_80))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(8.))
                    .px(px(16.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(GREEN)))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(WHITE))
                            .child(self.tr("Buy more credit")),
                    )
                    .child(icon("icon-external", px(18.)).text_color(rgb(WHITE)))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            this.send(DaemonCmd::GetWwwAuthToken);
                        }),
                    ),
            )
            .child(button(
                cx,
                "redeem-voucher-acc",
                &self.tr("Redeem voucher"),
                BtnKind::Green,
                true,
                handler(|this, _, cx| this.navigate(Screen::RedeemVoucher, cx)),
            ))
            .child(button(
                cx,
                "logout-btn",
                &self.tr("Log out"),
                BtnKind::Danger,
                true,
                handler(|this, _, cx| {
                    this.send(DaemonCmd::Logout);
                    cx.notify();
                }),
            ));
        // Big in-page title (official Account has no header bar), then
        // the back chevron + scrollable info, actions pinned below.
        let title = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .pt(px(10.))
            .pb(px(4.))
            .child(icon_btn(
                cx,
                "icon-chevron-left",
                px(26.),
                handler(|this, _, cx| this.go_back(cx)),
            ))
            .child(
                div()
                    .text_size(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(WHITE))
                    .truncate()
                    .child(self.tr("Account")),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(title)
            .child(self.page(cx, children))
            .child(actions)
    }

    pub fn expired_view(&mut self, cx: &mut Context<Self>) -> Div {
        let expiry = self
            .account_data
            .as_ref()
            .map(|d| fmt_date(&d.expiry))
            .unwrap_or_default();
        let mut children = vec![
            (div()
                .pt(px(24.))
                .flex()
                .justify_center()
                .child(self.logo(px(64.))))
            .into_any_element(),
            (section_title(&self.tr("Out of time"))).into_any_element(),
            (body_text(format!(
                "Your account ran out of time on {expiry}. Add more time to keep using Mullvad."
            )))
            .into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        children.push(div().h(px(12.)).into_any_element());
        children.push(
            button(
                cx,
                "expired-buy",
                &self.tr("Buy more credit"),
                BtnKind::Primary,
                true,
                handler(|this, _, _| {
                    this.send(DaemonCmd::GetWwwAuthToken);
                }),
            )
            .into_any_element(),
        );
        children.push(div().h(px(10.)).into_any_element());
        children.push(
            button(
                cx,
                "expired-redeem",
                &self.tr("Redeem voucher"),
                BtnKind::Ghost,
                true,
                handler(|this, _, cx| this.navigate(Screen::RedeemVoucher, cx)),
            )
            .into_any_element(),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(screen_header(cx, &self.tr("Out of time"), false, None, None))
            .child(self.page(cx, children))
    }

    pub fn redeem_voucher_view(&mut self, cx: &mut Context<Self>) -> Div {
        let mut children: Vec<AnyElement> = vec![
            (body_text(
                "Enter the code from your voucher to add time to your account. The code is \
                 printed on the receipt or voucher card.",
            ))
            .into_any_element(),
            (div().h(px(10.))).into_any_element(),
        ];
        children.extend(self.with_banner(Vec::new()));
        children.push(self.voucher_input.clone().into_any_element());
        children.push(div().h(px(14.)).into_any_element());
        children.push(
            button(
                cx,
                "submit-voucher",
                if self.busy {
                    "Redeeming…"
                } else {
                    "Redeem voucher"
                },
                BtnKind::Primary,
                !self.busy,
                handler(|this, _, cx| {
                    let code = this
                        .input_text(&this.voucher_input.clone(), cx)
                        .trim()
                        .to_string();
                    if code.is_empty() {
                        this.set_banner("Enter a voucher code first.", "warning");
                        cx.notify();
                        return;
                    }
                    this.busy = true;
                    this.send(DaemonCmd::SubmitVoucher(code));
                    cx.notify();
                }),
            )
            .into_any_element(),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(screen_header(cx, &self.tr("Redeem voucher"), true, None, None))
            .child(self.page(cx, children))
    }

    pub fn voucher_success_view(&mut self, cx: &mut Context<Self>) -> Div {
        let (added, expiry) = match &self.voucher_result {
            Some(v) => (fmt_duration(v.time_added), fmt_date(&v.new_expiry)),
            None => ("-".into(), "-".into()),
        };
        let children = vec![
            (div()
                .pt(px(24.))
                .flex()
                .justify_center()
                .child(icon("icon-checkmark-circle", px(64.)).text_color(rgb(GREEN))))
            .into_any_element(),
            (section_title("Voucher redeemed")).into_any_element(),
            (body_text(self.trf(
                "%(duration)s was added, account paid until %(expiry)s.",
                &[("duration", added), ("expiry", expiry)],
            )))
            .into_any_element(),
            (div().h(px(12.))).into_any_element(),
            (button(
                cx,
                "voucher-success-continue",
                &self.tr("Continue"),
                BtnKind::Primary,
                true,
                handler(|this, _, cx| this.replace_screen(Screen::Main, cx)),
            ))
            .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(self.page(cx, children))
    }

    pub fn setup_finished_view(&mut self, cx: &mut Context<Self>) -> Div {
        let number = self
            .created_account
            .clone()
            .or_else(|| self.current_account_number())
            .unwrap_or_default();
        let number_copy = number.clone();
        let children = vec![
            (div()
                .pt(px(24.))
                .flex()
                .justify_center()
                .child(icon("icon-checkmark-circle", px(64.)).text_color(rgb(GREEN))))
            .into_any_element(),
            (section_title(&self.tr("Account created"))).into_any_element(),
            (body_text(
                "Save your account number somewhere safe - it is your username and password, \
                 and it cannot be recovered if lost. Tap it to copy.",
            ))
            .into_any_element(),
            (div().h(px(12.))).into_any_element(),
            (div()
                .id(sid("created-copy"))
                .w_full()
                .rounded(px(6.))
                .bg(rgb(BLUE_10))
                .py(px(16.))
                .flex()
                .justify_center()
                .cursor_pointer()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(CHALK))
                        .child(number.clone()),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(number_copy.clone()));
                        this.set_banner("Account number copied to the clipboard.", "info");
                        cx.notify();
                    }),
                ))
            .into_any_element(),
            (div().h(px(16.))).into_any_element(),
            (button(
                cx,
                "setup-continue",
                &self.tr("Continue"),
                BtnKind::Primary,
                true,
                handler(|this, _, cx| this.replace_screen(Screen::Main, cx)),
            ))
            .into_any_element(),
        ];
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(DARK_BLUE))
            .child(self.page(cx, children))
    }
}
