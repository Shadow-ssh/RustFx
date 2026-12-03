use iced::widget::{
    button, column, container, mouse_area, row, scrollable, space, text, text_input,
};
use iced::{Alignment, Element, Length, Padding};

use crate::presets::Preset;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SM, XS};
use crate::ui::theme::styles::{
    ghost_btn_style, input_style, modal_backdrop_style, nav_item_style, panel_style,
};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_SM, TEXT_XS};
use crate::ui::{Message, NavPage};

pub const PALETTE_INPUT_ID: &str = "command_palette_input";

#[derive(Clone, Debug)]
pub enum PaletteAction {
    Navigate(NavPage),
    TogglePower,
    ToggleEqOn,
    ToggleAb,
    SavePreset,
    SavePresetAs,
    ToggleSidebar,
    SetAsDefaultSink,
    QuitApp,
    SelectPreset(String),
}

#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub title: String,
    pub category: &'static str,
    pub shortcut: Option<&'static str>,
    pub action: PaletteAction,
}

pub fn build_palette_items(query: &str, presets: &[Preset], power_on: bool) -> Vec<PaletteItem> {
    let mut items = vec![
        PaletteItem {
            title: "Go to Audio".into(),
            category: "Navigation",
            shortcut: Some("Ctrl+1"),
            action: PaletteAction::Navigate(NavPage::Audio),
        },
        PaletteItem {
            title: "Go to Presets".into(),
            category: "Navigation",
            shortcut: Some("Ctrl+2"),
            action: PaletteAction::Navigate(NavPage::Presets),
        },
        PaletteItem {
            title: "Go to Devices".into(),
            category: "Navigation",
            shortcut: Some("Ctrl+3"),
            action: PaletteAction::Navigate(NavPage::Devices),
        },
        PaletteItem {
            title: "Go to Settings".into(),
            category: "Navigation",
            shortcut: Some("Ctrl+4"),
            action: PaletteAction::Navigate(NavPage::Settings),
        },
        PaletteItem {
            title: if power_on {
                "Turn Audio Processing Off".into()
            } else {
                "Turn Audio Processing On".into()
            },
            category: "Audio",
            shortcut: Some("Space"),
            action: PaletteAction::TogglePower,
        },
        PaletteItem {
            title: "Toggle Equalizer On/Off".into(),
            category: "Audio",
            shortcut: None,
            action: PaletteAction::ToggleEqOn,
        },
        PaletteItem {
            title: "Switch A / B Comparison".into(),
            category: "Audio",
            shortcut: Some("Ctrl+Shift+A"),
            action: PaletteAction::ToggleAb,
        },
        PaletteItem {
            title: "Save Current Preset".into(),
            category: "Presets",
            shortcut: Some("Ctrl+S"),
            action: PaletteAction::SavePreset,
        },
        PaletteItem {
            title: "Save Preset As".into(),
            category: "Presets",
            shortcut: Some("Ctrl+Shift+S"),
            action: PaletteAction::SavePresetAs,
        },
        PaletteItem {
            title: "Toggle Sidebar".into(),
            category: "View",
            shortcut: Some("Ctrl+B"),
            action: PaletteAction::ToggleSidebar,
        },
        PaletteItem {
            title: "Set RustFx as Default PipeWire Sink".into(),
            category: "Devices",
            shortcut: None,
            action: PaletteAction::SetAsDefaultSink,
        },
        PaletteItem {
            title: "Quit RustFx".into(),
            category: "Application",
            shortcut: Some("Ctrl+Q"),
            action: PaletteAction::QuitApp,
        },
    ];

    for p in presets {
        items.push(PaletteItem {
            title: format!("Preset: {}", p.name),
            category: if p.is_factory { "Built-in" } else { "User" },
            shortcut: None,
            action: PaletteAction::SelectPreset(p.name.clone()),
        });
    }

    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return items;
    }

    items
        .into_iter()
        .filter(|it| {
            it.title.to_lowercase().contains(&q) || it.category.to_lowercase().contains(&q)
        })
        .collect()
}

pub fn command_palette_overlay<'a>(
    query: &'a str,
    selected_idx: usize,
    items: &'a [PaletteItem],
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let header = text_input("Type a command or preset name", query)
        .id(PALETTE_INPUT_ID)
        .on_input(Message::PaletteQueryChanged)
        .on_submit(Message::PaletteConfirm)
        .style(input_style(tokens))
        .padding(10);

    let list: Element<'a, Message> = if items.is_empty() {
        container(
            text("No matching commands or presets")
                .size(TEXT_SM)
                .color(tokens.text_muted),
        )
        .padding([16, 12])
        .into()
    } else {
        let rows: Vec<Element<'a, Message>> = items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let is_sel = i == selected_idx;
                let mut r = row![
                    text(item.title.as_str()).size(TEXT_BASE).color(if is_sel {
                        tokens.text_primary
                    } else {
                        tokens.text_secondary
                    }),
                    space::horizontal(),
                    text(item.category).size(TEXT_XS).color(tokens.text_muted),
                ]
                .spacing(SM)
                .align_y(Alignment::Center);

                if let Some(sc) = item.shortcut {
                    r = r.push(text(sc).size(TEXT_XS).font(MONO).color(tokens.text_muted));
                }

                button(r)
                    .on_press(Message::PaletteExecuteIndex(i))
                    .style(nav_item_style(tokens, is_sel))
                    .width(Length::Fill)
                    .padding([8, 12])
                    .into()
            })
            .collect();

        scrollable(column(rows).spacing(XS))
            .height(Length::Fixed(280.0))
            .into()
    };

    let footer = row![
        text("Up/Down Navigate   Enter Run   Esc Close")
            .size(TEXT_XS)
            .font(MONO)
            .color(tokens.text_muted),
        space::horizontal(),
        button(text("Close").size(TEXT_XS))
            .on_press(Message::PaletteClose)
            .style(ghost_btn_style(tokens))
            .padding([4, 8]),
    ]
    .align_y(Alignment::Center);

    let panel = mouse_area(
        container(column![header, list, footer].spacing(MD))
            .width(Length::Fixed(540.0))
            .padding(LG)
            .style(panel_style(tokens)),
    )
    .on_press(Message::Noop);

    mouse_area(
        container(panel)
            .width(Length::Fill)
            .height(Length::Fill)
            .padding(Padding {
                top: 64.0,
                ..Padding::ZERO
            })
            .align_x(Alignment::Center)
            .align_y(Alignment::Start)
            .style(modal_backdrop_style(tokens)),
    )
    .on_press(Message::PaletteClose)
    .into()
}
