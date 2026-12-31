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
            icon: TrayIconState::Unsecured,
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
}

type ActionTx = mpsc::UnboundedSender<TrayAction>;
type StateRx = mpsc::UnboundedReceiver<TrayState>;

struct MullvadTray {
    state: TrayState,
    tx: ActionTx,
    /// Pre-decoded ARGB icon pixmaps keyed by (state, frame, monochrome).
    icons: Arc<IconSet>,
}

struct IconSet {
    normal: Vec<Vec<ksni::Icon>>,   // unsecured placeholder / secured lock-1
    securing: Vec<Vec<ksni::Icon>>, // frames 1..10
    secured: Vec<Vec<ksni::Icon>>,
    notification: Vec<Vec<ksni::Icon>>,
    white: Vec<ksni::Icon>,
    placeholder_mono: Vec<ksni::Icon>,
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

fn load_set(names: &[&str]) -> Vec<Vec<ksni::Icon>> {
    names
        .iter()
        .filter_map(|name| {
            let bytes = MENUBAR_DIR.with(|dir| std::fs::read(dir.join(name)).ok());
            decode_png(&bytes?).map(|icon| vec![icon])
        })
        .collect()
}

thread_local! {
    static MENUBAR_DIR: std::path::PathBuf = {
        // The menubar PNGs are embedded via include_bytes in `icon_bytes`
        // below; this thread-local exists only to keep `load_set` simple in
        // dev builds where we read from disk. It is replaced by embedded
        // bytes in `IconSet::load`.
        std::path::PathBuf::from("assets/images/menubar-linux")
    };
}

const LOCK_FRAMES: [&str; 10] = [
    "lock-1.png",
    "lock-2.png",
    "lock-3.png",
    "lock-4.png",
    "lock-5.png",
    "lock-6.png",
    "lock-7.png",
    "lock-8.png",
    "lock-9.png",
    "lock-10.png",
];

macro_rules! png {
    ($name:literal) => {
        include_bytes!(concat!("../assets/images/menubar-linux/", $name))
    };
}

fn embedded_icon(name: &str) -> Option<Vec<ksni::Icon>> {
    let bytes: &[u8] = match name {
        "lock-1.png" => png!("lock-1.png"),
        "lock-2.png" => png!("lock-2.png"),
        "lock-3.png" => png!("lock-3.png"),
        "lock-4.png" => png!("lock-4.png"),
        "lock-5.png" => png!("lock-5.png"),
        "lock-6.png" => png!("lock-6.png"),
        "lock-7.png" => png!("lock-7.png"),
        "lock-8.png" => png!("lock-8.png"),
        "lock-9.png" => png!("lock-9.png"),
        "lock-10.png" => png!("lock-10.png"),
        "lock-1_notification.png" => png!("lock-1_notification.png"),
        "lock-1_white.png" => png!("lock-1_white.png"),
        "lock-1_white_notification.png" => png!("lock-1_white_notification.png"),
        "lock-placeholder.png" => png!("lock-placeholder.png"),
        _ => return None,
    };
    decode_png(bytes).map(|i| vec![i])
}

impl IconSet {
    fn load() -> Self {
        let frames: Vec<Vec<ksni::Icon>> = LOCK_FRAMES
            .iter()
            .filter_map(|n| embedded_icon(n))
            .collect();
        let placeholder = embedded_icon("lock-placeholder.png").unwrap_or_default();
        let notification = embedded_icon("lock-1_notification.png").unwrap_or_default();
        let white = embedded_icon("lock-1_white.png").unwrap_or_default();
        let white_notification = embedded_icon("lock-1_white_notification.png").unwrap_or_default();
        Self {
            normal: vec![placeholder.clone()],
            securing: frames.clone(),
            secured: vec![frames.last().cloned().unwrap_or_default()],
            notification: vec![if white_notification.is_empty() {
                notification.clone()
            } else {
                white_notification
            }],
            white: if white.is_empty() {
                frames.last().cloned().unwrap_or_default()
            } else {
                white
            },
            placeholder_mono: placeholder,
        }
    }

    fn current(&self, state: &TrayState) -> Vec<ksni::Icon> {
        // Monochromatic tray icons (user-interface setting): use the white
        // lock variant for the static states.
        if state.monochrome
            && matches!(
                state.icon,
                TrayIconState::Unsecured | TrayIconState::Secured
            )
            && !self.white.is_empty()
        {
            return self.white.clone();
        }
        let set = match state.icon {
            TrayIconState::Unsecured => &self.normal,
            TrayIconState::Securing => &self.securing,
            TrayIconState::Secured => &self.secured,
            TrayIconState::Notification => &self.notification,
        };
        if set.is_empty() {
            return self.placeholder_mono.clone();
        }
        let idx = if state.icon == TrayIconState::Securing {
            (state.frame as usize) % set.len()
        } else {
            0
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

#[allow(dead_code)]
fn _unused(_: StateRx) {
    let _ = load_set(&LOCK_FRAMES);
}
