use iced::mouse;
use iced::widget::canvas::{self, Canvas, Event, Geometry, Path, Stroke};
use iced::{Color, Element, Length, Point, Rectangle, Renderer, Size, Theme, alignment};

use crate::dsp::biquad::{
    EQ_GAIN_MAX, EQ_GAIN_MIN, default_frequencies_for_bands, eq_band_freq_range,
};
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::typography::{MONO, TEXT_XS};

#[derive(Debug, Clone)]
pub enum EqInteraction {
    SetGain { band: usize, gain_db: f32 },
    SetFreq { band: usize, freq_hz: f32 },
    HoverFreq(Option<f32>),
}

#[allow(clippy::too_many_arguments)]
pub fn equalizer_view<'a, Message: Clone + 'a>(
    band_freqs: &'a [f32],
    band_gains: &'a [f32],
    resp_db: &'a [f32],
    power_on: bool,
    eq_on: bool,
    tokens: ThemeTokens,
    on_change: impl Fn(EqInteraction) -> Message + 'a,
) -> Element<'a, Message> {
    Canvas::new(EqualizerProgram {
        band_freqs,
        band_gains,
        resp_db,
        power_on,
        eq_on,
        tokens,
        on_change: Box::new(on_change),
    })
    .width(Length::Fill)
    .height(Length::Fill)
    .into()
}

struct EqualizerProgram<'a, Message> {
    band_freqs: &'a [f32],
    band_gains: &'a [f32],
    resp_db: &'a [f32],
    power_on: bool,
    eq_on: bool,
    tokens: ThemeTokens,
    on_change: Box<dyn Fn(EqInteraction) -> Message + 'a>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ClickTarget {
    Gain(usize),
    Knob(usize),
}

#[derive(Default)]
struct EqCanvasState {
    drag_mode: Option<DragMode>,
    hover_band: Option<usize>,
    last_click: Option<(ClickTarget, std::time::Instant)>,
    cache: canvas::Cache,
    last_hash: std::cell::Cell<Option<u64>>,
}

#[derive(Clone, Copy)]
enum DragMode {
    Gain(usize),
    Knob {
        band: usize,
        start_y: f32,
        start_freq: f32,
    },
}

struct EqGeometry {
    count: usize,
    left_pad: f32,
    right_pad: f32,
    top_pad: f32,
    show_knobs: bool,
    slider_h: f32,
    slider_bot: f32,
    zero_y: f32,
    plot_w: f32,
    col_w: f32,
}

impl EqGeometry {
    fn from_bounds(bounds: Rectangle, count: usize) -> Self {
        let count = count.max(1);
        let left_pad = 36.0;
        let right_pad = 12.0;
        let top_pad = 22.0;
        let show_knobs = count <= 10;
        let bottom_area = if show_knobs { 56.0 } else { 36.0 };
        let slider_h = (bounds.height - top_pad - bottom_area).max(40.0);
        let slider_bot = top_pad + slider_h;
        let zero_y = top_pad + slider_h * 0.5;
        let plot_w = (bounds.width - left_pad - right_pad).max(60.0);
        let col_w = plot_w / count as f32;
        Self {
            count,
            left_pad,
            right_pad,
            top_pad,
            show_knobs,
            slider_h,
            slider_bot,
            zero_y,
            plot_w,
            col_w,
        }
    }

    fn gain_from_y(&self, y: f32) -> f32 {
        let norm = 1.0 - ((y - self.top_pad) / self.slider_h).clamp(0.0, 1.0);
        (((norm * 24.0 - 12.0) * 2.0).round() * 0.5).clamp(EQ_GAIN_MIN, EQ_GAIN_MAX)
    }

    fn band_from_x(&self, x: f32) -> usize {
        (((x - self.left_pad) / self.col_w).floor() as isize).clamp(0, (self.count - 1) as isize)
            as usize
    }
}

fn log_freq_norm(count: usize, band: usize, freq_hz: f32) -> f32 {
    let (fmin, fmax) = eq_band_freq_range(count, band);
    ((freq_hz.max(10.0).ln() - fmin.ln()) / (fmax.ln() - fmin.ln()).max(1e-4)).clamp(0.0, 1.0)
}

fn log_freq_from_norm(count: usize, band: usize, norm: f32) -> f32 {
    let (fmin, fmax) = eq_band_freq_range(count, band);
    let log_min = fmin.ln();
    let log_max = fmax.ln();
    (log_min + norm.clamp(0.0, 1.0) * (log_max - log_min)).exp()
}

impl<'a, Message: Clone> canvas::Program<Message> for EqualizerProgram<'a, Message> {
    type State = EqCanvasState;

    fn update(
        &self,
        state: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if !self.power_on || !self.eq_on {
            if state.drag_mode.is_some() || state.hover_band.is_some() {
                state.drag_mode = None;
                state.hover_band = None;
                return Some(canvas::Action::publish((self.on_change)(
                    EqInteraction::HoverFreq(None),
                )));
            }
            return None;
        }

        let count = self.band_freqs.len().min(self.band_gains.len());
        if count == 0 {
            return None;
        }
        let geom = EqGeometry::from_bounds(bounds, count);

        if let Some(b) = state.hover_band
            && b >= count
        {
            state.hover_band = None;
        }
        if let Some(mode) = state.drag_mode {
            let b = match mode {
                DragMode::Gain(b) | DragMode::Knob { band: b, .. } => b,
            };
            if b >= count {
                state.drag_mode = None;
            }
        }

        match event {
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(mode) = state.drag_mode {
                    if let Some(pos) = cursor.position_from(bounds.position()) {
                        match mode {
                            DragMode::Gain(band) => {
                                let g = geom.gain_from_y(pos.y);
                                return Some(
                                    canvas::Action::publish((self.on_change)(
                                        EqInteraction::SetGain { band, gain_db: g },
                                    ))
                                    .and_capture(),
                                );
                            }
                            DragMode::Knob {
                                band,
                                start_y,
                                start_freq,
                            } => {
                                let start_norm = log_freq_norm(count, band, start_freq);
                                let delta_norm = (start_y - pos.y) / 90.0;
                                let next_freq =
                                    log_freq_from_norm(count, band, start_norm + delta_norm);
                                return Some(
                                    canvas::Action::publish((self.on_change)(
                                        EqInteraction::SetFreq {
                                            band,
                                            freq_hz: next_freq,
                                        },
                                    ))
                                    .and_capture(),
                                );
                            }
                        }
                    }
                } else if let Some(pos) = cursor.position_in(bounds) {
                    let next_hover =
                        if pos.x >= geom.left_pad && pos.x <= bounds.width - geom.right_pad {
                            Some(geom.band_from_x(pos.x))
                        } else {
                            None
                        };
                    if state.hover_band != next_hover {
                        state.hover_band = next_hover;
                        let hf = next_hover.and_then(|b| self.band_freqs.get(b).copied());
                        return Some(canvas::Action::publish((self.on_change)(
                            EqInteraction::HoverFreq(hf),
                        )));
                    }
                } else if state.hover_band.is_some() {
                    state.hover_band = None;
                    return Some(canvas::Action::publish((self.on_change)(
                        EqInteraction::HoverFreq(None),
                    )));
                }
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if let Some(pos) = cursor.position_in(bounds)
                    && pos.x >= geom.left_pad
                    && pos.x <= bounds.width - geom.right_pad
                {
                    let band = geom.band_from_x(pos.x);
                    if geom.show_knobs && pos.y > geom.slider_bot + 4.0 {
                        let now = std::time::Instant::now();
                        let target = ClickTarget::Knob(band);
                        if let Some((prev_t_kind, prev_t)) = state.last_click
                            && prev_t_kind == target
                            && now.duration_since(prev_t).as_millis() < 320
                        {
                            let def_freq = default_frequencies_for_bands(count)
                                .get(band)
                                .copied()
                                .unwrap_or_else(|| {
                                    let (fmin, fmax) = eq_band_freq_range(count, band);
                                    (fmin * fmax).sqrt()
                                });
                            state.last_click = None;
                            return Some(
                                canvas::Action::publish((self.on_change)(EqInteraction::SetFreq {
                                    band,
                                    freq_hz: def_freq,
                                }))
                                .and_capture(),
                            );
                        }
                        if let Some(&start_freq) = self.band_freqs.get(band) {
                            state.last_click = Some((target, now));
                            state.drag_mode = Some(DragMode::Knob {
                                band,
                                start_y: pos.y,
                                start_freq,
                            });
                            return Some(canvas::Action::request_redraw());
                        }
                    } else if pos.y >= geom.top_pad - 8.0 && pos.y <= geom.slider_bot + 6.0 {
                        let now = std::time::Instant::now();
                        let target = ClickTarget::Gain(band);
                        if let Some((prev_t_kind, prev_t)) = state.last_click
                            && prev_t_kind == target
                            && now.duration_since(prev_t).as_millis() < 320
                        {
                            state.last_click = None;
                            return Some(
                                canvas::Action::publish((self.on_change)(EqInteraction::SetGain {
                                    band,
                                    gain_db: 0.0,
                                }))
                                .and_capture(),
                            );
                        }
                        state.last_click = Some((target, now));
                        state.drag_mode = Some(DragMode::Gain(band));
                        let g = geom.gain_from_y(pos.y);
                        return Some(
                            canvas::Action::publish((self.on_change)(EqInteraction::SetGain {
                                band,
                                gain_db: g,
                            }))
                            .and_capture(),
                        );
                    }
                }
            }
            Event::Mouse(mouse::Event::CursorLeft) => {
                if state.drag_mode.is_none() && state.hover_band.is_some() {
                    state.hover_band = None;
                    return Some(canvas::Action::publish((self.on_change)(
                        EqInteraction::HoverFreq(None),
                    )));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                if state.drag_mode.is_some() {
                    state.drag_mode = None;
                    if cursor.position_in(bounds).is_none() && state.hover_band.is_some() {
                        state.hover_band = None;
                        return Some(canvas::Action::publish((self.on_change)(
                            EqInteraction::HoverFreq(None),
                        )));
                    }
                    return Some(canvas::Action::request_redraw());
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                if let Some(pos) = cursor.position_in(bounds)
                    && pos.x >= geom.left_pad
                    && pos.x <= bounds.width - geom.right_pad
                {
                    let band = geom.band_from_x(pos.x);
                    let dy = match delta {
                        mouse::ScrollDelta::Lines { y, .. } => *y,
                        mouse::ScrollDelta::Pixels { y, .. } => *y / 24.0,
                    };
                    if dy.abs() < 1e-6 {
                        return None;
                    }
                    let dir = if dy > 0.0 { 1.0 } else { -1.0 };
                    if geom.show_knobs && pos.y > geom.slider_bot + 4.0 {
                        if let Some(&cur_freq) = self.band_freqs.get(band) {
                            let norm = log_freq_norm(count, band, cur_freq);
                            let next_freq = log_freq_from_norm(count, band, norm + dir * 0.05);
                            return Some(
                                canvas::Action::publish((self.on_change)(EqInteraction::SetFreq {
                                    band,
                                    freq_hz: next_freq,
                                }))
                                .and_capture(),
                            );
                        }
                    } else if let Some(&cur_gain) = self.band_gains.get(band) {
                        let next_g = (((cur_gain + dir * 0.5) * 2.0).round() * 0.5)
                            .clamp(EQ_GAIN_MIN, EQ_GAIN_MAX);
                        return Some(
                            canvas::Action::publish((self.on_change)(EqInteraction::SetGain {
                                band,
                                gain_db: next_g,
                            }))
                            .and_capture(),
                        );
                    }
                }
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
        if !self.power_on || !self.eq_on {
            mouse::Interaction::default()
        } else if state.drag_mode.is_some() {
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
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.power_on.hash(&mut hasher);
        self.eq_on.hash(&mut hasher);
        self.tokens.is_dark.hash(&mut hasher);
        state.hover_band.hash(&mut hasher);
        let drag_key: Option<(u8, usize)> = match state.drag_mode {
            Some(DragMode::Gain(b)) => Some((1, b)),
            Some(DragMode::Knob { band, .. }) => Some((2, band)),
            None => None,
        };
        drag_key.hash(&mut hasher);
        bounds.width.to_bits().hash(&mut hasher);
        bounds.height.to_bits().hash(&mut hasher);
        self.band_freqs.len().hash(&mut hasher);
        for &f in self.band_freqs {
            f.to_bits().hash(&mut hasher);
        }
        for &g in self.band_gains {
            g.to_bits().hash(&mut hasher);
        }
        for &r in self.resp_db {
            r.to_bits().hash(&mut hasher);
        }
        let hash = hasher.finish();
        if state.last_hash.get() != Some(hash) {
            state.cache.clear();
            state.last_hash.set(Some(hash));
        }

        let geom_out = state.cache.draw(renderer, bounds.size(), |frame| {
            let t = self.tokens;

            let count = self.band_freqs.len().min(self.band_gains.len());
            if count == 0 {
                return;
            }
            let geom = EqGeometry::from_bounds(bounds, count);
            let active = self.power_on && self.eq_on;

            for (idx, db) in [12, 6, 0, -6, -12].iter().enumerate() {
                let y = geom.top_pad + (idx as f32 / 4.0) * geom.slider_h;
                let color = if *db == 0 {
                    t.border_standard
                } else {
                    t.graph_grid
                };
                frame.stroke(
                    &Path::line(
                        Point::new(geom.left_pad, y),
                        Point::new(geom.left_pad + geom.plot_w, y),
                    ),
                    Stroke::default().with_color(color).with_width(1.0),
                );
                if *db != 6 && *db != -6 {
                    let lbl = if *db > 0 {
                        format!("+{db}")
                    } else {
                        format!("{db}")
                    };
                    frame.fill_text(canvas::Text {
                        content: lbl,
                        position: Point::new(geom.left_pad - 8.0, y),
                        color: t.text_muted,
                        size: TEXT_XS.into(),
                        font: MONO,
                        align_x: iced::widget::text::Alignment::Right,
                        align_y: alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }

            let mut pts: Vec<Point> = Vec::with_capacity(count);
            for i in 0..count {
                let x = geom.left_pad + (i as f32 + 0.5) * geom.col_w;
                let norm = ((12.0 - self.band_gains[i]) / 24.0).clamp(0.0, 1.0);
                let y = geom.top_pad + norm * geom.slider_h;
                pts.push(Point::new(x, y));
            }

            // Pre-computed parametric response curve (zero trig/allocations per frame)
            if pts.len() >= 2 && self.resp_db.len() >= 2 {
                let x_start = pts[0].x;
                let x_end = pts[pts.len() - 1].x;
                let last_idx = self.resp_db.len() - 1;
                let pt_at = |s: usize, db: f32| -> Point {
                    let frac = s as f32 / last_idx as f32;
                    let x = x_start + frac * (x_end - x_start);
                    let norm = ((12.0 - db) / 24.0).clamp(0.0, 1.0);
                    Point::new(x, geom.top_pad + norm * geom.slider_h)
                };

                let fill_path = Path::new(|b| {
                    b.move_to(Point::new(x_start, geom.zero_y));
                    for (s, &db) in self.resp_db.iter().enumerate() {
                        b.line_to(pt_at(s, db));
                    }
                    b.line_to(Point::new(x_end, geom.zero_y));
                    b.close();
                });
                let muted_fill = Color {
                    a: 0.12,
                    ..t.text_muted
                };
                let fill_grad = canvas::Gradient::Linear(
                    canvas::gradient::Linear::new(
                        Point::new(0.0, geom.top_pad),
                        Point::new(0.0, geom.slider_bot),
                    )
                    .add_stop(
                        0.0,
                        if !active {
                            muted_fill
                        } else {
                            t.graph_fill_top
                        },
                    )
                    .add_stop(0.5, t.graph_fill_bot)
                    .add_stop(
                        1.0,
                        if !active {
                            muted_fill
                        } else {
                            t.graph_fill_top
                        },
                    ),
                );
                frame.fill(&fill_path, fill_grad);

                let stroke_path = Path::new(|b| {
                    b.move_to(pt_at(0, self.resp_db[0]));
                    for (s, &db) in self.resp_db.iter().enumerate().skip(1) {
                        b.line_to(pt_at(s, db));
                    }
                });
                frame.stroke(
                    &stroke_path,
                    Stroke::default()
                        .with_color(if !active { t.text_muted } else { t.accent })
                        .with_width(2.0),
                );
            }

            let active_c = if !active { t.text_muted } else { t.accent };

            for (i, p) in pts.iter().enumerate() {
                let is_hover = active
                    && (state.hover_band == Some(i)
                        || matches!(
                            state.drag_mode,
                            Some(DragMode::Gain(b)) | Some(DragMode::Knob { band: b, .. }) if b == i
                        ));

                if is_hover {
                    let col_bg = Path::rounded_rectangle(
                        Point::new(p.x - geom.col_w * 0.42, geom.top_pad - 4.0),
                        Size::new(geom.col_w * 0.84, geom.slider_h + 8.0),
                        6.0.into(),
                    );
                    frame.fill(
                        &col_bg,
                        Color {
                            a: 0.04,
                            ..t.text_primary
                        },
                    );
                }

                let track_w = if count >= 20 { 2.0 } else { 3.0 };
                let track = Path::rounded_rectangle(
                    Point::new(p.x - track_w * 0.5, geom.top_pad),
                    Size::new(track_w, geom.slider_h),
                    1.5.into(),
                );
                frame.fill(&track, t.bg_surface_elevated);

                let fill_top = p.y.min(geom.zero_y);
                let fill_h = (p.y - geom.zero_y).abs();
                if fill_h > 0.5 {
                    let seg = Path::rounded_rectangle(
                        Point::new(p.x - track_w * 0.5, fill_top),
                        Size::new(track_w, fill_h),
                        1.5.into(),
                    );
                    frame.fill(&seg, active_c);
                }

                let thumb_r = if count >= 20 { 3.5 } else { 5.0 };
                if is_hover {
                    frame.fill(&Path::circle(*p, thumb_r + 3.0), t.accent_soft);
                }
                frame.fill(
                    &Path::circle(*p, thumb_r),
                    if !active {
                        t.text_muted
                    } else {
                        t.text_primary
                    },
                );
                frame.fill(&Path::circle(*p, (thumb_r * 0.45).max(1.5)), active_c);

                if is_hover {
                    let g = self.band_gains[i];
                    let gtxt = if g.abs() < 0.05 {
                        "0 dB".to_string()
                    } else if (g - g.round()).abs() < 0.05 {
                        format!("{:+.0} dB", g.round())
                    } else {
                        format!("{:+.1} dB", g)
                    };
                    let label_x = p.x.clamp(geom.left_pad + 18.0, bounds.width - 26.0);
                    frame.fill_text(canvas::Text {
                        content: gtxt,
                        position: Point::new(label_x, geom.top_pad - 11.0),
                        color: t.accent,
                        size: TEXT_XS.into(),
                        font: MONO,
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        ..Default::default()
                    });
                }

                let freq_txt = format_freq(self.band_freqs[i]);
                if geom.show_knobs {
                    let knob_cy = geom.slider_bot + 19.0;
                    let knob_r: f32 = 10.5;
                    let norm_f = log_freq_norm(count, i, self.band_freqs[i]);

                    let start_ang = std::f32::consts::FRAC_PI_4 * 3.0;
                    let sweep = std::f32::consts::PI * 1.5;
                    let bg_arc = Path::new(|b| {
                        b.arc(canvas::path::Arc {
                            center: Point::new(p.x, knob_cy),
                            radius: knob_r,
                            start_angle: iced::Radians(start_ang),
                            end_angle: iced::Radians(start_ang + sweep),
                        });
                    });
                    frame.stroke(
                        &bg_arc,
                        Stroke::default()
                            .with_color(t.border_standard)
                            .with_width(2.0),
                    );

                    let end_ang = start_ang + sweep * norm_f;
                    let val_arc = Path::new(|b| {
                        b.arc(canvas::path::Arc {
                            center: Point::new(p.x, knob_cy),
                            radius: knob_r,
                            start_angle: iced::Radians(start_ang),
                            end_angle: iced::Radians(end_ang),
                        });
                    });
                    frame.stroke(
                        &val_arc,
                        Stroke::default().with_color(active_c).with_width(2.0),
                    );

                    frame.fill(
                        &Path::circle(Point::new(p.x, knob_cy), knob_r - 3.0),
                        t.bg_surface_secondary,
                    );
                    let ptr_end = Point::new(
                        p.x + end_ang.cos() * (knob_r - 3.5),
                        knob_cy + end_ang.sin() * (knob_r - 3.5),
                    );
                    frame.stroke(
                        &Path::line(Point::new(p.x, knob_cy), ptr_end),
                        Stroke::default().with_color(t.text_primary).with_width(1.6),
                    );

                    frame.fill_text(canvas::Text {
                        content: freq_txt,
                        position: Point::new(p.x, geom.slider_bot + 42.0),
                        color: if is_hover {
                            t.text_primary
                        } else {
                            t.text_secondary
                        },
                        size: TEXT_XS.into(),
                        font: MONO,
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        ..Default::default()
                    });
                } else if count <= 15 || i % 2 == 0 {
                    let y_off = if count > 15 && i % 4 == 2 { 22.0 } else { 12.0 };
                    frame.fill_text(canvas::Text {
                        content: freq_txt,
                        position: Point::new(p.x, geom.slider_bot + y_off),
                        color: if is_hover {
                            t.text_primary
                        } else {
                            t.text_muted
                        },
                        size: TEXT_XS.into(),
                        font: MONO,
                        align_x: iced::widget::text::Alignment::Center,
                        align_y: alignment::Vertical::Center,
                        ..Default::default()
                    });
                }
            }
        });

        vec![geom_out]
    }
}

fn format_freq(hz: f32) -> String {
    if hz >= 1000.0 {
        let khz = hz / 1000.0;
        if (khz - khz.round()).abs() < 0.08 {
            format!("{:.0}k", khz.round())
        } else {
            format!("{khz:.1}k")
        }
    } else {
        format!("{:.0}", hz.round())
    }
}
