use iced::widget::{column, row, space, text};
use iced::{Alignment, Element};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::XS;
use crate::ui::theme::typography::{TEXT_LG, TEXT_SM};

pub fn section_header<'a, Message: 'a>(
    title: &'a str,
    subtitle: Option<&'a str>,
    right_slot: Option<Element<'a, Message>>,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let left: Element<'a, Message> = if let Some(sub) = subtitle {
        column![
            text(title).size(TEXT_LG).color(tokens.text_primary),
            text(sub).size(TEXT_SM).color(tokens.text_muted),
        ]
        .spacing(XS)
        .into()
    } else {
        text(title).size(TEXT_LG).color(tokens.text_primary).into()
    };

    let mut r = row![left, space::horizontal()].align_y(Alignment::Center);
    if let Some(right) = right_slot {
        r = r.push(right);
    }
    r.into()
}
