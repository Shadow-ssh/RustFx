use iced::widget::{button, container, row, space, svg, text, tooltip};
use iced::{Alignment, Color, Element, Length};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, SM};
use crate::ui::theme::styles::{nav_item_style, panel_style};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_XS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavIcon {
    Audio,
    Presets,
    Devices,
    Settings,
    Collapse,
    Expand,
}

const SVG_AUDIO: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 10v3M6 6v11M10 3v18M14 8v7M18 5v13M22 10v3"/></svg>"#;
const SVG_PRESETS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/></svg>"#;
const SVG_DEVICES: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="2" width="16" height="20" rx="2"/><circle cx="12" cy="14" r="4"/><path d="M12 6h.01"/></svg>"#;
const SVG_SETTINGS: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>"#;
const SVG_COLLAPSE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M15 18l-6-6 6-6"/></svg>"#;
const SVG_EXPAND: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M9 18l6-6-6-6"/></svg>"#;

pub fn nav_icon_only(icon: NavIcon, color: Color) -> Element<'static, crate::ui::Message> {
    let bytes = match icon {
        NavIcon::Audio => SVG_AUDIO,
        NavIcon::Presets => SVG_PRESETS,
        NavIcon::Devices => SVG_DEVICES,
        NavIcon::Settings => SVG_SETTINGS,
        NavIcon::Collapse => SVG_COLLAPSE,
        NavIcon::Expand => SVG_EXPAND,
    };
    svg(svg::Handle::from_memory(bytes))
        .width(Length::Fixed(LG))
        .height(Length::Fixed(LG))
        .style(move |_, _| svg::Style { color: Some(color) })
        .into()
}

pub fn nav_item<'a>(
    label: &'a str,
    shortcut: Option<&'a str>,
    icon: NavIcon,
    active: bool,
    compact: bool,
    tokens: ThemeTokens,
    on_press: crate::ui::Message,
) -> Element<'a, crate::ui::Message> {
    let icon_color = if active {
        tokens.accent
    } else {
        tokens.text_secondary
    };
    let ic = container(nav_icon_only(icon, icon_color))
        .width(Length::Fixed(LG))
        .align_x(Alignment::Center);

    let content: Element<'a, crate::ui::Message> = if compact {
        container(ic)
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
    } else {
        let mut r = row![
            ic,
            text(label).size(TEXT_BASE).color(if active {
                tokens.text_primary
            } else {
                tokens.text_secondary
            }),
            space::horizontal(),
        ]
        .spacing(SM)
        .align_y(Alignment::Center);

        if let Some(sc) = shortcut {
            r = r.push(text(sc).size(TEXT_XS).font(MONO).color(tokens.text_muted));
        }
        r.into()
    };

    let btn = button(content)
        .on_press(on_press)
        .style(nav_item_style(tokens, active))
        .width(Length::Fill)
        .padding(if compact { [10, 10] } else { [8, 12] });

    if compact {
        let tip = match shortcut {
            Some(sc) => format!("{label} ({sc})"),
            None => label.to_string(),
        };
        tooltip(
            btn,
            container(text(tip).size(TEXT_XS).color(tokens.text_primary))
                .padding([4, 8])
                .style(panel_style(tokens)),
            tooltip::Position::Right,
        )
        .into()
    } else {
        btn.into()
    }
}
