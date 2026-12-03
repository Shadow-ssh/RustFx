use iced::widget::{container, row, text};
use iced::{Alignment, Background, Border, Element, Length};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::SM;
use crate::ui::theme::typography::{MONO, TEXT_XS};

pub fn status_indicator<'a, Message: 'a>(
    power_on: bool,
    label: &'a str,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let dot_color = if power_on {
        tokens.success
    } else {
        tokens.text_muted
    };

    let dot = container(text(""))
        .width(Length::Fixed(7.0))
        .height(Length::Fixed(7.0))
        .style(move |_| container::Style {
            background: Some(Background::Color(dot_color)),
            border: Border {
                radius: 4.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

    container(
        row![
            dot,
            text(label).size(TEXT_XS).font(MONO).color(if power_on {
                tokens.text_secondary
            } else {
                tokens.text_muted
            }),
        ]
        .spacing(SM)
        .align_y(Alignment::Center),
    )
    .padding([4, 4])
    .into()
}
