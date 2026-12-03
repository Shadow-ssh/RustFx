use iced::widget::{button, column, container, row, space, stack, text};
use iced::{Alignment, Element, Length};

use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SM};
use crate::ui::theme::styles::{app_bg_style, ghost_btn_style, notice_banner_style};
use crate::ui::theme::typography::{TEXT_SM, TEXT_XS};
use crate::ui::{Message, NavPage, StatusNotice};

use super::sidebar::sidebar_view;

#[allow(clippy::too_many_arguments)]
pub fn application_shell<'a>(
    active_page: NavPage,
    sidebar_compact: bool,
    auto_collapsed: bool,
    power_on: bool,
    status_note: Option<&'a StatusNotice>,
    tokens: ThemeTokens,
    page_content: Element<'a, Message>,
    modal_overlay: Option<Element<'a, Message>>,
    palette_overlay: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let sidebar = sidebar_view(
        active_page,
        sidebar_compact,
        auto_collapsed,
        power_on,
        tokens,
    );

    let mut main_col = column![]
        .spacing(MD)
        .width(Length::Fill)
        .height(Length::Fill);

    if let Some(note) = status_note {
        let text_color = if note.is_error {
            tokens.error
        } else {
            tokens.text_primary
        };
        let banner = container(
            row![
                text(&note.text).size(TEXT_SM).color(text_color),
                space::horizontal(),
                button(text("Dismiss").size(TEXT_XS))
                    .on_press(Message::DismissStatusNote)
                    .style(ghost_btn_style(tokens))
                    .padding([4, 8]),
            ]
            .spacing(SM)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(notice_banner_style(tokens, note.is_error));
        main_col = main_col.push(banner);
    }

    main_col = main_col.push(
        container(page_content)
            .width(Length::Fill)
            .height(Length::Fill),
    );

    let body = container(
        row![
            sidebar,
            container(main_col)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(LG),
        ]
        .width(Length::Fill)
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .style(app_bg_style(tokens));

    let mut layers: Vec<Element<'a, Message>> = vec![body.into()];
    if let Some(m) = modal_overlay {
        layers.push(m);
    }
    if let Some(p) = palette_overlay {
        layers.push(p);
    }
    stack(layers).into()
}
