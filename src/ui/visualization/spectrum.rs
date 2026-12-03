use std::cell::Cell;

use iced::mouse;
use iced::widget::canvas::{self, Cache, Canvas, Frame, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, alignment};

use crate::dsp::analyzer::SPECTRUM_CENTERS;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::RADIUS_MD;
use crate::ui::theme::typography::{MONO, TEXT_XS};

pub fn spectrum_view<'a, Message: 'a>(
    bands: &'a [f32; 10],
    power_on: bool,
    highlight_freq: Option<f32>,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    Canvas::new(SpectrumProgram {
        bands,
        power_on,
        highlight_freq,
        tokens,
    })
    .width(Length::Fill)
    .height(Length::Fixed(104.0))
    .into()
}

struct SpectrumProgram<'a> {
    bands: &'a [f32; 10],
    power_on: bool,
    highlight_freq: Option<f32>,
    tokens: ThemeTokens,
}

#[derive(Default)]
struct SpectrumState {
    bg_cache: Cache,
    last_key: Cell<Option<(bool, bool)>>,
}

impl<'a, Message> canvas::Program<Message> for SpectrumProgram<'a> {
    type State = SpectrumState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let key = (self.tokens.is_dark, self.power_on);
        if state.last_key.get() != Some(key) {
            state.bg_cache.clear();
            state.last_key.set(Some(key));
        }
        let t = self.tokens;
        let pad_x = 16.0;
        let pad_y = 12.0;
        let inner_w = (bounds.width - pad_x * 2.0).max(100.0);
        let inner_h = (bounds.height - pad_y * 2.0 - 14.0).max(20.0);
        let center_y = pad_y + inner_h * 0.5;
        let total_bars = 100usize;
        let pitch = inner_w / total_bars as f32;
        let bar_w = (pitch * 0.50).clamp(2.5, 5.0);

        let bg_geom = state.bg_cache.draw(renderer, bounds.size(), |frame| {
            let bg = Path::rounded_rectangle(Point::ORIGIN, bounds.size(), RADIUS_MD.into());
            frame.fill(&bg, t.bg_surface);
            frame.stroke(
                &bg,
                Stroke::default()
                    .with_color(t.border_subtle)
                    .with_width(1.0),
            );

            for i in 1..10 {
                let gx = pad_x + (i as f32 / 10.0) * inner_w;
                frame.stroke(
                    &Path::line(Point::new(gx, pad_y), Point::new(gx, pad_y + inner_h)),
                    Stroke::default().with_color(t.graph_grid).with_width(1.0),
                );
            }

            frame.stroke(
                &Path::line(
                    Point::new(pad_x, center_y),
                    Point::new(pad_x + inner_w, center_y),
                ),
                Stroke::default().with_color(t.graph_grid).with_width(1.0),
            );

            const LABELS: [&str; 10] = [
                "32", "63", "125", "250", "500", "1k", "2k", "4k", "8k", "16k",
            ];
            for (i, &lbl) in LABELS.iter().enumerate() {
                let cx = pad_x + (i as f32 + 0.5) * (inner_w / 10.0);
                frame.fill_text(canvas::Text {
                    content: lbl.to_string(),
                    position: Point::new(cx, bounds.height - 9.0),
                    color: t.text_muted,
                    size: TEXT_XS.into(),
                    font: MONO,
                    align_x: iced::widget::text::Alignment::Center,
                    align_y: alignment::Vertical::Center,
                    ..Default::default()
                });
            }

            if !self.power_on {
                let half_h = (inner_h * 0.46) * 0.04;
                let top_y = center_y - half_h;
                let total_h = (half_h * 2.0).max(2.0);
                for bar_idx in 0..total_bars {
                    let x = pad_x + bar_idx as f32 * pitch + (pitch - bar_w) * 0.5;
                    frame.fill_rectangle(
                        Point::new(x, top_y),
                        Size::new(bar_w, total_h),
                        t.graph_inactive,
                    );
                }
            }
        });

        if !self.power_on {
            return vec![bg_geom];
        }

        let mut frame = Frame::new(renderer, bounds.size());

        if let Some(hf) = self.highlight_freq {
            let mut best_idx = 0usize;
            let mut best_dist = f32::MAX;
            for (i, &c) in SPECTRUM_CENTERS.iter().enumerate() {
                let d = (c.ln() - hf.max(20.0).ln()).abs();
                if d < best_dist {
                    best_dist = d;
                    best_idx = i;
                }
            }
            let band_w = inner_w / 10.0;
            let hx = pad_x + best_idx as f32 * band_w;
            let hrect = Path::rounded_rectangle(
                Point::new(hx, pad_y),
                Size::new(band_w, inner_h),
                4.0.into(),
            );
            frame.fill(&hrect, t.accent_soft);
        }

        for bar_idx in 0..total_bars {
            let band_pos = (bar_idx as f32 + 0.5) / 10.0 - 0.5;
            let i0 = band_pos.floor().clamp(0.0, 9.0) as usize;
            let i1 = (i0 + 1).min(9);
            let frac = (band_pos - i0 as f32).clamp(0.0, 1.0);
            let raw_lvl = self.bands[i0] * (1.0 - frac) + self.bands[i1] * frac;

            let local = ((bar_idx % 10) as f32 - 4.5) / 5.0;
            let cluster_shape = 1.0 - 0.14 * local * local;
            let level = (raw_lvl * cluster_shape).clamp(0.04, 1.0);

            let x = pad_x + bar_idx as f32 * pitch + (pitch - bar_w) * 0.5;
            let half_h = (inner_h * 0.46) * level;
            let top_y = center_y - half_h;
            let total_h = (half_h * 2.0).max(2.0);

            let color = lerp_color(t.graph_low, t.graph_high, level);
            frame.fill_rectangle(Point::new(x, top_y), Size::new(bar_w, total_h), color);
        }

        vec![bg_geom, frame.into_geometry()]
    }
}

fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: a.r + (b.r - a.r) * t,
        g: a.g + (b.g - a.g) * t,
        b: a.b + (b.b - a.b) * t,
        a: a.a + (b.a - a.a) * t,
    }
}
