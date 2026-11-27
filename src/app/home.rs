use super::*;
use iced::widget::{column, grid, responsive};

impl App {
    pub(super) fn home(&self) -> Element<'_, Message> {
        responsive(|size| self.home_layout(size.width)).into()
    }

    fn home_layout(&self, width: f32) -> Element<'_, Message> {
        let wide = width >= 980.0;
        let main_width = if wide { width - 300.0 } else { width };
        let columns = if main_width >= 720.0 {
            3
        } else if main_width >= 480.0 {
            2
        } else {
            1
        };
        let current = self.practice.section();
        let game = self.practice.game();
        let header = row![
            crate::beacon::heading("Home", 27, self.landing),
            Space::new().width(Fill),
            button(
                text(if self.editing_pins {
                    "Done"
                } else {
                    "Customize pins"
                })
                .size(13)
            )
            .padding([8, 12])
            .style(control_button)
            .on_press(Message::EditPins),
        ]
        .align_y(iced::Center);
        if self.editing_pins {
            return column![header, self.pin_editor()].spacing(24).into();
        }
        let resume = container(
            column![
                row![
                    text(game.to_string()).size(26).width(Fill),
                    button(text("Switch game").size(13))
                        .style(control_button)
                        .on_press_maybe(
                            self.practice
                                .can_switch_game()
                                .then_some(Message::ChooseGame)
                        ),
                ]
                .align_y(iced::Center)
                .spacing(12),
                row![
                    text(current.description())
                        .size(14)
                        .color(Color::from_rgb8(185, 177, 196))
                        .width(Fill),
                    button(text(format!("Continue {}", current.label())).size(14))
                        .padding([10, 16])
                        .on_press(Message::Action(palette::Action::Feature(current))),
                ]
                .align_y(iced::Center)
                .spacing(16)
                .wrap(),
            ]
            .spacing(20),
        )
        .padding(20)
        .width(Fill)
        .style(home_surface);

        let features = grid(
            [
                Section::Player,
                Section::Target,
                Section::Travel,
                Section::Items,
                Section::Events,
                Section::Utility,
            ]
            .into_iter()
            .filter(|section| section.available(game))
            .map(|section| self.feature_card(section)),
        )
        .columns(columns)
        .height(iced::Shrink)
        .spacing(12);
        let primary = column![resume, text("Practice").size(18), features]
            .spacing(18)
            .width(Fill);
        let mut tools = column![text("Tools").size(18)].spacing(6);
        for section in [Section::AttachOptions, Section::Diagnostics, Section::Help]
            .into_iter()
            .filter(|section| section.available(game))
        {
            tools = tools.push(
                button(
                    column![
                        text(section.label()).size(15),
                        text(section.description())
                            .size(12)
                            .color(Color::from_rgb8(185, 177, 196)),
                    ]
                    .spacing(5),
                )
                .padding([12, 8])
                .width(Fill)
                .style(|theme, status| list_button(theme, status, false))
                .on_press(Message::Action(palette::Action::Feature(section))),
            );
        }
        let secondary = column![
            self.connection_card(),
            container(tools).padding(16).width(Fill).style(home_surface),
        ]
        .spacing(16);
        let body: Element<'_, Message> = if wide {
            row![primary, secondary.width(280)].spacing(20).into()
        } else {
            column![primary, secondary.width(Fill)].spacing(20).into()
        };
        column![header, body].spacing(24).width(Fill).into()
    }

    fn feature_card(&self, section: Section) -> Element<'_, Message> {
        container(
            column![
                button(
                    column![
                        text(section.label()).size(19),
                        text(section.description())
                            .size(13)
                            .color(Color::from_rgb8(185, 177, 196)),
                    ]
                    .spacing(8)
                )
                .height(Fill)
                .width(Fill)
                .padding([16, 16])
                .style(|theme, status| list_button(theme, status, false))
                .on_press(Message::Action(palette::Action::Feature(section))),
                row![
                    Space::new().width(Fill),
                    button(
                        text(if self.sidebar.contains(section) {
                            "Unpin"
                        } else {
                            "Pin"
                        })
                        .size(12)
                    )
                    .padding([6, 12])
                    .style(button::text)
                    .on_press(Message::Sidebar(Edit::Toggle(section))),
                ],
            ]
            .spacing(2),
        )
        .padding(4)
        .height(140)
        .width(Fill)
        .style(home_surface)
        .into()
    }

    fn connection_card(&self) -> Element<'_, Message> {
        let (connection, connecting) = self.practice.connection_state();
        let status = if connecting {
            "Attaching…"
        } else if connection.is_some() {
            "Attached"
        } else if self.practice.is_scanning() {
            "Scanning…"
        } else {
            "Not attached"
        };
        let mut card = column![
            row![
                text("Connection").size(18).width(Fill),
                text(status).size(12).color(if connection.is_some() {
                    Color::from_rgb8(143, 212, 177)
                } else {
                    Color::from_rgb8(185, 177, 196)
                }),
            ]
            .spacing(12)
            .align_y(iced::Center),
        ]
        .spacing(16);
        if let Some(connection) = connection {
            card = card.push(text(connection).size(13)).push(
                button(text("Detach").size(13))
                    .style(control_button)
                    .on_press(Message::Action(palette::Action::Detach)),
            );
        } else {
            let processes: Vec<_> = self.practice.processes().collect();
            if processes.is_empty() {
                card = card.push(
                    text(if self.practice.scan_completed() {
                        "No matching game found. Start the game and scan again."
                    } else {
                        "Scan for a running game to attach."
                    })
                    .size(13)
                    .color(Color::from_rgb8(185, 177, 196)),
                );
            }
            for (pid, label) in processes {
                card = card.push(
                    column![
                        text(label).size(13),
                        button(text("Attach").size(13))
                            .style(control_button)
                            .on_press_maybe(
                                (!connecting)
                                    .then_some(Message::Action(palette::Action::Attach(pid)))
                            ),
                    ]
                    .spacing(8),
                );
            }
            card = card.push(
                button(
                    text(if self.practice.is_scanning() {
                        "Scanning…"
                    } else {
                        "Scan"
                    })
                    .size(13),
                )
                .padding([8, 12])
                .style(control_button)
                .on_press_maybe(
                    (!connecting && !self.practice.is_scanning())
                        .then_some(Message::Practice(practice::Message::Scan)),
                ),
            );
        }
        container(card)
            .padding(20)
            .width(Fill)
            .style(home_surface)
            .into()
    }

    fn pin_editor(&self) -> Element<'_, Message> {
        let mut pins = column![text("Practice pins").size(18)].spacing(12);
        for (index, &section) in self.sidebar.pins().iter().enumerate() {
            pins = pins.push(
                row![
                    text(section.label()).size(15).width(Fill),
                    button(text("Unpin").size(13))
                        .style(control_button)
                        .on_press(Message::Sidebar(Edit::Toggle(section))),
                    button("↑").style(control_button).on_press_maybe(
                        (index > 0).then_some(Message::Sidebar(Edit::Move(section, -1)))
                    ),
                    button("↓").style(control_button).on_press_maybe(
                        (index + 1 < self.sidebar.pins().len())
                            .then_some(Message::Sidebar(Edit::Move(section, 1)))
                    ),
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
        if self.sidebar.pins().is_empty() {
            pins = pins.push(text("No pinned features.").size(14));
        }
        container(pins)
            .padding(20)
            .width(Fill)
            .style(home_surface)
            .into()
    }
}

fn home_surface(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgb8(19, 18, 22).into()),
        border: Border {
            radius: 12.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}
