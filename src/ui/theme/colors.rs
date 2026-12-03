use iced::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeTokens {
    pub is_dark: bool,
    // Backgrounds & surfaces
    pub bg_app: Color,
    pub bg_sidebar: Color,
    pub bg_surface: Color,
    pub bg_surface_secondary: Color,
    pub bg_surface_elevated: Color,
    pub bg_control: Color,
    pub bg_control_hover: Color,
    // Borders
    pub border_subtle: Color,
    pub border_standard: Color,
    pub border_focus: Color,
    // Text
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_disabled: Color,
    // Violet Accent
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_active: Color,
    pub accent_fill: Color,
    pub accent_soft: Color,
    pub on_accent: Color,
    // Semantic
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,
    // Graph / Visualization
    pub graph_low: Color,
    pub graph_high: Color,
    pub graph_fill_top: Color,
    pub graph_fill_bot: Color,
    pub graph_grid: Color,
    pub graph_inactive: Color,
}

impl ThemeTokens {
    pub const fn dark_violet() -> Self {
        Self {
            is_dark: true,
            bg_app: Color::from_rgb8(0x0E, 0x0F, 0x14),
            bg_sidebar: Color::from_rgb8(0x12, 0x13, 0x1A),
            bg_surface: Color::from_rgb8(0x17, 0x19, 0x22),
            bg_surface_secondary: Color::from_rgb8(0x1C, 0x1E, 0x28),
            bg_surface_elevated: Color::from_rgb8(0x23, 0x26, 0x33),
            bg_control: Color::from_rgb8(0x1C, 0x1F, 0x29),
            bg_control_hover: Color::from_rgb8(0x26, 0x29, 0x36),
            border_subtle: Color::from_rgba(1.0, 1.0, 1.0, 0.07),
            border_standard: Color::from_rgba(1.0, 1.0, 1.0, 0.14),
            border_focus: Color::from_rgb8(0x9D, 0x7F, 0xEA),
            text_primary: Color::from_rgb8(0xF3, 0xF3, 0xF7),
            text_secondary: Color::from_rgb8(0xB4, 0xB7, 0xC4),
            text_muted: Color::from_rgb8(0x8B, 0x90, 0xA0),
            text_disabled: Color::from_rgb8(0x55, 0x5A, 0x69),
            accent: Color::from_rgb8(0x9D, 0x7F, 0xEA),
            accent_hover: Color::from_rgb8(0xB5, 0x9E, 0xF5),
            accent_active: Color::from_rgb8(0x7C, 0x5C, 0xE6),
            accent_fill: Color::from_rgb8(0x6D, 0x4C, 0xD9),
            accent_soft: Color::from_rgba(0.616, 0.498, 0.918, 0.15),
            on_accent: Color::from_rgb8(0xF8, 0xF7, 0xFC),
            success: Color::from_rgb8(0x4A, 0xCE, 0x97),
            warning: Color::from_rgb8(0xEB, 0xB1, 0x5E),
            error: Color::from_rgb8(0xEC, 0x67, 0x7E),
            info: Color::from_rgb8(0x6F, 0xA5, 0xF5),
            graph_low: Color::from_rgb8(0x9D, 0x7F, 0xEA),
            graph_high: Color::from_rgb8(0x7C, 0x5C, 0xE6),
            graph_fill_top: Color::from_rgba(0.616, 0.498, 0.918, 0.22),
            graph_fill_bot: Color::from_rgba(0.616, 0.498, 0.918, 0.0),
            graph_grid: Color::from_rgba(1.0, 1.0, 1.0, 0.055),
            graph_inactive: Color::from_rgba(0.45, 0.47, 0.54, 0.30),
        }
    }

    pub const fn light_violet() -> Self {
        Self {
            is_dark: false,
            bg_app: Color::from_rgb8(0xF6, 0xF6, 0xFA),
            bg_sidebar: Color::from_rgb8(0xEE, 0xEE, 0xF5),
            bg_surface: Color::from_rgb8(0xFF, 0xFF, 0xFF),
            bg_surface_secondary: Color::from_rgb8(0xF1, 0xF1, 0xF7),
            bg_surface_elevated: Color::from_rgb8(0xE8, 0xE8, 0xF2),
            bg_control: Color::from_rgb8(0xF1, 0xF1, 0xF7),
            bg_control_hover: Color::from_rgb8(0xE4, 0xE4, 0xF0),
            border_subtle: Color::from_rgba(0.08, 0.09, 0.12, 0.09),
            border_standard: Color::from_rgba(0.08, 0.09, 0.12, 0.18),
            border_focus: Color::from_rgb8(0x7C, 0x3A, 0xED),
            text_primary: Color::from_rgb8(0x14, 0x15, 0x1C),
            text_secondary: Color::from_rgb8(0x3E, 0x41, 0x4F),
            text_muted: Color::from_rgb8(0x57, 0x5B, 0x6B),
            text_disabled: Color::from_rgb8(0x94, 0x98, 0xA8),
            accent: Color::from_rgb8(0x7C, 0x3A, 0xED),
            accent_hover: Color::from_rgb8(0x6D, 0x28, 0xD9),
            accent_active: Color::from_rgb8(0x5B, 0x21, 0xB6),
            accent_fill: Color::from_rgb8(0x6D, 0x28, 0xD9),
            accent_soft: Color::from_rgba(0.486, 0.227, 0.929, 0.12),
            on_accent: Color::from_rgb8(0xFF, 0xFF, 0xFF),
            success: Color::from_rgb8(0x16, 0x8A, 0x5B),
            warning: Color::from_rgb8(0xB4, 0x69, 0x0E),
            error: Color::from_rgb8(0xC8, 0x23, 0x46),
            info: Color::from_rgb8(0x25, 0x63, 0xEB),
            graph_low: Color::from_rgb8(0x8B, 0x5C, 0xF6),
            graph_high: Color::from_rgb8(0x6D, 0x28, 0xD9),
            graph_fill_top: Color::from_rgba(0.486, 0.227, 0.929, 0.18),
            graph_fill_bot: Color::from_rgba(0.486, 0.227, 0.929, 0.0),
            graph_grid: Color::from_rgba(0.078, 0.082, 0.110, 0.08),
            graph_inactive: Color::from_rgba(0.427, 0.439, 0.502, 0.35),
        }
    }
}
