use std::collections::BTreeMap;

use iced::widget::{button, column, container, pick_list, row, scrollable, space, text};
use iced::{Alignment, Element, Length};

use crate::audio::OutputDevice;
use crate::ui::Message;
use crate::ui::components::section_header::section_header;
use crate::ui::components::status_indicator::status_indicator;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SM, XS};
use crate::ui::theme::styles::{
    card_style, combo_menu_style, combo_style, primary_btn_style, toggle_action_btn_style,
};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_SM, TEXT_XS};

#[allow(clippy::too_many_arguments)]
pub fn devices_page<'a>(
    outputs: &'a [OutputDevice],
    selected_output: Option<&'a str>,
    is_default_sink: bool,
    auto_preset_choices: &'a [String],
    device_presets: &'a BTreeMap<String, String>,
    power_on: bool,
    sample_rate: u32,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let header = section_header(
        "Devices",
        Some(if is_default_sink {
            "Desktop audio is currently routed through RustFx"
        } else {
            "Route desktop audio to \"RustFx\" to process system output"
        }),
        Some(status_indicator(
            power_on,
            if power_on {
                "Sink: RustFx (Active)"
            } else {
                "Sink: RustFx (Bypassed)"
            },
            tokens,
        )),
        tokens,
    );

    let active_dev = selected_output.and_then(|name| outputs.iter().find(|d| d.name == name));
    let active_label = active_dev
        .map(|d| d.description.as_str())
        .unwrap_or("Auto (Default)");
    let auto_active = active_dev.is_none();

    let mut summary_row = row![
        column![
            text("Current Output Target")
                .size(TEXT_XS)
                .color(tokens.text_muted),
            text(active_label)
                .size(TEXT_BASE)
                .color(tokens.text_primary),
        ]
        .spacing(XS),
        space::horizontal(),
        column![
            text("Sample Rate").size(TEXT_XS).color(tokens.text_muted),
            text(format!("{sample_rate} Hz"))
                .size(TEXT_BASE)
                .font(MONO)
                .color(tokens.text_primary),
        ]
        .spacing(XS)
        .align_x(Alignment::End),
    ]
    .spacing(LG)
    .align_y(Alignment::Center);

    if !is_default_sink {
        summary_row = summary_row.push(
            button(text("Set RustFx as Default Sink").size(TEXT_SM))
                .on_press(Message::SetAsDefaultSink)
                .style(primary_btn_style(tokens))
                .padding([8, 14]),
        );
    }

    let summary = container(summary_row)
        .width(Length::Fill)
        .padding(LG)
        .style(card_style(tokens));

    let mut rows: Vec<Element<'a, Message>> = vec![
        container(
            row![
                column![
                    text("Auto (Physical Output)")
                        .size(TEXT_BASE)
                        .color(tokens.text_primary),
                    text("Follow PipeWire default physical sink")
                        .size(TEXT_XS)
                        .color(tokens.text_muted),
                ]
                .spacing(XS)
                .width(Length::Fill),
                button(text(if auto_active { "Active" } else { "Select" }).size(TEXT_SM))
                    .on_press_maybe((!auto_active).then_some(Message::SelectOutputNode(None)))
                    .style(toggle_action_btn_style(tokens, auto_active))
                    .padding([6, 14]),
            ]
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(MD)
        .style(card_style(tokens))
        .into(),
    ];

    for dev in outputs {
        let is_active = selected_output == Some(dev.name.as_str());
        let dev_name = dev.name.clone();
        let bound_preset = device_presets
            .get(&dev.name)
            .cloned()
            .unwrap_or_else(|| "No Auto-Preset".to_string());

        let preset_bind = pick_list(auto_preset_choices, Some(bound_preset), move |choice| {
            let target = if choice == "No Auto-Preset" {
                None
            } else {
                Some(choice)
            };
            Message::BindDevicePreset(dev_name.clone(), target)
        })
        .style(combo_style(tokens))
        .menu_style(combo_menu_style(tokens))
        .text_size(TEXT_XS)
        .width(Length::Fixed(164.0))
        .padding([6, 10]);

        rows.push(
            container(
                row![
                    column![
                        text(&dev.description)
                            .size(TEXT_BASE)
                            .color(tokens.text_primary),
                        text(format!("Node: {}  |  ID: {}", dev.name, dev.id))
                            .size(TEXT_XS)
                            .font(MONO)
                            .color(tokens.text_muted),
                    ]
                    .spacing(XS)
                    .width(Length::Fill),
                    preset_bind,
                    button(text(if is_active { "Active" } else { "Select" }).size(TEXT_SM))
                        .on_press_maybe(
                            (!is_active)
                                .then_some(Message::SelectOutputNode(Some(dev.name.clone())))
                        )
                        .style(toggle_action_btn_style(tokens, is_active))
                        .padding([6, 14]),
                ]
                .spacing(SM)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(MD)
            .style(card_style(tokens))
            .into(),
        );
    }

    column![
        header,
        summary,
        scrollable(column(rows).spacing(SM)).height(Length::Fill),
    ]
    .spacing(MD)
    .height(Length::Fill)
    .into()
}
