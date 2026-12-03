use iced::widget::{button, container, pick_list, text_editor, text_input};
use iced::{Background, Border, Color, Theme};

use super::colors::ThemeTokens;
use super::spacing::{RADIUS_MD, RADIUS_SM};

pub fn app_bg_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_app)),
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

pub fn sidebar_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_sidebar)),
        text_color: Some(t.text_secondary),
        ..Default::default()
    }
}

pub fn divider_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.border_subtle)),
        ..Default::default()
    }
}

pub fn card_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_surface)),
        border: Border {
            color: t.border_subtle,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        text_color: Some(t.text_secondary),
        ..Default::default()
    }
}

pub fn secondary_surface_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_surface_secondary)),
        border: Border {
            color: t.border_subtle,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        text_color: Some(t.text_secondary),
        ..Default::default()
    }
}

pub fn panel_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(t.bg_surface_elevated)),
        border: Border {
            color: t.border_standard,
            width: 1.0,
            radius: RADIUS_MD.into(),
        },
        text_color: Some(t.text_primary),
        ..Default::default()
    }
}

fn banner_style(accent: Color, text: Color) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color { a: 0.14, ..accent })),
        border: Border {
            color: accent,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        text_color: Some(text),
        ..Default::default()
    }
}

pub fn error_banner_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    banner_style(t.error, t.error)
}

pub fn info_banner_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    banner_style(t.info, t.text_primary)
}

pub fn notice_banner_style(t: ThemeTokens, is_error: bool) -> impl Fn(&Theme) -> container::Style {
    move |theme| {
        if is_error {
            error_banner_style(t)(theme)
        } else {
            info_banner_style(t)(theme)
        }
    }
}

pub fn modal_backdrop_style(t: ThemeTokens) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(Color::from_rgba(
            0.0,
            0.0,
            0.0,
            if t.is_dark { 0.65 } else { 0.35 },
        ))),
        ..Default::default()
    }
}

pub fn nav_item_style(
    t: ThemeTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_c, txt) = if active {
            (t.bg_surface_elevated, t.border_standard, t.text_primary)
        } else if hovered {
            (t.bg_surface_secondary, t.border_subtle, t.text_primary)
        } else {
            (Color::TRANSPARENT, Color::TRANSPARENT, t.text_secondary)
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: border_c,
                width: if active { 1.0 } else { 0.0 },
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn primary_btn_style(t: ThemeTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let bg = match status {
            button::Status::Hovered => t.accent_hover,
            button::Status::Pressed => t.accent_active,
            button::Status::Disabled => t.bg_control,
            _ => t.accent_fill,
        };
        let txt = if matches!(status, button::Status::Disabled) {
            t.text_disabled
        } else {
            t.on_accent
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: t.accent,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn toggle_action_btn_style(
    t: ThemeTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |theme, status| {
        if active {
            primary_btn_style(t)(theme, status)
        } else {
            secondary_btn_style(t)(theme, status)
        }
    }
}

pub fn secondary_btn_style(t: ThemeTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, border_c, txt) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (t.bg_control_hover, t.border_standard, t.text_primary)
            }
            button::Status::Disabled => (t.bg_control, t.border_subtle, t.text_disabled),
            _ => (t.bg_control, t.border_subtle, t.text_primary),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn ghost_btn_style(t: ThemeTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, txt) = match status {
            button::Status::Hovered | button::Status::Pressed => {
                (t.bg_surface_secondary, t.text_primary)
            }
            button::Status::Disabled => (Color::TRANSPARENT, t.text_disabled),
            _ => (Color::TRANSPARENT, t.text_secondary),
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: Color::TRANSPARENT,
                width: 0.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn danger_btn_style(t: ThemeTokens) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(Background::Color(if hovered {
                Color { a: 0.28, ..t.error }
            } else {
                Color { a: 0.16, ..t.error }
            })),
            text_color: t.error,
            border: Border {
                color: t.error,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn chip_style(
    t: ThemeTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let (bg, border_c, txt) = if active {
            (t.accent_soft, t.accent, t.text_primary)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (t.bg_control_hover, t.border_standard, t.text_primary)
                }
                _ => (t.bg_control, t.border_subtle, t.text_secondary),
            }
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn power_btn_style(
    t: ThemeTokens,
    active: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (bg, border_c, txt) = if active {
            (
                if hovered {
                    t.accent_active
                } else {
                    t.accent_fill
                },
                t.accent,
                t.on_accent,
            )
        } else {
            (
                if hovered {
                    t.bg_control_hover
                } else {
                    t.bg_control
                },
                t.border_subtle,
                t.text_muted,
            )
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: txt,
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            ..Default::default()
        }
    }
}

pub fn combo_style(t: ThemeTokens) -> impl Fn(&Theme, pick_list::Status) -> pick_list::Style {
    move |_, status| {
        let border_c = match status {
            pick_list::Status::Hovered | pick_list::Status::Opened { .. } => t.border_standard,
            _ => t.border_subtle,
        };
        pick_list::Style {
            text_color: t.text_primary,
            placeholder_color: t.text_muted,
            handle_color: t.text_secondary,
            background: Background::Color(t.bg_control),
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
        }
    }
}

pub fn combo_menu_style(t: ThemeTokens) -> impl Fn(&Theme) -> iced::overlay::menu::Style {
    move |_| iced::overlay::menu::Style {
        background: Background::Color(t.bg_surface_elevated),
        border: Border {
            color: t.border_standard,
            width: 1.0,
            radius: RADIUS_SM.into(),
        },
        text_color: t.text_secondary,
        selected_text_color: t.text_primary,
        selected_background: Background::Color(t.accent_soft),
        shadow: Default::default(),
    }
}

pub fn input_style(t: ThemeTokens) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, status| {
        let border_c = match status {
            text_input::Status::Focused { .. } => t.border_focus,
            text_input::Status::Hovered => t.border_standard,
            _ => t.border_subtle,
        };
        text_input::Style {
            background: Background::Color(t.bg_control),
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            icon: t.text_muted,
            placeholder: t.text_muted,
            value: t.text_primary,
            selection: t.accent_soft,
        }
    }
}

pub fn editor_style(t: ThemeTokens) -> impl Fn(&Theme, text_editor::Status) -> text_editor::Style {
    move |_, status| {
        let border_c = match status {
            text_editor::Status::Focused { .. } => t.border_focus,
            text_editor::Status::Hovered => t.border_standard,
            _ => t.border_subtle,
        };
        text_editor::Style {
            background: Background::Color(t.bg_control),
            border: Border {
                color: border_c,
                width: 1.0,
                radius: RADIUS_SM.into(),
            },
            placeholder: t.text_muted,
            value: t.text_primary,
            selection: t.accent_soft,
        }
    }
}
