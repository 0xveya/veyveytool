use super::*;
use clap::ValueEnum;
use iced::widget::{column, responsive};

impl App {
    pub(super) fn settings(&self) -> Element<'_, Message> {
        responsive(|size| self.settings_layout(size.width)).into()
    }

    fn settings_layout(&self, width: f32) -> Element<'_, Message> {
        let themes = row(Appearance::ALL.map(|appearance| {
            let selected = self.appearance == appearance;
            button(
                column![
                    container(Space::new().height(4))
                        .width(Fill)
                        .style(move |_| container::Style {
                            background: Some(appearance.theme().palette().primary.into()),
                            border: Border {
                                radius: 2.0.into(),
                                ..Border::default()
                            },
                            ..container::Style::default()
                        }),
                    row![
                        text(appearance.label()).size(15).width(Fill),
                        text(if selected { "✓" } else { "" }).size(15)
                    ],
                ]
                .spacing(14),
            )
            .width(Fill)
            .padding(14)
            .style(move |theme, status| list_button(theme, status, selected))
            .on_press(Message::Action(palette::Action::Theme(appearance)))
            .into()
        }))
        .spacing(8);
        let appearance = section(
            "Appearance",
            column![text("Accent color").size(14), themes].spacing(16),
            self.settings_landing
                .filter(|_| self.settings_section == Some("Appearance")),
        );
        let mut navigation = column![
            shortcut("Command palette", "Ctrl+K"),
            shortcut("Back / forward", "Ctrl+O / Ctrl+I"),
            shortcut("Search jump history", "Ctrl+Shift+K"),
            shortcut("Return from Settings", "Esc"),
            shortcut("Theme picker", "F12")
        ]
        .spacing(0);
        for &tab in Tab::value_variants() {
            if let Some(binding) = self.bindings.for_tab(tab) {
                navigation = navigation.push(shortcut(tab.label(), binding.to_string()));
            }
        }
        let navigation = section(
            "Navigation",
            navigation,
            self.settings_landing
                .filter(|_| self.settings_section == Some("Navigation")),
        );
        let practice = section(
            "Practice",
            column![
                shortcut("Find in feature", "Ctrl+F"),
                shortcut("Find from workspace", "/"),
                shortcut("Open a pinned feature", "Ctrl+1–9"),
                shortcut("Practice tabs", "Alt+Shift+1–9"),
                shortcut("Previous / next section", "Ctrl+PgUp / PgDn"),
                shortcut("Switch feature tabs", "Ctrl+Tab"),
                shortcut("Next / previous pane", "Ctrl+F6 / Ctrl+Shift+F6"),
                shortcut("Switch browser panes", "F6"),
                shortcut("Cancel dragging", "Esc"),
                shortcut("Help", "F1"),
            ]
            .spacing(0),
            self.settings_landing
                .filter(|_| self.settings_section == Some("Practice")),
        );
        let left = column![appearance, navigation].spacing(16).width(Fill);
        let sections: Element<'_, Message> = if width >= 850.0 {
            row![left, container(practice).width(Fill)]
                .spacing(20)
                .into()
        } else {
            column![left, practice].spacing(16).into()
        };
        column![
            crate::beacon::heading("Settings", 27, self.landing),
            sections,
            text("Change navigation shortcuts with veyveytool keybind.")
                .size(12)
                .color(Color::from_rgb8(185, 177, 196)),
        ]
        .spacing(24)
        .width(Fill)
        .max_width(1120)
        .into()
    }
}

fn shortcut<'a>(label: &'a str, binding: impl Into<String>) -> Element<'a, Message> {
    container(
        row![
            text(label).size(14).width(Fill),
            shortcut_badge(binding.into(), false)
        ]
        .spacing(20)
        .align_y(iced::Center),
    )
    .padding([11, 0])
    .width(Fill)
    .into()
}

fn section<'a>(
    title: &'static str,
    content: impl Into<Element<'a, Message>>,
    started: Option<std::time::Instant>,
) -> Element<'a, Message> {
    crate::beacon::flash(
        container(column![text(title).size(18), content.into()].spacing(18))
            .id(format!("settings-{title}"))
            .padding(20)
            .width(Fill)
            .style(|_| container::Style {
                background: Some(Color::from_rgb8(19, 18, 22).into()),
                border: Border {
                    radius: 12.0.into(),
                    ..Border::default()
                },
                ..container::Style::default()
            }),
        started,
    )
}
