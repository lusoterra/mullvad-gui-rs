//! System tray (StatusNotifierItem via `ksni`, Linux only).
//!
//! Runs on its own tokio runtime thread, like the daemon bridge. Tray clicks
//! and menu actions arrive as `TrayAction`s on a tokio channel that the GPUI
//! side polls; the UI pushes `TrayState` updates (icon frame, tooltip, menu
//! enablement) the other way.

use std::sync::Arc;

use ksni::TrayMethods as _;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayIconState {
    Unsecured,
    Securing,
    Secured,
    Notification,
    /// Startup placeholder shown until the first daemon tunnel state
    /// arrives (never flashes red-unsecured before detection).
    Placeholder,
}

#[derive(Debug, Clone)]
pub struct TrayState {
    pub icon: TrayIconState,
    /// Animation frame 0..=9 for the securing lock sequence.
    pub frame: u8,
    pub tooltip: String,
    pub connected: bool,
    pub connecting: bool,
    pub disconnected: bool,
    pub monochrome: bool,
}

impl Default for TrayState {
    fn default() -> Self {
        Self {
            icon: TrayIconState::Placeholder,
            frame: 0,
            tooltip: "Mullvad VPN".into(),
            connected: false,
            connecting: false,
            disconnected: true,
            monochrome: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum TrayAction {
    /// Left-click on the tray icon, with screen coordinates as a hint for
    /// window placement, plus the XDG activation token (Wayland).
    #[allow(dead_code)]
    Activate {
        x: i32,
        y: i32,
        token: Option<String>,
    },
    Connect,
    Disconnect,
    Reconnect,
    Quit,
    /// Quit the GUI only, leaving the tunnel connected (daemon keeps running).
    QuitGui,
}

type ActionTx = mpsc::UnboundedSender<TrayAction>;

struct MullvadTray {
    state: TrayState,
    tx: ActionTx,
    /// Pre-decoded ARGB icon pixmaps keyed by (state, frame, monochrome).
    icons: Arc<IconSet>,
}

struct IconSet {
    /// Four frame sets indexed by (monochromatic, notification):
    /// [color, white, color_notification, white_notification], each with
    /// 10 frames lock-1..lock-10 (upstream `tray-icon-controller.ts`).
    sets: [Vec<Vec<ksni::Icon>>; 4],
    placeholder: Vec<ksni::Icon>,
}

fn decode_png(bytes: &[u8]) -> Option<ksni::Icon> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as i32, rgba.height() as i32);
    let mut data: Vec<u8> = Vec::with_capacity((w * h * 4) as usize);
    for p in rgba.pixels() {
        data.extend_from_slice(&[p[3], p[0], p[1], p[2]]);
    }
    Some(ksni::Icon {
        width: w,
        height: h,
        data,
    })
}

macro_rules! png {
    ($name:literal) => {
        include_bytes!(concat!("../assets/images/menubar-linux/", $name))
    };
}

fn embedded_icon(name: &str) -> Option<ksni::Icon> {
    let bytes: &[u8] = match name {
        "lock-1.png" => png!("lock-1.png"),
        "lock-10.png" => png!("lock-10.png"),
        "lock-10_notification.png" => png!("lock-10_notification.png"),
        "lock-10_white.png" => png!("lock-10_white.png"),
        "lock-10_white_notification.png" => png!("lock-10_white_notification.png"),
        "lock-1_notification.png" => png!("lock-1_notification.png"),
        "lock-1_white.png" => png!("lock-1_white.png"),
        "lock-1_white_notification.png" => png!("lock-1_white_notification.png"),
        "lock-2.png" => png!("lock-2.png"),
        "lock-2_notification.png" => png!("lock-2_notification.png"),
        "lock-2_white.png" => png!("lock-2_white.png"),
        "lock-2_white_notification.png" => png!("lock-2_white_notification.png"),
        "lock-3.png" => png!("lock-3.png"),
        "lock-3_notification.png" => png!("lock-3_notification.png"),
        "lock-3_white.png" => png!("lock-3_white.png"),
        "lock-3_white_notification.png" => png!("lock-3_white_notification.png"),
        "lock-4.png" => png!("lock-4.png"),
        "lock-4_notification.png" => png!("lock-4_notification.png"),
        "lock-4_white.png" => png!("lock-4_white.png"),
        "lock-4_white_notification.png" => png!("lock-4_white_notification.png"),
        "lock-5.png" => png!("lock-5.png"),
        "lock-5_notification.png" => png!("lock-5_notification.png"),
        "lock-5_white.png" => png!("lock-5_white.png"),
        "lock-5_white_notification.png" => png!("lock-5_white_notification.png"),
        "lock-6.png" => png!("lock-6.png"),
        "lock-6_notification.png" => png!("lock-6_notification.png"),
        "lock-6_white.png" => png!("lock-6_white.png"),
        "lock-6_white_notification.png" => png!("lock-6_white_notification.png"),
        "lock-7.png" => png!("lock-7.png"),
        "lock-7_notification.png" => png!("lock-7_notification.png"),
        "lock-7_white.png" => png!("lock-7_white.png"),
        "lock-7_white_notification.png" => png!("lock-7_white_notification.png"),
        "lock-8.png" => png!("lock-8.png"),
        "lock-8_notification.png" => png!("lock-8_notification.png"),
        "lock-8_white.png" => png!("lock-8_white.png"),
        "lock-8_white_notification.png" => png!("lock-8_white_notification.png"),
        "lock-9.png" => png!("lock-9.png"),
        "lock-9_notification.png" => png!("lock-9_notification.png"),
        "lock-9_white.png" => png!("lock-9_white.png"),
        "lock-9_white_notification.png" => png!("lock-9_white_notification.png"),
        "lock-placeholder.png" => png!("lock-placeholder.png"),
        _ => return None,
    };
    decode_png(bytes)
}

impl IconSet {
    fn load() -> Self {
        let suffixes = ["", "_white", "_notification", "_white_notification"];
        let mut sets: [Vec<Vec<ksni::Icon>>; 4] = Default::default();
        for (i, suffix) in suffixes.iter().enumerate() {
            sets[i] = (1..=10)
                .filter_map(|n| embedded_icon(&format!("lock-{n}{suffix}.png")))
                .map(|icon| vec![icon])
                .collect();
        }
        Self {
            sets,
            placeholder: embedded_icon("lock-placeholder.png")
                .map(|i| vec![i])
                .unwrap_or_default(),
        }
    }

    fn current(&self, state: &TrayState) -> Vec<ksni::Icon> {
        // Upstream frame targets (tray-icon-controller.ts):
        // unsecured -> frame 0 (lock-1), securing -> animate to frame 9
        // (lock-10), secured -> frame 8 (lock-9).
        let notification = state.icon == TrayIconState::Notification;
        let set_idx = (state.monochrome as usize) + 2 * (notification as usize);
        let set = &self.sets[set_idx];
        if set.is_empty() {
            return self.placeholder.clone();
        }
        let idx = match state.icon {
            TrayIconState::Placeholder => return self.placeholder.clone(),
            TrayIconState::Unsecured => 0,
            // Securing walks 0..9 through the lock animation; Secured
            // holds the frame the walk reached (lock-9 = index 8,
            // lock-10 = index 9 is the secured-with-red-dot end frame
            // shown while still securing). Notification = lock-9.
            TrayIconState::Securing | TrayIconState::Secured => {
                (state.frame.min(9)) as usize
            }
            TrayIconState::Notification => 8,
        };
        set[idx.min(set.len() - 1)].clone()
    }
}

impl ksni::Tray for MullvadTray {
    fn id(&self) -> String {
        "mullvad-gui-rs".into()
    }

    fn title(&self) -> String {
        self.state.tooltip.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons.current(&self.state)
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let tx = self.tx.clone();
        let mut items = vec![
            StandardItem {
                label: "Open Mullvad VPN".into(),
                activate: {
                    let tx = tx.clone();
                    Box::new(move |_this: &mut Self, _| {
                        let _ = tx.send(TrayAction::Activate {
                            x: 0,
                            y: 0,
                            token: None,
                        });
                    })
                },
                ..Default::default()
            }
            .into(),
        ];

        if self.state.disconnected {
            let tx = tx.clone();
            items.push(
                StandardItem {
                    label: "Connect".into(),
                    activate: Box::new(move |_this: &mut Self, _| {
                        let _ = tx.send(TrayAction::Connect);
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if self.state.connected || self.state.connecting {
            let tx = tx.clone();
            items.push(
                StandardItem {
                    label: "Reconnect".into(),
                    activate: Box::new(move |_this: &mut Self, _| {
                        let _ = tx.send(TrayAction::Reconnect);
                    }),
                    ..Default::default()
                }
                .into(),
            );
            let tx = self.tx.clone();
            items.push(
                StandardItem {
                    label: "Disconnect".into(),
                    activate: Box::new(move |_this: &mut Self, _| {
                        let _ = tx.send(TrayAction::Disconnect);
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }

        {
            let tx = self.tx.clone();
            items.push(
                StandardItem {
                    label: "Quit GUI only".into(),
                    activate: Box::new(move |_this: &mut Self, _| {
                        let _ = tx.send(TrayAction::QuitGui);
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        items.push(ksni::menu::MenuItem::Separator);
        items.push(
            StandardItem {
                label: "Disconnect & quit".into(),
                activate: Box::new(move |_this: &mut Self, _| {
                    let _ = tx.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        );
        items
    }

    fn activate(&mut self, x: i32, y: i32, xdg_token: Option<String>) {
        let _ = self.tx.send(TrayAction::Activate {
            x,
            y,
            token: xdg_token,
        });
    }
}

/// Spawn the tray thread. Returns (state sender for the UI, action receiver).
pub fn spawn_tray() -> (
    mpsc::UnboundedSender<TrayState>,
    mpsc::UnboundedReceiver<TrayAction>,
) {
    let (state_tx, mut state_rx) = mpsc::unbounded_channel::<TrayState>();
    let (action_tx, action_rx) = mpsc::unbounded_channel::<TrayAction>();
    std::thread::Builder::new()
        .name("mullvad-tray".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("tray runtime");
            runtime.block_on(async move {
                let tray = MullvadTray {
                    state: TrayState::default(),
                    tx: action_tx,
                    icons: Arc::new(IconSet::load()),
                };
                let handle = match tray.spawn().await {
                    Ok(h) => h,
                    Err(e) => {
                        eprintln!("mullvad-gui-rs: systray unavailable: {e}");
                        // No tray host (e.g. no StatusNotifier watcher):
                        // drain state updates forever so the UI doesn't block.
                        while state_rx.recv().await.is_some() {}
                        return;
                    }
                };
                while let Some(state) = state_rx.recv().await {
                    handle
                        .update(|tray: &mut MullvadTray| tray.state = state)
                        .await;
                }
                handle.shutdown().await;
            });
        })
        .expect("spawn tray thread");
    (state_tx, action_rx)
}
