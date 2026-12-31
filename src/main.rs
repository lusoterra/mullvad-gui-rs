//! mullvad-gui-rs - native Linux GUI for the Mullvad VPN daemon.
//!
//! A drop-in replacement for the Electron GUI: same daemon (gRPC management
//! interface), same per-user gui_settings.json, same icons/branding, but
//! rendered by GPUI directly on the GPU. No Electron, no webview, no Node.

mod app;
mod assets;
mod components;
mod daemon;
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
    AnyWindowHandle, App, AppContext, Bounds, Global, KeyBinding, QuitMode, TitlebarOptions,
    WeakEntity, WindowBounds, WindowOptions, actions, px, size,
};
use gpui_platform::application;

actions!(mullvad_app, [QuitApp]);

/// GPUI global holding the main window handle (for tray show/hide).
pub struct WindowGlobal(pub Mutex<Option<AnyWindowHandle>>);

impl Global for WindowGlobal {}

pub fn window_handle(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<WindowGlobal>()
        .and_then(|g| g.0.lock().ok().and_then(|m| *m))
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

    application()
        .with_assets(assets::Assets)
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            if let Err(e) = cx.text_system().add_fonts(assets::embedded_fonts()) {
                eprintln!("mullvad-gui-rs: failed to register fonts: {e}");
            }
            textinput::register_keys(cx);
            cx.bind_keys([KeyBinding::new("ctrl-q", QuitApp, None)]);

            let gui_clone = gui.clone();
            let cmd_tx_clone = cmd_tx.clone();
            let tray_tx_clone = tray_state_tx.clone();
            let view_slot: Arc<Mutex<Option<WeakEntity<app::MullvadApp>>>> =
                Arc::new(Mutex::new(None));
            let view_slot_clone = view_slot.clone();
            let bounds = Bounds::centered(None, size(px(theme::WINDOW_W), px(theme::WINDOW_H)), cx);
            let opening = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Mullvad VPN".into()),
                        ..Default::default()
                    }),
                    app_id: Some("mullvad-gui-rs".into()),
                    window_min_size: Some(size(px(320.), px(420.))),
                    ..Default::default()
                },
                move |window, cx| {
                    let view = cx.new(|cx| {
                        app::MullvadApp::new(cx, cmd_tx_clone, Some(tray_tx_clone), gui_clone)
                    });
                    *view_slot_clone.lock().unwrap() = Some(view.downgrade());
                    // Close-to-tray (Linux Electron behavior): closing the
                    // window minimizes it instead of quitting, unless we are
                    // really quitting.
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
                    view.update(cx, |this, _| this.push_tray_state());
                    view
                },
            );

            cx.spawn(async move |cx| {
                let window_handle: AnyWindowHandle = match opening.await {
                    Ok(h) => h.into(),
                    Err(e) => {
                        eprintln!("mullvad-gui-rs: failed to open window: {e}");
                        cx.update(|app| app.quit());
                        return;
                    }
                };
                cx.update(|app| {
                    app.set_global(WindowGlobal(Mutex::new(Some(window_handle))));
                });

                let weak = match view_slot.lock().unwrap().take() {
                    Some(w) => w,
                    None => return,
                };

                // Daemon events -> UI
                let weak_events = weak.clone();
                cx.spawn(async move |_cx| {
                    while let Some(ev) = event_rx.recv().await {
                        if weak_events
                            .update(_cx, |this, cx| this.apply_ui_event(ev, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();

                // Tray actions -> UI
                let weak_tray = weak.clone();
                cx.spawn(async move |_cx| {
                    while let Some(action) = tray_action_rx.recv().await {
                        if weak_tray
                            .update(_cx, |this, cx| this.handle_tray_action(action, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();

                // Second-instance activation -> show window
                let weak_wake = weak.clone();
                let mut wake_rx = wake_rx;
                cx.spawn(async move |_cx| {
                    while wake_rx.recv().await.is_some() {
                        if weak_wake
                            .update(_cx, |this, cx| this.show_window(cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();

                // Pulse / tray-animation ticker (map markers + connecting
                // lock frames). Cheap no-op when nothing animates.
                let weak_tick = weak.clone();
                cx.spawn(async move |_cx| {
                    loop {
                        _cx.background_executor()
                            .timer(Duration::from_millis(120))
                            .await;
                        let alive =
                            weak_tick
                                .update(_cx, |this, cx| {
                                    let animate_map = this.gui.animate_map;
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
                                    if animate_map
                                        && this.screen == app::Screen::Main
                                        && this.tunnel_state.as_ref().is_some_and(|s| {
                                            s.is_connected()
                                                || matches!(
                                            s,
                                            mullvad_types::states::TunnelState::Connecting { .. }
                                        )
                                        })
                                        && this.window_visible
                                    {
                                        cx.notify();
                                    }
                                })
                                .is_ok();
                        if !alive {
                            break;
                        }
                    }
                })
                .detach();
            })
            .detach();
        });
}
