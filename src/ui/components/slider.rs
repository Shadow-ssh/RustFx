use iced::mouse;
use iced::widget::canvas::{self, Canvas, Event, Geometry, Path};
use iced::widget::{column, row, space, text};
use iced::{Alignment, Element, Length, Point, Rectangle, Renderer, Size, Theme};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::XS;
use crate::ui::theme::typography::{MONO, TEXT_SM};

#[allow(clippy::too_many_arguments)]
pub fn h_slider<'a, Message: Clone + 'a>(
    value: f32,
    min: f32,
    max: f32,
    center_zero: bool,
    disabled: bool,
    default_value: Option<f32>,
    wheel_step: Option<f32>,
    tokens: ThemeTokens,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    Canvas::new(HSliderProgram {
        value,
        min,
        max,
        center_zero,
        disabled,
        default_value,
        wheel_step,
        tokens,
        on_change: Box::new(on_change),
    })
    .width(Length::Fill)
    .height(Length::Fixed(20.0))
    .into()
}

#[allow(clippy::too_many_arguments)]
pub fn labeled_slider<'a, Message: Clone + 'a>(
    label: &'a str,
    val_text: String,
    value: f32,
    min: f32,
    max: f32,
    center_zero: bool,
    disabled: bool,
    default_value: Option<f32>,
    wheel_step: Option<f32>,
    tokens: ThemeTokens,
    on_change: impl Fn(f32) -> Message + 'a,
) -> Element<'a, Message> {
    column![
        row![
            text(label).size(TEXT_SM).color(tokens.text_secondary),
            space::horizontal(),
            text(val_text).size(TEXT_SM).font(MONO).color(if disabled {
                tokens.text_disabled
            } else {
                tokens.text_primary
            }),
        ]
        .align_y(Alignment::Center),
        h_slider(
            value,
            min,
            max,
            center_zero,
            disabled,
            default_value,
            wheel_step,
            tokens,
            on_change
        ),
    ]
    .spacing(XS)
    .into()
}

struct HSliderProgram<'a, Message> {
    value: f32,
    min: f32,
    max: f32,
    center_zero: bool,
    disabled: bool,
    default_value: Option<f32>,
    wheel_step: Option<f32>,
    tokens: ThemeTokens,
    on_change: Box<dyn Fn(f32) -> Message + 'a>,
}

type HSliderCacheKey = (u32, u32, u32, bool, bool, bool, bool, bool);

#[derive(Default)]
struct HSliderState {
    dragging: bool,
    hovered: bool,
    last_click: Option<std::time::Instant>,
    cache: canvas::Cache,
    last_key: std::cell::Cell<Option<HSliderCacheKey>>,
}

impl<'a, Message: Clone> canvas::Program<Message> for HSliderProgram<'a, Message> {
    type State = HSliderState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if self.disabled {
            state.dragging = false;
            return None;
        }
        let pad_x = 8.0;
        let track_w = (bounds.width - pad_x * 2.0).max(10.0);
        let value_from_x = |pos: Point| -> f32 {
            let norm = ((pos.x - pad_x) / track_w).clamp(0.0, 1.0);
            self.min + norm * (self.max - self.min)
        };

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let over = cursor.is_over(bounds);
                if state.dragging {
                    state.hovered = over;
                    if let Some(pos) = cursor.position_from(bounds.position()) {
                        let v = value_from_x(pos);
                        return Some(canvas::Action::publish((self.on_change)(v)).and_capture());
                    }
                }
                if state.hovered != over {
                    state.hovered = over;
                    return Some(canvas::Action::request_redraw());
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds) {
                    let now = std::time::Instant::now();
                    if let Some(def) = self.default_value
                        && let Some(prev) = state.last_click
                        && now.duration_since(prev).as_millis() < 320
                    {
                        state.last_click = None;
                        state.dragging = false;
                        return Some(
                            canvas::Action::publish((self.on_change)(
                                def.clamp(self.min, self.max),
                            ))
                            .and_capture(),
                        );
                    }
                    state.last_click = Some(now);
                    state.dragging = true;
                    let v = value_from_x(pos);
                    return Some(canvas::Action::publish((self.on_change)(v)).and_capture());
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.dragging {
                    state.dragging = false;
                    return Some(canvas::Action::request_redraw());
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) if cursor.is_over(bounds) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => *y / 24.0,
                };
                if dy.abs() < 1e-6 {
                    return None;
                }
                let step = self.wheel_step.unwrap_or((self.max - self.min) * 0.05);
                let dir = if dy > 0.0 { 1.0 } else { -1.0 };
                let next = (self.value + dir * step).clamp(self.min, self.max);
                return Some(canvas::Action::publish((self.on_change)(next)).and_capture());
            }
            _ => {}
        }
        None
    }

    fn mouse_interaction(
        &self,
        state: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.disabled {
            mouse::Interaction::default()
        } else if state.dragging {
            mouse::Interaction::Grabbing
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &Self::State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let key = (
            self.value.to_bits(),
            self.min.to_bits(),
            self.max.to_bits(),
            self.disabled,
            state.hovered,
            state.dragging,
            self.center_zero,
            self.tokens.is_dark,
        );
        if state.last_key.get() != Some(key) {
            state.cache.clear();
            state.last_key.set(Some(key));
        }

        let geom = state.cache.draw(renderer, bounds.size(), |frame| {
            let t = self.tokens;
            let pad_x = 8.0;
            let cy = bounds.height * 0.5;
            let track_w = (bounds.width - pad_x * 2.0).max(10.0);
            let norm = ((self.value - self.min) / (self.max - self.min).max(1e-5)).clamp(0.0, 1.0);
            let thumb_x = pad_x + norm * track_w;

            let bg_track = Path::rounded_rectangle(
                Point::new(pad_x, cy - 2.0),
                Size::new(track_w, 4.0),
                2.0.into(),
            );
            frame.fill(&bg_track, t.bg_surface_elevated);

            let active_c = if self.disabled {
                t.text_disabled
            } else if state.hovered || state.dragging {
                t.accent_hover
            } else {
                t.accent
            };

            let (fill_x, fill_w) = if self.center_zero {
                let zero_norm =
                    ((0.0 - self.min) / (self.max - self.min).max(1e-5)).clamp(0.0, 1.0);
                let zero_x = pad_x + zero_norm * track_w;
                (zero_x.min(thumb_x), (thumb_x - zero_x).abs())
            } else {
                (pad_x, thumb_x - pad_x)
            };

            if fill_w > 0.5 {
                let fill_rect = Path::rounded_rectangle(
                    Point::new(fill_x, cy - 2.0),
                    Size::new(fill_w, 4.0),
                    2.0.into(),
                );
                frame.fill(&fill_rect, active_c);
            }

            frame.fill(
                &Path::circle(Point::new(thumb_x, cy), 5.5),
                if self.disabled {
                    t.text_disabled
                } else {
                    t.text_primary
                },
            );
            frame.fill(&Path::circle(Point::new(thumb_x, cy), 2.5), active_c);
        });

        vec![geom]
    }
}
