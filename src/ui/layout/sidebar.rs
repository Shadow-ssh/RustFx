use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length};

use crate::ui::components::brand::brand_mark;
use crate::ui::components::navigation_item::{NavIcon, nav_icon_only, nav_item};
use crate::ui::theme::colors::ThemeTokens;
use crate::ui::theme::spacing::{LG, MD, SIDEBAR_COMPACT, SIDEBAR_EXPANDED, XS};
use crate::ui::theme::styles::{
    divider_style, ghost_btn_style, secondary_btn_style, sidebar_style,
};
use crate::ui::theme::typography::{MONO, TEXT_XS};
use crate::ui::{Message, NavPage};

pub fn sidebar_view<'a>(
    active_page: NavPage,
    compact: bool,
    auto_collapsed: bool,
    power_on: bool,
    tokens: ThemeTokens,
) -> Element<'a, Message> {
    let width = if compact {
        SIDEBAR_COMPACT
    } else {
        SIDEBAR_EXPANDED
    };

    let brand_row: Element<'a, Message> = if compact {
        container(brand_mark(power_on, true, tokens))
            .width(Length::Fill)
            .align_x(Alignment::Center)
            .into()
    } else {
        let mut r = row![brand_mark(power_on, false, tokens), space::horizontal(),]
            .align_y(Alignment::Center);
        if !auto_collapsed {
            r = r.push(
                button(nav_icon_only(NavIcon::Collapse, tokens.text_muted))
                    .on_press(Message::ToggleSidebar)
                    .style(ghost_btn_style(tokens))
                    .padding(4),
            );
        }
        r.into()
    };

    let primary_nav = column![
        nav_item(
            "Audio",
            Some("Ctrl+1"),
            NavIcon::Audio,
            active_page == NavPage::Audio,
            compact,
            tokens,
            Message::Navigate(NavPage::Audio),
        ),
        nav_item(
            "Presets",
            Some("Ctrl+2"),
            NavIcon::Presets,
            active_page == NavPage::Presets,
            compact,
            tokens,
            Message::Navigate(NavPage::Presets),
        ),
        nav_item(
            "Devices",
            Some("Ctrl+3"),
            NavIcon::Devices,
            active_page == NavPage::Devices,
            compact,
            tokens,
            Message::Navigate(NavPage::Devices),
        ),
        nav_item(
            "Settings",
            Some("Ctrl+4"),
            NavIcon::Settings,
            active_page == NavPage::Settings,
            compact,
            tokens,
            Message::Navigate(NavPage::Settings),
        ),
    ]
    .spacing(XS);

    let mut content = column![brand_row, primary_nav, space::vertical()]
        .spacing(LG)
        .height(Length::Fill);

    if !compact {
        content = content.push(
            button(
                row![
                    text("Commands").size(TEXT_XS).color(tokens.text_secondary),
                    space::horizontal(),
                    text("Ctrl+K")
                        .size(TEXT_XS)
                        .font(MONO)
                        .color(tokens.text_muted),
                ]
                .align_y(Alignment::Center),
            )
            .on_press(Message::PaletteOpen)
            .style(secondary_btn_style(tokens))
            .width(Length::Fill)
            .padding([8, 12]),
        );
    }

    if compact && !auto_collapsed {
        content = content.push(
            button(
                container(nav_icon_only(NavIcon::Expand, tokens.text_secondary))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
            )
            .on_press(Message::ToggleSidebar)
            .style(ghost_btn_style(tokens))
            .width(Length::Fill)
            .padding([8, 8]),
        );
    }

    let sidebar_body = container(content)
        .width(Length::Fixed(width - 1.0))
        .height(Length::Fill)
        .padding(if compact { MD } else { LG })
        .style(sidebar_style(tokens));

    let right_border = container(text(""))
        .width(Length::Fixed(1.0))
        .height(Length::Fill)
        .style(divider_style(tokens));

    row![sidebar_body, right_border]
        .width(Length::Fixed(width))
        .height(Length::Fill)
        .into()
}
