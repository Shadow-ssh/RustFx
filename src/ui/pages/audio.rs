use iced::widget::{button, column, container, pick_list, row, scrollable, space, text};
use iced::{Alignment, Element, Length};

use crate::dsp::EffectKind;
use crate::dsp::biquad::{
    BALANCE_MAX, BALANCE_MIN, EFFECT_MAX, EFFECT_MIN, FILTER_Q_MAX, FILTER_Q_MIN, MASTER_GAIN_MAX,
    MASTER_GAIN_MIN, VALID_EQ_BAND_COUNTS, VOLUME_LEVELING_MAX, VOLUME_LEVELING_MIN,
    VOLUME_LEVELING_OFF_THRESHOLD,
};
use crate::presets::Preset;
use crate::ui::components::section_header::section_header;
use crate::ui::components::slider::{h_slider, labeled_slider};
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SM, XS};
use crate::ui::theme::styles::{
    card_style, chip_style, combo_menu_style, combo_style, divider_style, power_btn_style,
    secondary_btn_style, secondary_surface_style, toggle_action_btn_style,
};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_LG, TEXT_SM, TEXT_XS};
use crate::ui::visualization::equalizer::equalizer_view;
use crate::ui::visualization::spectrum::spectrum_view;
use crate::ui::{AbSlot, DeviceChoice, Message};

#[allow(clippy::too_many_arguments)]
pub fn audio_page<'a>(
    current: &'a Preset,
    preset_names: &'a [String],
    device_choices: &'a [DeviceChoice],
    selected_device: Option<DeviceChoice>,
    spectrum_bands: &'a [f32; 10],
    eq_resp_db: &'a [f32],
    hovered_eq_freq: Option<f32>,
    power_on: bool,
    show_spectrum: bool,
    clipped: bool,
    ab_slot: AbSlot,
    eq_config_open: bool,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let disabled = !power_on;

    let preset_picker = pick_list(
        preset_names,
        Some(current.name.clone()),
        Message::SelectPreset,
    )
    .style(combo_style(tokens))
    .menu_style(combo_menu_style(tokens))
    .text_size(TEXT_SM)
    .width(Length::Fixed(164.0))
    .padding([8, 10]);

    let save_lbl = if current.is_factory {
        if current.modified {
            "Save As *"
        } else {
            "Save As"
        }
    } else if current.modified {
        "Save *"
    } else {
        "Save"
    };

    let save_btn = button(text(save_lbl).size(TEXT_SM))
        .on_press(Message::SaveCurrentOrAs)
        .style(secondary_btn_style(tokens))
        .padding([8, 10]);

    let ab_btn = row![
        button(text("A").size(TEXT_XS).font(MONO))
            .on_press(Message::SelectAbSlot(AbSlot::A))
            .style(chip_style(tokens, ab_slot == AbSlot::A))
            .padding([6, 8]),
        button(text("B").size(TEXT_XS).font(MONO))
            .on_press(Message::SelectAbSlot(AbSlot::B))
            .style(chip_style(tokens, ab_slot == AbSlot::B))
            .padding([6, 8]),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let output_picker = pick_list(device_choices, selected_device, |c: DeviceChoice| {
        Message::SelectOutputNode(c.node_name)
    })
    .style(combo_style(tokens))
    .menu_style(combo_menu_style(tokens))
    .text_size(TEXT_SM)
    .width(Length::Fixed(185.0))
    .padding([8, 10]);

    let power_toggle = button(
        container(text(if power_on { "Active" } else { "Bypassed" }).size(TEXT_SM))
            .align_x(Alignment::Center),
    )
    .on_press(Message::TogglePower)
    .style(power_btn_style(tokens, power_on))
    .padding([8, 12]);

    let mut top_bar = row![
        text("Audio").size(TEXT_LG).color(tokens.text_primary),
        space::horizontal(),
        preset_picker,
        save_btn,
    ]
    .spacing(SM)
    .align_y(Alignment::Center);

    if current.modified {
        top_bar = top_bar.push(
            button(text("Revert").size(TEXT_XS))
                .on_press(Message::RevertPreset)
                .style(secondary_btn_style(tokens))
                .padding([8, 10]),
        );
    }

    let top_bar = top_bar
        .push(ab_btn)
        .push(
            container(text(""))
                .width(Length::Fixed(1.0))
                .height(Length::Fixed(20.0))
                .style(divider_style(tokens)),
        )
        .push(output_picker)
        .push(power_toggle);

    // --- Left Column: Effects + Output Controls ---
    let mut effect_sliders: Vec<Element<'a, Message>> = EffectKind::ALL
        .into_iter()
        .map(|kind| {
            let idx = kind as usize;
            let v = current.effects[idx];
            let lbl = if !current.effect_enabled[idx] && v > 0.0 {
                format!("{v:.0} (Off)")
            } else {
                format!("{v:.0}")
            };
            labeled_slider(
                kind.label(),
                lbl,
                v,
                EFFECT_MIN,
                EFFECT_MAX,
                false,
                disabled,
                Some(0.0),
                Some(1.0),
                tokens,
                move |next| Message::SetEffect(kind, next),
            )
        })
        .collect();

    let lvl_txt = if current.volume_leveling < VOLUME_LEVELING_OFF_THRESHOLD {
        "Off".to_string()
    } else {
        format!("{:.1}", current.volume_leveling)
    };
    effect_sliders.push(labeled_slider(
        "Volume Leveling",
        lvl_txt,
        current.volume_leveling,
        VOLUME_LEVELING_MIN,
        VOLUME_LEVELING_MAX,
        false,
        disabled,
        Some(0.0),
        Some(0.5),
        tokens,
        Message::SetVolumeLeveling,
    ));

    let master_val_color = if disabled {
        tokens.text_disabled
    } else if clipped {
        tokens.error
    } else {
        tokens.text_primary
    };

    let master_gain_ctrl = column![
        row![
            text("Master Gain")
                .size(TEXT_SM)
                .color(tokens.text_secondary),
            space::horizontal(),
            text(if clipped && !disabled {
                format!("{:+.1} dB  CLIP", current.master_gain)
            } else {
                format!("{:+.1} dB", current.master_gain)
            })
            .size(TEXT_SM)
            .font(MONO)
            .color(master_val_color),
        ]
        .align_y(Alignment::Center),
        h_slider(
            current.master_gain,
            MASTER_GAIN_MIN,
            MASTER_GAIN_MAX,
            true,
            disabled,
            Some(0.0),
            Some(1.0),
            tokens,
            Message::SetMasterGain,
        ),
    ]
    .spacing(XS);

    let bal_txt = if current.balance.abs() < 0.25 {
        "Center".to_string()
    } else if current.balance < 0.0 {
        format!("Left {:.1} dB", -current.balance)
    } else {
        format!("Right {:.1} dB", current.balance)
    };

    let left_panel = container(
        scrollable(
            column![
                text("Effects").size(TEXT_BASE).color(tokens.text_primary),
                column(effect_sliders).spacing(SM),
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(1.0))
                    .style(divider_style(tokens)),
                text("Output Controls")
                    .size(TEXT_BASE)
                    .color(tokens.text_primary),
                column![
                    master_gain_ctrl,
                    labeled_slider(
                        "Balance",
                        bal_txt,
                        current.balance,
                        BALANCE_MIN,
                        BALANCE_MAX,
                        true,
                        disabled,
                        Some(0.0),
                        Some(1.0),
                        tokens,
                        Message::SetBalance,
                    ),
                ]
                .spacing(SM),
            ]
            .spacing(MD),
        )
        .height(Length::Fill),
    )
    .width(Length::Fixed(272.0))
    .height(Length::Fill)
    .padding(LG)
    .style(card_style(tokens));

    // --- Equalizer Card + Collapsible EQ Config Panel ---
    let eq_header = section_header(
        "Equalizer",
        None,
        Some(
            row![
                text(format!("{} bands", current.num_bands))
                    .size(TEXT_XS)
                    .font(MONO)
                    .color(tokens.text_muted),
                button(
                    text(if current.eq_on { "EQ ON" } else { "EQ OFF" })
                        .size(TEXT_XS)
                        .font(MONO),
                )
                .on_press_maybe(power_on.then_some(Message::ToggleEqOn))
                .style(chip_style(tokens, current.eq_on && power_on))
                .padding([6, 10]),
                button(
                    text(if eq_config_open {
                        "Hide EQ Config"
                    } else {
                        "EQ Config"
                    })
                    .size(TEXT_SM),
                )
                .on_press(Message::ToggleEqConfig)
                .style(toggle_action_btn_style(tokens, eq_config_open))
                .padding([6, 12]),
            ]
            .spacing(SM)
            .align_y(Alignment::Center)
            .into(),
        ),
        tokens,
    );

    let mut eq_col = column![eq_header].spacing(SM).height(Length::Fill);

    if eq_config_open {
        let band_chips = row(VALID_EQ_BAND_COUNTS
            .into_iter()
            .map(|n| {
                button(text(format!("{n}")).size(TEXT_XS).font(MONO))
                    .on_press_maybe(power_on.then_some(Message::SetBandCount(n)))
                    .style(chip_style(tokens, current.num_bands == n))
                    .padding([4, 8])
                    .into()
            })
            .collect::<Vec<_>>())
        .spacing(XS);

        let config_panel = container(
            row![
                column![
                    text("Band Count").size(TEXT_XS).color(tokens.text_muted),
                    band_chips,
                ]
                .spacing(XS),
                space::horizontal(),
                container(labeled_slider(
                    "Filter Q",
                    format!("{:.2}", current.filter_q),
                    current.filter_q,
                    FILTER_Q_MIN,
                    FILTER_Q_MAX,
                    false,
                    disabled,
                    Some(1.0),
                    Some(0.2),
                    tokens,
                    Message::SetFilterQ,
                ))
                .width(Length::Fixed(180.0)),
                button(text("Reset EQ").size(TEXT_SM))
                    .on_press_maybe(power_on.then_some(Message::RestoreEqDefaults))
                    .style(secondary_btn_style(tokens))
                    .padding([8, 12]),
            ]
            .spacing(LG)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding(MD)
        .style(secondary_surface_style(tokens));

        eq_col = eq_col.push(config_panel);
    }

    let eq_canvas = container(equalizer_view(
        &current.band_freqs,
        &current.band_gains,
        eq_resp_db,
        power_on,
        current.eq_on,
        tokens,
        Message::EqChanged,
    ))
    .width(Length::Fill)
    .height(Length::Fill);

    let eq_hint = text(if !power_on {
        "Processing is bypassed  ·  Click Bypassed or press Space to resume"
    } else if !current.eq_on {
        "Equalizer is off  ·  Click EQ OFF to enable"
    } else {
        "Drag points to adjust  ·  Double-click to reset  ·  Scroll for ±0.5 dB"
    })
    .size(TEXT_XS)
    .color(tokens.text_muted);

    eq_col = eq_col.push(eq_canvas).push(eq_hint);

    let eq_card = container(eq_col)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(LG)
        .style(card_style(tokens));

    let workspace = row![left_panel, eq_card].spacing(MD).height(Length::Fill);

    let mut page = column![top_bar].spacing(MD).height(Length::Fill);
    if show_spectrum {
        page = page.push(spectrum_view(
            spectrum_bands,
            power_on,
            hovered_eq_freq,
            tokens,
        ));
    }
    page.push(workspace).into()
}
