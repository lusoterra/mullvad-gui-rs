//! mullvad-gui-rs - native Linux GUI for the Mullvad VPN daemon.
//!
//! A drop-in replacement for the Electron GUI: same daemon (gRPC management
//! interface), same per-user gui_settings.json, same icons/branding, but
//! rendered by GPUI directly on the GPU. No Electron, no webview, no Node.
//!
//! Window behaviour: on Wayland the main window is a layer-shell surface
//! anchored to the bottom-right of the screen (like the official client's
//! pinned tray window on Windows: no taskbar icon, not movable, toggled
//! from the systray). GPUI cannot move normal windows or hide layer-shell
//! surfaces, so toggling destroys/recreates the surface. Compositors
//! without layer-shell (and X11) fall back to a normal window that
//! minimizes to the tray.

mod app;
mod assets;
mod components;
mod daemon;
mod globe;
mod guisettings;
mod i18n;
mod linux;
mod map;
mod settings_views;
mod textinput;
mod theme;
mod tray;
mod views;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use mullvad_management_interface::client::DaemonEvent;

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Global, KeyBinding, Pixels, Point, QuitMode,
    TitlebarOptions, WeakEntity, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, actions,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, size,
};
use gpui_platform::application;

use crate::daemon::{CmdTx, DaemonCmd, UiEvent};
use crate::tray::{TrayAction, TrayIconState};

actions!(mullvad_app, [QuitApp]);

pub struct WinState {
    handle: Option<AnyWindowHandle>,
    view: Option<WeakEntity<app::MullvadApp>>,
    /// Prefer a layer-shell surface (Wayland); cleared permanently if the
    /// compositor rejects it.
    layer_shell: bool,
    opening: bool,
    cmd_tx: CmdTx,
    tray_tx: Option<tokio::sync::mpsc::UnboundedSender<crate::tray::TrayState>>,
    gui: guisettings::GuiSettings,
    start_minimized: bool,
    /// Layer-shell placement computed from the last tray activation point:
    /// (panel edge, panel thickness px, margin_right, margin_top_along).
    placement: Option<(PanelEdge, f32, f32, f32)>,
    /// Raw tray activation point (global coords from ksni), used to place
    /// the normal-window fallback next to the tray icon.
    tray_point: Option<(i32, i32)>,
    /// Last app snapshot, captured when a layer-shell window is hidden
    /// (destroyed) so reopening shows the previous state instantly
    /// instead of flashing launch/unsecured while the daemon snapshot
    /// refreshes - and never replays the tray lock animation.
    cache: Option<WindowCache>,
    /// Last window scale factor reported by GPUI (for interpreting tray
    /// activation coordinates, which may be physical pixels).
    last_scale: f32,
    /// Tunnel-state mirror kept alive even with no window, so the tray
    /// icon shows the daemon state from startup (no red lock while the
    /// window is closed, no animation replay on the first open).
    tunnel_state: Option<mullvad_types::states::TunnelState>,
    /// Tray lock frame for the windowless mirror (the view drives its
    /// own frame while a window exists).
    tray_frame: u8,
    /// Set once the first tunnel state has been observed; the first
    /// state snaps the frame instead of walking the lock animation.
    tray_has_state: bool,
    /// Monotonic window generation: bumped on every hide/remove. An open
    /// completing for an older generation removes its stale window
    /// instead of clobbering the current handle.
    win_gen: u64,
    /// When `opening` was set; a watchdog clears a stuck flag (open that
    /// never resolved) so the tray can still reopen the window.
    opening_since: Option<std::time::Instant>,
}

#[derive(Clone)]
pub struct WindowCache {
    tunnel_state: Option<mullvad_types::states::TunnelState>,
    settings: Option<mullvad_types::settings::Settings>,
    relay_list: Option<mullvad_types::relay_list::RelayList>,
    offline_location: Option<(f64, f64)>,
    feature_indicators: Option<mullvad_types::features::FeatureIndicators>,
    map_center: (f64, f64, f64),
    goal: (f64, f64, f64),
}

/// Append a line to `$XDG_RUNTIME_DIR/mullvad-gui-rs.log` (also stderr):
/// placement diagnostics that are invisible when launched from a .desktop
/// file (user can inspect after a misaligned tray popup).
pub fn debug_log(msg: String) {
    eprintln!("mullvad-gui-rs: {msg}");
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        let path = std::path::PathBuf::from(dir).join("mullvad-gui-rs.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            use std::io::Write;
            let _ = writeln!(f, "{msg}");
        }
    }
}

/// Bounds of the display containing (`x`, `y`), or of the first display
/// (same fallback the layer-shell placement uses).
pub fn display_bounds_for_point(cx: &App, x: i32, y: i32) -> Option<Bounds<Pixels>> {
    let displays = cx.displays();
    displays
        .iter()
        .find(|d| {
            let b = d.bounds();
            let fx = x as f32;
            let fy = y as f32;
            fx >= f32::from(b.left())
                && fx < f32::from(b.right())
                && fy >= f32::from(b.top())
                && fy < f32::from(b.bottom())
        })
        .or_else(|| displays.first())
        .map(|d| d.bounds())
}

/// Which screen edge the panel/tray sits on, detected from the tray
/// activation point (the icon must lie inside its panel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelEdge {
    Bottom,
    Top,
    Left,
    Right,
}

/// (edge, estimated panel thickness px, display bounds) for a tray point.
/// Thickness = twice the icon-center distance from that edge (icons sit
/// centered in their panel), clamped to a sane panel range.
pub fn panel_edge_for_point(
    cx: &App,
    x: i32,
    y: i32,
) -> Option<(PanelEdge, f32, Bounds<Pixels>, f32, f32, f32)> {
    // Returns (edge, thickness, display bounds, local_x, local_y, scale).
    // Tray activation coords may be physical pixels while GPUI display
    // bounds are logical (HiDPI): if the raw point lands outside every
    // display, retry interpreted at each display's scale factor.
    let displays = cx.displays();
    let find = |lx: f32, ly: f32| {
        displays.iter().find(|d| {
            let b = d.bounds();
            lx >= f32::from(b.left())
                && lx < f32::from(b.right())
                && ly >= f32::from(b.top())
                && ly < f32::from(b.bottom())
        })
    };
    let scale = cx
        .try_global::<WindowGlobal>()
        .map(|g| g.0.lock().unwrap().last_scale)
        .unwrap_or(1.0);
    let (disp, lx, ly) = match find(x as f32, y as f32) {
        Some(d) => (d.clone(), x as f32, y as f32),
        None => {
            let mut picked = None;
            if scale > 0.01 && (scale - 1.0).abs() > 0.01 {
                let (px_, py_) = (x as f32 / scale, y as f32 / scale);
                if let Some(d) = find(px_, py_) {
                    picked = Some((d.clone(), px_, py_));
                }
            }
            picked.or_else(|| {
                displays
                    .first()
                    .map(|d| (d.clone(), x as f32, y as f32))
            })?
        }
    };
    let b = disp.bounds();
    let (dw, dh) = (f32::from(b.size.width), f32::from(b.size.height));
    let local_x = lx - f32::from(b.left());
    let local_y = ly - f32::from(b.top());
    let candidates = [
        (PanelEdge::Bottom, dh - local_y),
        (PanelEdge::Top, local_y),
        (PanelEdge::Left, local_x),
        (PanelEdge::Right, dw - local_x),
    ];
    let (edge, dist) = candidates
        .iter()
        .min_by(|a, b2| a.1.partial_cmp(&b2.1).unwrap_or(std::cmp::Ordering::Equal))
        .copied()?;
    let thickness = (2.0 * dist).clamp(24.0, 72.0);
    Some((edge, thickness, b, local_x, local_y, scale))
}

/// Window origin for the normal-window fallback: flush against the panel
/// edge (zero clearance), centered on the tray icon along the edge,
/// clamped fully inside the display.
pub fn fallback_origin(cx: &App, tray_point: Option<(i32, i32)>) -> Option<Point<Pixels>> {
    let (x, y) = tray_point?;
    let (edge, thickness, b, local_x, local_y, _scale) = panel_edge_for_point(cx, x, y)?;
    let win_w = f32::from(px(theme::WINDOW_W));
    let win_h = f32::from(px(theme::WINDOW_H));
    let (dw, dh) = (f32::from(b.size.width), f32::from(b.size.height));
    let max_ox = (dw - win_w).max(0.0);
    let max_oy = (dh - win_h).max(0.0);
    let (ox, oy) = match edge {
        PanelEdge::Bottom => (
            (local_x - win_w / 2.0).clamp(0.0, max_ox),
            (dh - thickness - win_h).clamp(0.0, max_oy),
        ),
        PanelEdge::Top => ((local_x - win_w / 2.0).clamp(0.0, max_ox), thickness.min(max_oy)),
        PanelEdge::Left => (
            thickness.min(max_ox),
            (local_y - win_h / 2.0).clamp(0.0, max_oy),
        ),
        PanelEdge::Right => (
            (dw - thickness - win_w).clamp(0.0, max_ox),
            (local_y - win_h / 2.0).clamp(0.0, max_oy),
        ),
    };
    Some(point(b.left() + px(ox), b.top() + px(oy)))
}

/// Compute layer-shell placement flush against the panel edge, centered
/// on the tray icon (horizontally on top/bottom panels, vertically on
/// side panels). Returns (edge, thickness, margin_right, margin_top_along).
pub fn placement_for_point(cx: &App, x: i32, y: i32) -> (PanelEdge, f32, f32, f32) {
    let Some((edge, thickness, b, local_x, local_y, scale)) =
        panel_edge_for_point(cx, x, y)
    else {
        return (PanelEdge::Bottom, 36.0, 8.0, 0.0);
    };
    let (dw, dh) = (f32::from(b.size.width), f32::from(b.size.height));
    let win_w = f32::from(px(theme::WINDOW_W));
    let win_h = f32::from(px(theme::WINDOW_H));
    let margin_right = (dw - local_x - win_w / 2.0).clamp(0.0, (dw - win_w).max(0.0));
    let margin_top_along = (local_y - win_h / 2.0).clamp(0.0, (dh - win_h).max(0.0));
    debug_log(format!(
        "tray placement point=({x},{y}) scale={scale} display={dw}x{dh}@{},{:?} local=({local_x:.0},{local_y:.0}) edge={edge:?} panel_est={thickness:.0} along margins: right={margin_right:.0} top={margin_top_along:.0} (flush via exclusive zone 0)",
        f32::from(b.left()),
        f32::from(b.top())
    ));
    (edge, thickness, margin_right, margin_top_along)
}

fn tray_frame_target(state: &Option<mullvad_types::states::TunnelState>) -> u8 {
    match state.as_ref() {
        Some(mullvad_types::states::TunnelState::Connected { .. }) => 8,
        Some(mullvad_types::states::TunnelState::Connecting { .. }) => 9,
        _ => 0,
    }
}

/// Push a tray update computed from the windowless state mirror.
fn tray_push_stateless(st: &WinState) {
    let Some(tx) = &st.tray_tx else { return };
    use mullvad_types::states::TunnelState;
    let (icon, connected, connecting, disconnected) = match &st.tunnel_state {
        Some(TunnelState::Connected { .. }) => (TrayIconState::Secured, true, false, false),
        Some(TunnelState::Connecting { .. }) => (TrayIconState::Securing, false, true, false),
        Some(TunnelState::Error(_)) => (TrayIconState::Notification, false, false, true),
        _ => (TrayIconState::Unsecured, false, false, true),
    };
    let mut icon = icon;
    let target = tray_frame_target(&st.tunnel_state);
    if icon != TrayIconState::Notification && st.tray_frame != target {
        icon = TrayIconState::Securing;
    }
    let mut tooltip = "Mullvad VPN".to_string();
    if connected || connecting {
        tooltip = "Mullvad VPN - Connected".into();
    } else if matches!(st.tunnel_state.as_ref(), Some(TunnelState::Disconnected { .. })) {
        tooltip = "Mullvad VPN - Disconnected".into();
    }
    let _ = tx.send(crate::tray::TrayState {
        icon,
        frame: st.tray_frame,
        tooltip,
        connected,
        connecting,
        disconnected,
        monochrome: st.gui.monochromatic_icon,
    });
}

/// Remove every open window (used on quit: destroying windows while the
/// Wayland connection is still alive avoids a teardown segfault when the
/// app drops with windows open - see gpui issue #229).
pub fn remove_all_windows(cx: &mut App) {
    let handle = {
        let g = cx.global::<WindowGlobal>();
        let mut st = g.0.lock().unwrap();
        st.win_gen += 1;
        st.opening = false;
        st.opening_since = None;
        st.handle.take()
    };
    if let Some(h) = handle {
        let _ = h.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
}

/// Quit the app: tear down windows first, then exit (Option 1 of the
/// "quit" semantics: GUI only, or disconnect the tunnel as well).
pub fn quit_app(cx: &mut App, disconnect: bool) {
    if disconnect {
        let g = cx.global::<WindowGlobal>();
        let cmd_tx = g.0.lock().unwrap().cmd_tx.clone();
        let _ = cmd_tx.send(DaemonCmd::Disconnect);
    }
    remove_all_windows(cx);
    cx.quit();
}

pub fn set_tray_placement(cx: &App, x: i32, y: i32) {
    let placement = placement_for_point(cx, x, y);
    if let Some(g) = cx.try_global::<WindowGlobal>() {
        let mut st = g.0.lock().unwrap();
        st.placement = Some(placement);
        st.tray_point = Some((x, y));
    }
}

/// GPUI global holding the main-window state (for tray show/hide).
pub struct WindowGlobal(pub Arc<Mutex<WinState>>);

impl Global for WindowGlobal {}

fn current_view(state: &Arc<Mutex<WinState>>) -> Option<WeakEntity<app::MullvadApp>> {
    state.lock().unwrap().view.clone()
}

fn clear_dead_view(state: &Arc<Mutex<WinState>>, dead: &WeakEntity<app::MullvadApp>) {
    let mut st = state.lock().unwrap();
    if st
        .view
        .as_ref()
        .is_some_and(|v| v.entity_id() == dead.entity_id())
    {
        st.view = None;
        st.handle = None;
    }
}

/// Show the main window: activate it if it exists, otherwise (re)create it.
pub fn show_main_window(cx: &mut App) {
    let (handle, opening) = {
        let g = cx.global::<WindowGlobal>();
        let st = g.0.lock().unwrap();
        (st.handle, st.opening)
    };
    if let Some(h) = handle {
        let ok = h
            .update(cx, |_, window, _| {
                window.activate_window();
            })
            .is_ok();
        if ok {
            cx.activate(true);
            return;
        }
        // Stale handle (the compositor closed the surface underneath
        // us): drop our references and reopen below.
        debug_log("stale window handle on show; recreating".into());
        let g = cx.global::<WindowGlobal>();
        let mut st = g.0.lock().unwrap();
        st.handle = None;
        st.view = None;
    }
    if !opening {
        open_main_window(cx);
    }
}

impl WindowCache {
    pub fn new(
        tunnel_state: Option<mullvad_types::states::TunnelState>,
        settings: Option<mullvad_types::settings::Settings>,
        relay_list: Option<mullvad_types::relay_list::RelayList>,
        offline_location: Option<(f64, f64)>,
        feature_indicators: Option<mullvad_types::features::FeatureIndicators>,
        map_center: (f64, f64, f64),
        goal: (f64, f64, f64),
    ) -> Self {
        Self {
            tunnel_state,
            settings,
            relay_list,
            offline_location,
            feature_indicators,
            map_center,
            goal,
        }
    }
}

/// Stash a state snapshot for the next window open (called by the view
/// itself while it is being updated - see the hide crash note below).
pub fn store_window_cache(cx: &App, cache: WindowCache) {
    let Some(g) = cx.try_global::<WindowGlobal>() else {
        return;
    };
    let mut st = g.0.lock().unwrap_or_else(|e| e.into_inner());
    st.tunnel_state = cache.tunnel_state.clone();
    st.tray_frame = tray_frame_target(&st.tunnel_state);
    st.cache = Some(cache);
}

/// Hide the main window: minimize a normal window, or destroy a layer-shell
/// surface (GPUI cannot hide layer-shell surfaces any other way).
///
/// The caller (the view, mid-update) snapshots its state via
/// `store_window_cache` beforehand: re-entering the view with
/// `view.update()` from here panicked with "cannot update MullvadApp
/// while it is already being updated" on every tray-click hide, so the
/// first click never closed anything.
pub fn hide_main_window(cx: &mut App) {
    let (handle, layer) = {
        let g = cx.global::<WindowGlobal>();
        let st = g.0.lock().unwrap();
        (st.handle, st.layer_shell)
    };
    if let Some(h) = handle {
        if layer {
            let ok = h
                .update(cx, |_, window, _| {
                    window.remove_window();
                })
                .is_ok();
            if !ok {
                debug_log("stale window handle on hide".into());
            }
            let g = cx.global::<WindowGlobal>();
            let mut st = g.0.lock().unwrap();
            st.win_gen += 1;
            st.opening = false;
            st.opening_since = None;
            st.handle = None;
            st.view = None;
        } else {
            let _ = h.update(cx, |_, window, _| {
                window.minimize_window();
            });
        }
    }
}

fn open_main_window(cx: &mut App) {
    let (state_arc, layer, cmd_tx, tray_tx, gui, start_minimized, placement, tray_point, open_gen) = {
        let g = cx.global::<WindowGlobal>();
        let mut st = g.0.lock().unwrap();
        if st.opening || st.handle.is_some() {
            return;
        }
        st.opening = true;
        st.opening_since = Some(std::time::Instant::now());
        let open_gen = st.win_gen;
        // Reload GUI settings from disk: the app saves every change
        // there, and our in-memory clone would otherwise go stale
        // across window recreations (losing e.g. lastKnownLocation).
        st.gui = guisettings::GuiSettings::load();
        let gui = st.gui.clone();
        let start_minimized = st.start_minimized || gui.start_minimized;
        (
            g.0.clone(),
            st.layer_shell,
            st.cmd_tx.clone(),
            st.tray_tx.clone(),
            gui,
            start_minimized,
            st.placement,
            st.tray_point,
            open_gen,
        )
    };

    let bounds = match (!layer)
        .then(|| fallback_origin(cx, tray_point))
        .flatten()
    {
        Some(origin) => Bounds::new(origin, size(px(theme::WINDOW_W), px(theme::WINDOW_H))),
        None => Bounds::centered(None, size(px(theme::WINDOW_W), px(theme::WINDOW_H)), cx),
    };
    debug_log(format!(
        "opening window layer={layer} bounds={bounds:?} tray_point={tray_point:?}"
    ));
    let options = if layer {
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("mullvad-gui-rs".into()),
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::LayerShell(LayerShellOptions {
                namespace: "mullvad-gui-rs".to_string(),
                layer: Layer::Top,
                anchor: match placement {
                    Some((PanelEdge::Top, _, _, _)) => Anchor::TOP | Anchor::RIGHT,
                    Some((PanelEdge::Left, _, _, _)) => Anchor::LEFT | Anchor::TOP,
                    Some((PanelEdge::Right, _, _, _)) => Anchor::RIGHT | Anchor::TOP,
                    _ => Anchor::BOTTOM | Anchor::RIGHT,
                },
                // Exclusive zone 0 asks the compositor to place us
                // adjacent to every surface that reserves space (the
                // panel): KWin anchors us at the panel's reserved edge
                // exactly, for any panel thickness or floating style.
                // The perpendicular margin must therefore be ZERO -
                // adding the estimated thickness on top double-counts
                // the panel and leaves a gap (seen in the placement
                // diagnostics on Plasma 6).
                exclusive_zone: Some(px(0.)),
                margin: Some(match placement {
                    Some((PanelEdge::Bottom, _, right, _)) => (px(0.), px(right), px(0.), px(0.)),
                    Some((PanelEdge::Top, _, right, _)) => (px(0.), px(right), px(0.), px(0.)),
                    Some((PanelEdge::Left, _, _, along)) => (px(along), px(0.), px(0.), px(0.)),
                    Some((PanelEdge::Right, _, _, along)) => (px(along), px(0.), px(0.), px(0.)),
                    None => (px(0.), px(8.), px(0.), px(0.)),
                }),
                keyboard_interactivity: KeyboardInteractivity::OnDemand,
                ..Default::default()
            }),
            ..Default::default()
        }
    } else {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // Transparent so the app card's border/shadow frame shows
            // the desktop through the margin, like the layer-shell path.
            window_background: WindowBackgroundAppearance::Transparent,
            titlebar: Some(TitlebarOptions {
                title: Some("Mullvad VPN".into()),
                ..Default::default()
            }),
            app_id: Some("mullvad-gui-rs".into()),
            window_min_size: Some(size(px(320.), px(420.))),
            ..Default::default()
        }
    };

    let state_for_builder = state_arc.clone();
    let opening = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            app::MullvadApp::new(cx, cmd_tx, tray_tx, gui)
        });
        let cache = {
            let mut st = state_for_builder.lock().unwrap();
            st.view = Some(view.downgrade());
            st.cache.clone()
        };
        if let Some(c) = cache {
            let cache_ts = c.tunnel_state.clone();
            let _ = view.update(cx, |this, _| {
                this.tunnel_state = c.tunnel_state;
                this.settings = c.settings;
                this.relay_list = c.relay_list;
                // Reopening always lands on the main screen, wherever
                // the window was closed from (like the official
                // client's tray popup).
                this.screen = app::Screen::Main;
                this.history.clear();
                this.offline_location = c.offline_location;
                this.feature_indicators = c.feature_indicators;
                this.tray_frame = this.tray_target_frame();
                this.window_visible = true;
                // Camera + transition state are part of the snapshot:
                // without them a reopened window landed on the default
                // 0,0 view and replayed the Launch intro slide while
                // the "Connecting to Mullvad..." screen showed.
                this.map_center_lat = c.map_center.0;
                this.map_center_lon = c.map_center.1;
                this.map_zoom = c.map_center.2;
                this.goal_lat = c.goal.0;
                this.goal_lon = c.goal.1;
                this.goal_zoom = c.goal.2;
                this.map_anim = None;
                this.nav_prev = None;
            });
            let mut st = state_for_builder.lock().unwrap();
            st.tunnel_state = cache_ts;
            st.tray_has_state = true;
            st.tray_frame = tray_frame_target(&st.tunnel_state);
        }
        {
            // Close-to-tray for every window kind: closing minimizes a
            // normal window or destroys a layer-shell surface (with a
            // state snapshot for instant reopen), unless we are really
            // quitting. Without a handler on layer-shell windows the
            // compositor destroyed the surface behind our back, leaving
            // stale handle/view state that broke the next close.
            let weak_close = view.downgrade();
            let layer_close = layer;
            window.on_window_should_close(cx, move |window, cx| {
                let quitting = weak_close
                    .update(cx, |this, _| this.quitting)
                    .unwrap_or(false);
                if quitting {
                    return true;
                }
                if layer_close {
                    // Destroy after the close request completes: hiding
                    // the window from inside its own close callback is
                    // re-entrant.
                    let weak_hide = weak_close.clone();
                    cx.spawn(async move |cx| {
                        let _ = weak_hide.update(cx, |this, cx| this.hide_window(cx));
                    })
                    .detach();
                } else {
                    window.minimize_window();
                    let _ = weak_close.update(cx, |this, cx| {
                        this.window_visible = false;
                        cx.notify();
                    });
                }
                false
            });
        }
        if !layer {
            if start_minimized {
                window.minimize_window();
                view.update(cx, |this, _| {
                    this.window_visible = false;
                });
            }
        }
        view.update(cx, |this, _| this.push_tray_state());
        view
    });

    let state_for_result = state_arc;
    cx.spawn(async move |cx| {
        match opening.await {
            Ok(h) => {
                let handle: AnyWindowHandle = h.into();
                let (cmd_tx, layer, superseded) = {
                    let mut st = state_for_result.lock().unwrap();
                    // A hide/remove while this open was in flight
                    // supersedes it: take the window down instead of
                    // clobbering the (already-cleared) handle.
                    let superseded = st.win_gen != open_gen;
                    if superseded {
                        debug_log("open superseded mid-flight; removing stale window".into());
                    } else {
                        st.opening = false;
                        st.opening_since = None;
                        st.handle = Some(handle);
                    }
                    (st.cmd_tx.clone(), st.layer_shell, superseded)
                };
                if superseded {
                    let _ = handle.update(cx, |_, window, _| {
                        window.remove_window();
                    });
                    return;
                }
                let _ = cmd_tx.send(DaemonCmd::RefreshSnapshot);
                if layer {
                    cx.update(|app| {
                        app.activate(true);
                    });
                }
            }
            Err(e) => {
                let was_layer = {
                    let mut st = state_for_result.lock().unwrap();
                    st.opening = false;
                    let was = st.layer_shell;
                    if was {
                        debug_log(format!(
                            "layer-shell window rejected ({e}); falling back to a normal window"
                        ));
                        st.layer_shell = false;
                    }
                    was
                };
                if was_layer {
                    cx.update(|app| open_main_window(app));
                } else {
                    eprintln!("mullvad-gui-rs: failed to open window: {e}");
                    cx.update(|app| app.quit());
                }
            }
        }
    })
    .detach();
}

fn main() {
    // Panic diagnostics: the app usually runs detached (desktop file /
    // tray), so a panic backtrace would otherwise vanish. Mirror it into
    // the same runtime log the placement diagnostics use.
    {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            let msg = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "panic".to_string());
            let loc = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let bt = std::backtrace::Backtrace::force_capture();
            debug_log(format!("PANIC: {msg} at {loc}
{bt}"));
            default_hook(info);
        }));
    }

    // Warm the globe caches (texture decode, strip parsing) off the UI
    // thread so the first frame is not paying for them.
    std::thread::Builder::new()
        .name("globe-warmup".into())
        .spawn(|| crate::globe::warmup())
        .ok();

    let args: Vec<String> = std::env::args().collect();
    let start_minimized_arg = args.iter().any(|a| a == "--minimized" || a == "-m");

    // Single-instance: a second launch asks the first to show its window.
    let (wake_tx, wake_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
    let wake_tx_cb = wake_tx.clone();
    let Some(_guard) = linux::SingleInstance::acquire(move || {
        let _ = wake_tx_cb.send(());
    }) else {
        // Another instance is already running and has been told to show up.
        return;
    };
    // The guard owns the flock + activation socket for the process lifetime.
    std::mem::forget(_guard);

    let gui = guisettings::GuiSettings::load();
    let start_minimized = start_minimized_arg || gui.start_minimized;

    let (cmd_tx, mut event_rx) = daemon::spawn_bridge();
    let (tray_state_tx, mut tray_action_rx) = tray::spawn_tray();

    let on_wayland = std::env::var_os("WAYLAND_DISPLAY")
        .is_some_and(|v| !v.is_empty());

    application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            if let Err(e) = cx.text_system().add_fonts(assets::embedded_fonts()) {
                eprintln!("mullvad-gui-rs: failed to register fonts: {e}");
            }
            textinput::register_keys(cx);
            cx.bind_keys([KeyBinding::new("ctrl-q", QuitApp, None)]);

            let state = WinState {
                handle: None,
                view: None,
                layer_shell: on_wayland,
                opening: false,
                opening_since: None,
                tunnel_state: None,
                tray_frame: 0,
                tray_has_state: false,
                win_gen: 0,
                cmd_tx: cmd_tx.clone(),
                tray_tx: Some(tray_state_tx.clone()),
                gui: gui.clone(),
                start_minimized,
                placement: None,
                tray_point: None,
                cache: None,
                last_scale: 1.0,
            };
            let state_arc = Arc::new(Mutex::new(state));
            cx.set_global(WindowGlobal(state_arc.clone()));

            // --- Long-lived loops (survive window recreation) ---

            // Daemon events -> UI
            {
                let state_ev = state_arc.clone();
                cx.spawn(async move |_cx| {
                    while let Some(ev) = event_rx.recv().await {
                        // Mirror the tunnel state even without a live
                        // window so the tray icon is correct from the
                        // very first daemon event (no red lock at
                        // startup, no replay animation on open).
                        let mut windowless = false;
                        if let UiEvent::Daemon(DaemonEvent::TunnelState(ts)) = &ev
                        {
                            let mut st = state_ev.lock().unwrap();
                            st.tunnel_state = Some(ts.clone());
                            if !st.tray_has_state {
                                // First state ever: snap, don't animate.
                                st.tray_has_state = true;
                                st.tray_frame = tray_frame_target(&st.tunnel_state);
                            }
                            if st.view.is_none() {
                                windowless = true;
                                tray_push_stateless(&st);
                            }
                        }
                        if let Some(weak) = current_view(&state_ev) {
                            if weak
                                .update(_cx, |this, cx| this.apply_ui_event(ev, cx))
                                .is_err()
                            {
                                clear_dead_view(&state_ev, &weak);
                            }
                        } else if !windowless {
                            // No live view: a fresh window re-syncs via
                            // RefreshSnapshot on creation.
                        }
                    }
                })
                .detach();
            }

            // Tray actions -> UI (or direct handling when no window exists)
            {
                let state_tr = state_arc.clone();
                cx.spawn(async move |_cx| {
                    while let Some(action) = tray_action_rx.recv().await {
                        let mut handled = false;
                        if let Some(weak) = current_view(&state_tr) {
                            if weak
                                .update(_cx, |this, cx| this.handle_tray_action(action.clone(), cx))
                                .is_ok()
                            {
                                handled = true;
                            } else {
                                clear_dead_view(&state_tr, &weak);
                            }
                        }
                        if !handled {
                            let cmd_tx = {
                                let st = state_tr.lock().unwrap();
                                st.cmd_tx.clone()
                            };
                            match action {
                                TrayAction::Activate { x, y, .. } => {
                                    _cx.update(|app| {
                                        set_tray_placement(app, x, y);
                                        show_main_window(app);
                                    });
                                }
                                TrayAction::Connect => {
                                    let _ = cmd_tx.send(DaemonCmd::Connect);
                                }
                                TrayAction::Disconnect => {
                                    let _ = cmd_tx.send(DaemonCmd::Disconnect);
                                }
                                TrayAction::Reconnect => {
                                    let _ = cmd_tx.send(DaemonCmd::Reconnect);
                                }
                                TrayAction::QuitGui => {
                                    _cx.update(|app| quit_app(app, false));
                                }
                                TrayAction::Quit => {
                                    _cx.update(|app| quit_app(app, true));
                                }
                            }
                        }
                    }
                })
                .detach();
            }

            // Second-instance activation -> show window
            {
                let state_wake = state_arc.clone();
                let mut wake_rx = wake_rx;
                cx.spawn(async move |_cx| {
                    while wake_rx.recv().await.is_some() {
                        let mut handled = false;
                        if let Some(weak) = current_view(&state_wake) {
                            handled = weak
                                .update(_cx, |this, cx| this.show_window(cx))
                                .is_ok();
                            if !handled {
                                clear_dead_view(&state_wake, &weak);
                            }
                        }
                        if !handled {
                            _cx.update(|app| show_main_window(app));
                        }
                    }
                })
                .detach();
            }

            // Pulse / tray-animation ticker (tray lock frames while
            // connecting). With no window, the state mirror drives the
            // frame instead of the view.
            {
                let state_tick = state_arc.clone();
                cx.spawn(async move |_cx| loop {
                    _cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    if let Some(weak) = current_view(&state_tick) {
                        if weak
                            .update(_cx, |this, _cx| {
                                let connecting = this.tunnel_state.as_ref().is_some_and(|s| {
                                    matches!(
                                        s,
                                        mullvad_types::states::TunnelState::Connecting { .. }
                                    )
                                });
                                if connecting {
                                    this.tray_frame = (this.tray_frame + 1).min(9);
                                    this.push_tray_state();
                                }
                            })
                            .is_err()
                        {
                            clear_dead_view(&state_tick, &weak);
                        }
                    } else {
                        // Windowless: walk the mirror frame toward its
                        // target and watch for a stuck `opening` flag.
                        let mut st = state_tick.lock().unwrap();
                        let target = tray_frame_target(&st.tunnel_state);
                        if st.tray_has_state && st.tray_frame != target {
                            if st.tray_frame < target {
                                st.tray_frame += 1;
                            } else {
                                st.tray_frame -= 1;
                            }
                            tray_push_stateless(&st);
                        }
                        if st.opening
                            && st.handle.is_none()
                            && st
                                .opening_since
                                .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
                        {
                            debug_log("stuck window-open flag cleared by watchdog".into());
                            st.opening = false;
                            st.opening_since = None;
                        }
                    }
                    // Map pulse animation now runs via
                    // Window::request_animation_frame in render.
                })
                .detach();
            }

            // Initial window (skipped when starting minimized into the tray
            // on Wayland/layer-shell: the tray click creates it on demand).
            let layer_start_hidden = on_wayland && start_minimized;
            if !layer_start_hidden {
                open_main_window(cx);
            }
        });
}
