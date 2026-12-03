use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use ksni::{Icon, MenuItem, Tray, TrayMethods};
use tokio::sync::mpsc as async_mpsc;

#[derive(Debug, Clone)]
pub enum TrayAction {
    ShowWindow,
    TogglePower,
    ToggleEqOn,
    SelectPreset(String),
    SelectOutput(Option<String>),
    Quit,
}

#[derive(Debug, Clone)]
pub struct TraySnapshot {
    pub power_on: bool,
    pub eq_on: bool,
    pub active_preset: String,
    pub presets: Vec<String>,
    pub active_output: Option<String>,
    pub outputs: Vec<(String, String)>,
}

impl Default for TraySnapshot {
    fn default() -> Self {
        Self {
            power_on: true,
            eq_on: true,
            active_preset: "General".into(),
            presets: vec!["General".into()],
            active_output: None,
            outputs: Vec::new(),
        }
    }
}

struct RustFxTray {
    state: Arc<Mutex<TraySnapshot>>,
    tx: mpsc::Sender<TrayAction>,
    icon: Vec<Icon>,
}

impl Tray for RustFxTray {
    fn id(&self) -> String {
        "rustfx".into()
    }

    fn title(&self) -> String {
        "RustFx".into()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icon.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        use ksni::menu::*;
        let snap = self.state.lock().map(|g| g.clone()).unwrap_or_default();

        let preset_items: Vec<MenuItem<Self>> = snap
            .presets
            .iter()
            .map(|name| {
                let preset_name = name.clone();
                let checked = snap.active_preset == *name;
                MenuItem::Checkmark(CheckmarkItem {
                    label: name.clone(),
                    checked,
                    activate: Box::new(move |this: &mut Self| {
                        let _ = this.tx.send(TrayAction::SelectPreset(preset_name.clone()));
                    }),
                    ..Default::default()
                })
            })
            .collect();

        let mut output_items: Vec<MenuItem<Self>> = Vec::with_capacity(snap.outputs.len() + 1);
        output_items.push(MenuItem::Checkmark(CheckmarkItem {
            label: "Auto (Physical Output)".into(),
            checked: snap.active_output.is_none(),
            activate: Box::new(|this: &mut Self| {
                let _ = this.tx.send(TrayAction::SelectOutput(None));
            }),
            ..Default::default()
        }));
        for (node_name, desc) in &snap.outputs {
            let target = node_name.clone();
            let checked = snap.active_output.as_deref() == Some(node_name.as_str());
            output_items.push(MenuItem::Checkmark(CheckmarkItem {
                label: desc.clone(),
                checked,
                activate: Box::new(move |this: &mut Self| {
                    let _ = this.tx.send(TrayAction::SelectOutput(Some(target.clone())));
                }),
                ..Default::default()
            }));
        }

        vec![
            MenuItem::Standard(StandardItem {
                label: "Open RustFx".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }),
            MenuItem::Checkmark(CheckmarkItem {
                label: "Processing Active".into(),
                checked: snap.power_on,
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::TogglePower);
                }),
                ..Default::default()
            }),
            MenuItem::Checkmark(CheckmarkItem {
                label: "Equalizer Active".into(),
                checked: snap.eq_on,
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ToggleEqOn);
                }),
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::SubMenu(SubMenu {
                label: format!("Preset: {}", snap.active_preset),
                submenu: preset_items,
                ..Default::default()
            }),
            MenuItem::SubMenu(SubMenu {
                label: "Output Device".into(),
                submenu: output_items,
                ..Default::default()
            }),
            MenuItem::Separator,
            MenuItem::Standard(StandardItem {
                label: "Quit RustFx".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::Quit);
                }),
                ..Default::default()
            }),
        ]
    }
}

pub struct TrayController {
    update_tx: async_mpsc::UnboundedSender<TraySnapshot>,
    rx: mpsc::Receiver<TrayAction>,
    active: Arc<AtomicBool>,
}

impl TrayController {
    pub fn start(initial: TraySnapshot) -> Self {
        let (tx, rx) = mpsc::channel();
        let (update_tx, mut update_rx) = async_mpsc::unbounded_channel::<TraySnapshot>();
        let state_bg = Arc::new(Mutex::new(initial));
        let active = Arc::new(AtomicBool::new(false));
        let active_bg = Arc::clone(&active);
        let icon = vec![render_tray_icon(32)];

        thread::Builder::new()
            .name("rustfx-tray".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                rt.block_on(async move {
                    let tray = RustFxTray {
                        state: state_bg.clone(),
                        tx,
                        icon,
                    };
                    if let Ok(handle) = tray.spawn().await {
                        active_bg.store(true, Ordering::Release);
                        while let Some(next_snap) = update_rx.recv().await {
                            if let Ok(mut guard) = state_bg.lock() {
                                *guard = next_snap;
                            }
                            handle.update(|_| {}).await;
                        }
                        active_bg.store(false, Ordering::Release);
                    }
                });
            })
            .ok();

        Self {
            update_tx,
            rx,
            active,
        }
    }

    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }

    pub fn update(&self, snapshot: TraySnapshot) {
        let _ = self.update_tx.send(snapshot);
    }

    pub fn try_recv(&self) -> Option<TrayAction> {
        self.rx.try_recv().ok()
    }
}

/// Renders a crisp ARGB32 5-bar Violet equalizer icon matching `assets/rustfx.svg`.
fn render_tray_icon(size: i32) -> Icon {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let bars = [
        (13.0 / 64.0, 27.0 / 64.0, 5.0 / 64.0, 10.0 / 64.0, false),
        (21.0 / 64.0, 19.0 / 64.0, 5.0 / 64.0, 26.0 / 64.0, true),
        (29.5 / 64.0, 13.0 / 64.0, 5.0 / 64.0, 38.0 / 64.0, true),
        (38.0 / 64.0, 21.0 / 64.0, 5.0 / 64.0, 22.0 / 64.0, true),
        (46.0 / 64.0, 25.0 / 64.0, 5.0 / 64.0, 14.0 / 64.0, false),
    ];

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            let bx = (px - cx).abs() - (s * 0.45 - 4.0);
            let by = (py - cy).abs() - (s * 0.45 - 4.0);
            let box_sdf = bx.max(0.0).hypot(by.max(0.0)) + bx.max(by).min(0.0) - 4.0;

            let bg_alpha = (1.0 - box_sdf.clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let mut r = 0x0Eu8;
            let mut g = 0x0Fu8;
            let mut b = 0x14u8;
            let mut a = (bg_alpha * 255.0) as u8;

            for &(bx0, by0, bw, bh, is_violet) in &bars {
                let x0 = bx0 * s;
                let y0 = by0 * s;
                let w = bw * s;
                let h = bh * s;
                let rad = w * 0.5;
                let b_cx = x0 + w * 0.5;
                let b_cy = y0 + h * 0.5;
                let dx = (px - b_cx).abs() - (w * 0.5 - rad);
                let dy = (py - b_cy).abs() - (h * 0.5 - rad);
                let bsdf = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - rad;
                if bsdf <= 0.0 {
                    if is_violet {
                        r = 0x9D;
                        g = 0x7F;
                        b = 0xEA;
                    } else {
                        r = 0xF3;
                        g = 0xF3;
                        b = 0xF7;
                    }
                    a = 255;
                }
            }

            let idx = ((y * size + x) * 4) as usize;
            data[idx] = a;
            data[idx + 1] = r;
            data[idx + 2] = g;
            data[idx + 3] = b;
        }
    }

    Icon {
        width: size,
        height: size,
        data,
    }
}
