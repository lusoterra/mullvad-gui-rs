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

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Global, KeyBinding, Pixels, Point, QuitMode,
    TitlebarOptions, WeakEntity, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions, actions,
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    point, px, size,
};
use gpui_platform::application;

use crate::daemon::{CmdTx, DaemonCmd};
use crate::tray::TrayAction;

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
    /// (top_anchored, margin_right_px, margin_edge_px).
    placement: Option<(bool, f32, f32)>,
    /// Raw tray activation point (global coords from ksni), used to place
    /// the normal-window fallback next to the tray icon.
    tray_point: Option<(i32, i32)>,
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

/// Display containing (`x`, `y`), or the first display (same fallback the
/// layer-shell placement uses).
pub fn display_for_point(cx: &App, x: i32, y: i32) -> Option<Arc<dyn gpui::PlatformDisplay>> {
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
        .cloned()
        .or_else(|| displays.first().cloned())
}

/// Window origin for the normal-window fallback: centered horizontally on
/// the tray point, just above a bottom panel (below a top panel), clamped
/// fully inside the display so the window can never overflow an edge.
pub fn fallback_origin(cx: &App, tray_point: Option<(i32, i32)>) -> Option<Point<Pixels>> {
    let (x, y) = tray_point?;
    let disp = display_for_point(cx, x, y)?;
    let b = disp.bounds();
    let win_w = f32::from(px(theme::WINDOW_W));
    let win_h = f32::from(px(theme::WINDOW_H));
    let (dw, dh) = (f32::from(b.size.width), f32::from(b.size.height));
    let local_x = x as f32 - f32::from(b.left());
    let local_y = y as f32 - f32::from(b.top());
    let ox = (local_x - win_w / 2.0).clamp(0.0, (dw - win_w).max(0.0));
    let oy = if local_y < dh / 2.0 {
        (local_y + 30.0).clamp(0.0, (dh - win_h).max(0.0))
    } else {
        (local_y - win_h - 30.0).clamp(0.0, (dh - win_h).max(0.0))
    };
    Some(point(
        b.left() + px(ox),
        b.top() + px(oy),
    ))
}

/// Compute layer-shell placement that centers the window horizontally on
/// the tray icon at (`x`, `y`) (global screen coords from ksni), on the
/// display containing that point (falling back to the first display).
pub fn placement_for_point(cx: &App, x: i32, y: i32) -> (bool, f32, f32) {
    let disp = display_for_point(cx, x, y);
    let Some(disp) = disp else {
        return (false, 8.0, 44.0);
    };
    let b = disp.bounds();
    let (dw, dh) = (f32::from(b.size.width), f32::from(b.size.height));
    let local_x = x as f32 - f32::from(b.left());
    let local_y = y as f32 - f32::from(b.top());
    let top_anchored = local_y < dh / 2.0;
    let win_w = f32::from(gpui::px(theme::WINDOW_W));
    let margin_right = (dw - local_x - win_w / 2.0).clamp(0.0, (dw - win_w).max(0.0));
    let margin_edge = if top_anchored {
        (local_y + 26.0).clamp(8.0, 200.0)
    } else {
        (dh - local_y + 26.0).clamp(8.0, 200.0)
    };
    debug_log(format!(
        "tray placement point=({x},{y}) display={dw}x{dh}@{},{:?} local=({local_x:.0},{local_y:.0}) top={top_anchored} margin_right={margin_right:.0} margin_edge={margin_edge:.0}",
        f32::from(b.left()),
        f32::from(b.top())
    ));
    (top_anchored, margin_right, margin_edge)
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
        let _ = h.update(cx, |_, window, _| {
            window.activate_window();
        });
        cx.activate(true);
    } else if !opening {
        open_main_window(cx);
    }
}

/// Hide the main window: minimize a normal window, or destroy a layer-shell
/// surface (GPUI cannot hide layer-shell surfaces any other way).
pub fn hide_main_window(cx: &mut App) {
    let (handle, layer) = {
        let g = cx.global::<WindowGlobal>();
        let st = g.0.lock().unwrap();
        (st.handle, st.layer_shell)
    };
    if let Some(h) = handle {
        if layer {
            let _ = h.update(cx, |_, window, _| {
                window.remove_window();
            });
            let g = cx.global::<WindowGlobal>();
            let mut st = g.0.lock().unwrap();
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
    let (state_arc, layer, cmd_tx, tray_tx, gui, start_minimized, placement, tray_point) = {
        let g = cx.global::<WindowGlobal>();
        let mut st = g.0.lock().unwrap();
        if st.opening || st.handle.is_some() {
            return;
        }
        st.opening = true;
        (
            g.0.clone(),
            st.layer_shell,
            st.cmd_tx.clone(),
            st.tray_tx.clone(),
            st.gui.clone(),
            st.start_minimized,
            st.placement,
            st.tray_point,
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
                    Some((true, _, _)) => Anchor::TOP | Anchor::RIGHT,
                    _ => Anchor::BOTTOM | Anchor::RIGHT,
                },
                exclusive_zone: None,
                margin: Some(match placement {
                    Some((true, right, edge)) => (px(edge), px(right), px(0.), px(0.)),
                    Some((false, right, edge)) => (px(0.), px(right), px(edge), px(0.)),
                    None => (px(0.), px(8.), px(44.), px(0.)),
                }),
                keyboard_interactivity: KeyboardInteractivity::OnDemand,
                ..Default::default()
            }),
            ..Default::default()
        }
    } else {
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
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
        {
            let mut st = state_for_builder.lock().unwrap();
            st.view = Some(view.downgrade());
        }
        if !layer {
            // Close-to-tray (normal windows): closing minimizes instead of
            // quitting, unless we are really quitting.
            let weak_close = view.downgrade();
            window.on_window_should_close(cx, move |window, cx| {
                let quitting = weak_close
                    .update(cx, |this, _| this.quitting)
                    .unwrap_or(false);
                if quitting {
                    return true;
                }
                window.minimize_window();
                let _ = weak_close.update(cx, |this, cx| {
                    this.window_visible = false;
                    cx.notify();
                });
                false
            });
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
                let (cmd_tx, layer) = {
                    let mut st = state_for_result.lock().unwrap();
                    st.opening = false;
                    st.handle = Some(handle);
                    (st.cmd_tx.clone(), st.layer_shell)
                };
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
                cmd_tx: cmd_tx.clone(),
                tray_tx: Some(tray_state_tx.clone()),
                gui: gui.clone(),
                start_minimized,
                placement: None,
                tray_point: None,
            };
            let state_arc = Arc::new(Mutex::new(state));
            cx.set_global(WindowGlobal(state_arc.clone()));

            // --- Long-lived loops (survive window recreation) ---

            // Daemon events -> UI
            {
                let state_ev = state_arc.clone();
                cx.spawn(async move |_cx| {
                    while let Some(ev) = event_rx.recv().await {
                        if let Some(weak) = current_view(&state_ev) {
                            if weak
                                .update(_cx, |this, cx| this.apply_ui_event(ev, cx))
                                .is_err()
                            {
                                clear_dead_view(&state_ev, &weak);
                            }
                        }
                        // No live view: events are dropped; a fresh window
                        // re-syncs via RefreshSnapshot on creation.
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
                                    _cx.update(|app| app.quit());
                                }
                                TrayAction::Quit => {
                                    let _ = cmd_tx.send(DaemonCmd::Disconnect);
                                    _cx.update(|app| app.quit());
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

            // Pulse / tray-animation ticker (tray lock frames while connecting)
            {
                let state_tick = state_arc.clone();
                cx.spawn(async move |_cx| loop {
                    _cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    if let Some(weak) = current_view(&state_tick)
                        && weak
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
