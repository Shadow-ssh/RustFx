pub mod colors;
pub mod spacing;
pub mod styles;
pub mod typography;

use iced::{Theme, window};

use crate::presets::ThemeMode;
pub use colors::ThemeTokens;

pub fn resolve_tokens(mode: ThemeMode, system_mode: iced::theme::Mode) -> ThemeTokens {
    let use_dark = match mode {
        ThemeMode::Dark => true,
        ThemeMode::Light => false,
        ThemeMode::System => !matches!(system_mode, iced::theme::Mode::Light),
    };
    if use_dark {
        ThemeTokens::dark_violet()
    } else {
        ThemeTokens::light_violet()
    }
}

pub fn to_iced_theme(t: ThemeTokens) -> Theme {
    let name = if t.is_dark {
        "RustFx Violet Dark"
    } else {
        "RustFx Violet Light"
    };
    Theme::custom(
        name.to_string(),
        iced::theme::Palette {
            background: t.bg_app,
            text: t.text_primary,
            primary: t.accent,
            success: t.success,
            warning: t.warning,
            danger: t.error,
        },
    )
}

/// Generates a 64x64 RGBA window icon matching the Violet RustFX brand mark.
pub fn app_window_icon() -> Option<window::Icon> {
    let size: u32 = 64;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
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
            let bx = (px - cx).abs() - (s * 0.45 - 8.0);
            let by = (py - cy).abs() - (s * 0.45 - 8.0);
            let sdf = bx.max(0.0).hypot(by.max(0.0)) + bx.max(by).min(0.0) - 8.0;
            let bg_alpha = (1.0 - sdf.clamp(0.0, 1.0)).clamp(0.0, 1.0);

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
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }

    window::icon::from_rgba(rgba, size, size).ok()
}
