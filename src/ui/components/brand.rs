use iced::font::{Font, Weight};
use iced::mouse;
use iced::widget::canvas::{self, Canvas, Geometry, Path, Stroke};
use iced::widget::{row, text};
use iced::{Alignment, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::MD;

pub fn brand_mark<'a, Message: 'a>(
    power_on: bool,
    icon_only: bool,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let icon_px = 30.0;
    let font_sz = 18.0;

    let icon: Element<'a, Message> = Canvas::new(BrandIconProgram { power_on, tokens })
        .width(Length::Fixed(icon_px))
        .height(Length::Fixed(icon_px))
        .into();

    if icon_only {
        return icon;
    }

    let rust_font = Font {
        weight: Weight::Medium,
        ..Font::DEFAULT
    };
    let fx_font = Font {
        weight: Weight::Semibold,
        ..Font::DEFAULT
    };

    let wordmark = row![
        text("Rust")
            .size(font_sz)
            .font(rust_font)
            .color(tokens.text_primary),
        text("Fx").size(font_sz).font(fx_font).color(if power_on {
            tokens.accent
        } else {
            tokens.text_muted
        }),
    ]
    .spacing(0)
    .align_y(Alignment::Center);

    row![icon, wordmark]
        .spacing(MD)
        .align_y(Alignment::Center)
        .into()
}

use std::cell::Cell;

struct BrandIconProgram {
    power_on: bool,
    tokens: ThemeTokens,
}

#[derive(Default)]
struct BrandIconState {
    cache: canvas::Cache,
    last_key: Cell<Option<(bool, bool)>>,
}

impl<Message> canvas::Program<Message> for BrandIconProgram {
    type State = BrandIconState;

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let key = (self.power_on, self.tokens.is_dark);
        if state.last_key.get() != Some(key) {
            state.cache.clear();
            state.last_key.set(Some(key));
        }
        let geom = state.cache.draw(renderer, bounds.size(), |frame| {
            let t = self.tokens;
            let s = bounds.width.min(bounds.height);
            let radius = s * 0.25;

            let badge = Path::rounded_rectangle(
                Point::new(0.5, 0.5),
                Size::new(s - 1.0, s - 1.0),
                radius.into(),
            );
            frame.fill(&badge, t.bg_surface_elevated);
            frame.stroke(
                &badge,
                Stroke::default()
                    .with_color(t.border_subtle)
                    .with_width(1.0),
            );

            let heights: [f32; 5] = [0.26, 0.54, 0.72, 0.46, 0.30];
            let bar_w = (s * 0.088).max(2.0);
            let gap = (s * 0.062).max(1.5);
            let total_w = 5.0 * bar_w + 4.0 * gap;
            let start_x = (s - total_w) * 0.5;
            let cy = s * 0.5;

            for (i, &hf) in heights.iter().enumerate() {
                let x = start_x + i as f32 * (bar_w + gap);
                let h = s * hf;
                let bar = Path::rounded_rectangle(
                    Point::new(x, cy - h * 0.5),
                    Size::new(bar_w, h),
                    (bar_w * 0.5).into(),
                );
                if !self.power_on {
                    frame.fill(&bar, t.text_muted);
                } else if i == 0 || i == 4 {
                    frame.fill(&bar, t.text_primary);
                } else {
                    frame.fill(&bar, t.accent);
                }
            }
        });

        vec![geom]
    }
}
