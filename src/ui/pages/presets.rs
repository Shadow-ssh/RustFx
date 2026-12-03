use iced::widget::{
    button, column, container, row, scrollable, space, text, text_editor, text_input,
};
use iced::{Alignment, Element, Length};

use crate::presets::Preset;
use crate::ui::components::section_header::section_header;
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SM, XS};
use crate::ui::theme::styles::{
    card_style, chip_style, danger_btn_style, editor_style, input_style, panel_style,
    primary_btn_style, secondary_btn_style, toggle_action_btn_style,
};
use crate::ui::theme::typography::{MONO, TEXT_BASE, TEXT_SM, TEXT_XS};
use crate::ui::{Message, PresetFilter};

#[allow(clippy::too_many_arguments)]
pub fn presets_page<'a>(
    presets: &'a [Preset],
    current: &'a Preset,
    query: &'a str,
    filter: PresetFilter,
    import_open: bool,
    import_editor: &'a text_editor::Content,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let active_preset_name = current.name.as_str();
    let header = section_header(
        "Presets",
        Some("Manage built-in and user-created audio profiles"),
        Some(
            row![
                button(text("Import").size(TEXT_SM))
                    .on_press(Message::ToggleImportPanel)
                    .style(secondary_btn_style(tokens))
                    .padding([8, 12]),
                button(text("Save As").size(TEXT_SM))
                    .on_press(Message::OpenSaveModal)
                    .style(primary_btn_style(tokens))
                    .padding([8, 12]),
            ]
            .spacing(SM)
            .into(),
        ),
        tokens,
    );

    let filter_bar = row![
        text_input("Search presets", query)
            .on_input(Message::PresetsPageQueryChanged)
            .style(input_style(tokens))
            .width(Length::Fixed(280.0))
            .padding(8),
        row![
            button(text("All").size(TEXT_SM))
                .on_press(Message::SetPresetFilter(PresetFilter::All))
                .style(chip_style(tokens, filter == PresetFilter::All))
                .padding([6, 12]),
            button(text("Built-in").size(TEXT_SM))
                .on_press(Message::SetPresetFilter(PresetFilter::Factory))
                .style(chip_style(tokens, filter == PresetFilter::Factory))
                .padding([6, 12]),
            button(text("User").size(TEXT_SM))
                .on_press(Message::SetPresetFilter(PresetFilter::User))
                .style(chip_style(tokens, filter == PresetFilter::User))
                .padding([6, 12]),
        ]
        .spacing(XS),
        space::horizontal(),
        text(format!("Active: {active_preset_name}"))
            .size(TEXT_SM)
            .font(MONO)
            .color(tokens.text_secondary),
    ]
    .spacing(MD)
    .align_y(Alignment::Center);

    let mut page = column![header, filter_bar].spacing(MD).height(Length::Fill);

    if import_open {
        page = page.push(
            container(
                column![
                    text(
                        "Paste preset JSON or multi-line AutoEq profile (GraphicEQ / ParametricEQ)"
                    )
                    .size(TEXT_SM)
                    .color(tokens.text_secondary),
                    text_editor(import_editor)
                        .placeholder("Paste JSON or AutoEq text here...")
                        .on_action(Message::ImportEditorAction)
                        .style(editor_style(tokens))
                        .font(MONO)
                        .size(TEXT_XS)
                        .height(Length::Fixed(110.0))
                        .padding(8),
                    row![
                        space::horizontal(),
                        button(text("Cancel").size(TEXT_SM))
                            .on_press(Message::ToggleImportPanel)
                            .style(secondary_btn_style(tokens))
                            .padding([8, 12]),
                        button(text("Import").size(TEXT_SM))
                            .on_press(Message::ImportJsonSubmit)
                            .style(primary_btn_style(tokens))
                            .padding([8, 14]),
                    ]
                    .spacing(SM)
                    .align_y(Alignment::Center),
                ]
                .spacing(SM),
            )
            .width(Length::Fill)
            .padding(MD)
            .style(panel_style(tokens)),
        );
    }

    let q = query.trim().to_lowercase();
    let rows: Vec<Element<'a, Message>> = presets
        .iter()
        .filter(|p| {
            let matches_filter = match filter {
                PresetFilter::All => true,
                PresetFilter::Factory => p.is_factory,
                PresetFilter::User => !p.is_factory,
            };
            let matches_q = q.is_empty() || p.name.to_lowercase().contains(&q);
            matches_filter && matches_q
        })
        .map(|p| {
            let is_active = p.name == active_preset_name;
            let badge = if p.is_factory { "Built-in" } else { "User" };
            let mut actions = row![
                button(text(if is_active { "Active" } else { "Activate" }).size(TEXT_XS))
                    .on_press_maybe((!is_active).then_some(Message::SelectPreset(p.name.clone())))
                    .style(toggle_action_btn_style(tokens, is_active))
                    .padding([6, 12]),
                button(text("Duplicate").size(TEXT_XS))
                    .on_press(Message::DuplicatePreset(p.name.clone()))
                    .style(secondary_btn_style(tokens))
                    .padding([6, 10]),
                button(text("Export").size(TEXT_XS))
                    .on_press(Message::ExportPreset(p.name.clone()))
                    .style(secondary_btn_style(tokens))
                    .padding([6, 10]),
            ]
            .spacing(XS)
            .align_y(Alignment::Center);

            if !p.is_factory {
                actions = actions.push(
                    button(text("Rename").size(TEXT_XS))
                        .on_press(Message::OpenRenameModalFor(p.name.clone()))
                        .style(secondary_btn_style(tokens))
                        .padding([6, 10]),
                );
                actions = actions.push(
                    button(text("Delete").size(TEXT_XS))
                        .on_press(Message::OpenDeleteModalFor(p.name.clone()))
                        .style(danger_btn_style(tokens))
                        .padding([6, 10]),
                );
            }

            let meta = format!(
                "{badge}  |  {} bands  |  Master {:+.1} dB",
                if is_active {
                    current.num_bands
                } else {
                    p.num_bands
                },
                if is_active {
                    current.master_gain
                } else {
                    p.master_gain
                }
            );

            container(
                row![
                    column![
                        text(&p.name).size(TEXT_BASE).color(tokens.text_primary),
                        text(meta).size(TEXT_XS).font(MONO).color(tokens.text_muted),
                    ]
                    .spacing(XS),
                    space::horizontal(),
                    actions,
                ]
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding(MD)
            .style(card_style(tokens))
            .into()
        })
        .collect();

    let list_body: Element<'a, Message> = if rows.is_empty() {
        container(
            text("No presets match your search")
                .size(TEXT_BASE)
                .color(tokens.text_muted),
        )
        .padding(LG)
        .into()
    } else {
        scrollable(column(rows).spacing(SM))
            .height(Length::Fill)
            .into()
    };

    page = page.push(list_body);
    page.into()
}
