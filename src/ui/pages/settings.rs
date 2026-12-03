use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length};

use crate::presets::{AppSettings, ThemeMode, config_dir};
use crate::ui::Message;
use crate::ui::components::section_header::section_header;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, XS};
use crate::ui::theme::styles::{card_style, chip_style};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_SM, TEXT_XS};

pub fn settings_page<'a>(settings: &'a AppSettings, tokens: ThemeTokens) -> Element<'a, Message> {
    let header = section_header("Settings", None, None, tokens);

    let theme_chips = row(ThemeMode::ALL.into_iter().map(|mode| {
        button(text(mode.label()).size(TEXT_SM))
            .on_press(Message::SetThemeMode(mode))
            .style(chip_style(tokens, settings.theme_mode == mode))
            .padding([6, 14])
            .into()
    }))
    .spacing(XS);

    let appearance_card = container(
        column![
            text("Appearance")
                .size(TEXT_BASE)
                .color(tokens.text_primary),
            setting_row(
                "Theme",
                "Choose Dark, Light, or follow desktop theme",
                theme_chips.into(),
                tokens,
            ),
            setting_row(
                "Spectrum Analyzer",
                "Show real-time FFT spectrum on the Audio page",
                toggle_btn(
                    settings.show_spectrum,
                    "Shown",
                    "Hidden",
                    Message::ToggleShowSpectrum,
                    tokens,
                ),
                tokens,
            ),
        ]
        .spacing(MD),
    )
    .width(Length::Fill)
    .padding(LG)
    .style(card_style(tokens));

    let behavior_card = container(
        column![
            text("Behavior").size(TEXT_BASE).color(tokens.text_primary),
            setting_row(
                "Close to Tray",
                "Minimize to system tray instead of exiting when closing the window",
                toggle_btn(
                    settings.close_to_tray,
                    "On",
                    "Off",
                    Message::ToggleCloseToTray,
                    tokens,
                ),
                tokens,
            ),
            setting_row(
                "Start Bypassed",
                "Launch with audio processing turned off",
                toggle_btn(
                    settings.start_bypassed,
                    "On",
                    "Off",
                    Message::ToggleStartBypassed,
                    tokens,
                ),
                tokens,
            ),
        ]
        .spacing(MD),
    )
    .width(Length::Fill)
    .padding(LG)
    .style(card_style(tokens));

    let audio_perf_card = container(
        column![
            text("Audio & Performance")
                .size(TEXT_BASE)
                .color(tokens.text_primary),
            setting_row(
                "Output Limiter",
                "Soft-limit peaks above 0.99 to prevent downstream clipping",
                toggle_btn(
                    settings.limiter_enabled,
                    "On (0.99)",
                    "Off",
                    Message::ToggleLimiter,
                    tokens,
                ),
                tokens,
            ),
            setting_row(
                "Visualizer Rate",
                "Limit spectrum redraw frequency when audio is active",
                row![
                    button(text("30 fps").size(TEXT_XS).font(MONO))
                        .on_press(Message::SetVisualizerFps(30))
                        .style(chip_style(tokens, settings.visualizer_fps == 30))
                        .padding([6, 10]),
                    button(text("60 fps").size(TEXT_XS).font(MONO))
                        .on_press(Message::SetVisualizerFps(60))
                        .style(chip_style(tokens, settings.visualizer_fps != 30))
                        .padding([6, 10]),
                ]
                .spacing(XS)
                .into(),
                tokens,
            ),
            setting_row(
                "Config Directory",
                "Stores settings.json and user presets",
                text(config_dir().display().to_string())
                    .size(TEXT_XS)
                    .font(MONO)
                    .color(tokens.text_muted)
                    .into(),
                tokens,
            ),
        ]
        .spacing(MD),
    )
    .width(Length::Fill)
    .padding(LG)
    .style(card_style(tokens));

    let about_card = container(
        column![
            text("Shortcuts & About")
                .size(TEXT_BASE)
                .color(tokens.text_primary),
            setting_row(
                "Keyboard Shortcuts",
                "Space / Ctrl+Space: Power  ·  Ctrl+K: Commands  ·  Ctrl+1..4: Pages  ·  Ctrl+B: Sidebar  ·  Ctrl+S: Save  ·  Ctrl+Shift+A: A/B  ·  Ctrl+Q: Quit",
                text("").size(TEXT_XS).into(),
                tokens,
            ),
            setting_row(
                "RustFx",
                "Native Linux PipeWire audio enhancer & parametric equalizer (GPL-3.0)",
                text(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .size(TEXT_XS)
                    .font(MONO)
                    .color(tokens.text_muted)
                    .into(),
                tokens,
            ),
        ]
        .spacing(MD),
    )
    .width(Length::Fill)
    .padding(LG)
    .style(card_style(tokens));

    column![
        header,
        scrollable(
            column![appearance_card, behavior_card, audio_perf_card, about_card]
                .spacing(MD)
                .width(Length::Fill),
        )
        .height(Length::Fill),
    ]
    .spacing(MD)
    .height(Length::Fill)
    .into()
}

fn setting_row<'a>(
    title: &'a str,
    desc: &'a str,
    control: Element<'a, Message>,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    row![
        column![
            text(title).size(TEXT_SM).color(tokens.text_primary),
            text(desc).size(TEXT_XS).color(tokens.text_muted),
        ]
        .spacing(XS),
        space::horizontal(),
        control,
    ]
    .align_y(Alignment::Center)
    .into()
}

fn toggle_btn<'a>(
    active: bool,
    on_lbl: &'a str,
    off_lbl: &'a str,
    msg: Message,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    button(text(if active { on_lbl } else { off_lbl }).size(TEXT_XS))
        .on_press(msg)
        .style(chip_style(tokens, active))
        .padding([6, 12])
        .into()
}
