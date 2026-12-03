use iced::widget::{button, column, container, mouse_area, row, space, text, text_input};
use iced::{Alignment, Element, Length};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{MD, SM, XL};
use crate::ui::theme::styles::{
    danger_btn_style, input_style, modal_backdrop_style, panel_style, primary_btn_style,
    secondary_btn_style,
};
use crate::ui::theme::typography::{TEXT_BASE, TEXT_LG, TEXT_SM};
use crate::ui::{Message, PresetModal};

pub const MODAL_INPUT_ID: &str = "preset_modal_input";

fn input_modal<'a>(
    title: &'a str,
    confirm_label: &'a str,
    val: &'a str,
    error: Option<&'a str>,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let mut col = column![
        text(title).size(TEXT_LG).color(tokens.text_primary),
        text_input("Preset name", val)
            .id(MODAL_INPUT_ID)
            .on_input(Message::ModalInputChanged)
            .on_submit(Message::ModalConfirm)
            .style(input_style(tokens))
            .padding(10),
    ]
    .spacing(MD);

    if let Some(err) = error {
        col = col.push(text(err).size(TEXT_SM).color(tokens.error));
    }

    col = col.push(
        row![
            space::horizontal(),
            button(text("Cancel").size(TEXT_BASE))
                .on_press(Message::ModalCancel)
                .style(secondary_btn_style(tokens))
                .padding([8, 14]),
            button(text(confirm_label).size(TEXT_BASE))
                .on_press(Message::ModalConfirm)
                .style(primary_btn_style(tokens))
                .padding([8, 14]),
        ]
        .spacing(SM),
    );

    col.into()
}

pub fn preset_modal_dialog<'a>(
    modal: &'a PresetModal,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let content: Element<'a, Message> = match modal {
        PresetModal::SaveNew { input, error } => {
            input_modal("Save preset", "Save", input, error.as_deref(), tokens)
        }
        PresetModal::Rename { input, error, .. } => {
            input_modal("Rename preset", "Rename", input, error.as_deref(), tokens)
        }
        PresetModal::ConfirmDelete(target_name) => column![
            text("Delete preset")
                .size(TEXT_LG)
                .color(tokens.text_primary),
            text(format!("Delete \"{target_name}\"? This cannot be undone."))
                .size(TEXT_BASE)
                .color(tokens.text_secondary),
            row![
                space::horizontal(),
                button(text("Cancel").size(TEXT_BASE))
                    .on_press(Message::ModalCancel)
                    .style(secondary_btn_style(tokens))
                    .padding([8, 14]),
                button(text("Delete").size(TEXT_BASE))
                    .on_press(Message::ModalConfirm)
                    .style(danger_btn_style(tokens))
                    .padding([8, 14]),
            ]
            .spacing(SM),
        ]
        .spacing(MD)
        .into(),
    };

    let dialog = mouse_area(
        container(content)
            .width(Length::Fixed(380.0))
            .padding(XL)
            .style(panel_style(tokens)),
    )
    .on_press(Message::Noop);

    mouse_area(
        container(dialog)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(modal_backdrop_style(tokens)),
    )
    .on_press(Message::ModalCancel)
    .into()
}
