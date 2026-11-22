use crate::app::shortcut_badge;
use iced::{
    Background, Color, Element, Fill, Theme,
    widget::{Space, button, column, container, row, rule, text},
};

pub fn view<Message: Clone + 'static>(
    tabs: impl IntoIterator<Item = (&'static str, bool, Message)>,
    show_shortcuts: bool,
) -> Element<'static, Message> {
    let mut tabs = row(tabs.into_iter().map(|(label, active, message)| {
        let underline =
            container(Space::new())
                .height(2)
                .width(Fill)
                .style(move |theme: &Theme| container::Style {
                    background: active.then(|| Background::Color(theme.palette().primary)),
                    ..container::Style::default()
                });
        button(column![text(label).size(13), underline].spacing(7))
            .width(105)
            .padding([5, 9])
            .style(move |theme, status| {
                let mut style = button::text(theme, status);
                style.text_color = if active {
                    theme.palette().text
                } else {
                    Color::from_rgb8(169, 167, 180)
                };
                if status == button::Status::Hovered {
                    style.background = Some(Background::Color(Color::from_rgb8(27, 27, 33)));
                }
                style
            })
            .on_press(message)
            .into()
    }))
    .spacing(3)
    .align_y(iced::Center)
    .width(Fill);
    if show_shortcuts {
        tabs = tabs
            .push(Space::new().width(Fill))
            .push(shortcut_badge("Ctrl+Tab", true));
    }
    column![tabs, rule::horizontal(1)].into()
}
