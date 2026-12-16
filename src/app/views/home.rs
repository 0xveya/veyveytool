use super::*;

impl Desktop {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let sidebar = self.sidebar_width(window);
        let available = f32::from(window.viewport_size().width) - sidebar - 32.;
        let wide = available >= 820.;
        let main_width = if wide { available - 296. } else { available };
        let columns = if main_width >= 720. {
            3
        } else if main_width >= 440. {
            2
        } else {
            1
        };
        let card_width = ((main_width - (columns - 1) as f32 * 12.) / columns as f32).max(120.);
        let header = page_header()
            .child(page_title("Home"))
            .child(div().flex_1())
            .child(
                self.button(
                    "edit-pins",
                    if self.editing_pins {
                        "Done"
                    } else {
                        "Customize pins"
                    },
                    Action::EditPins,
                    true,
                    cx,
                )
                .ghost()
                .tooltip("Pinned features appear in the sidebar and get Ctrl+1–9 shortcuts")
                .when(!self.editing_pins, |s| s.icon(icon("pin"))),
            );
        let mut page = column().gap_5().p_4();
        if self.editing_pins {
            let mut list = card().gap_1().p_2().max_w(px(640.));
            for section in Section::ALL
                .into_iter()
                .filter(|s| s.available(context.game))
            {
                let pinned = self.pins.contains(section);
                list = list.child(
                    row()
                        .h(px(44.))
                        .gap_3()
                        .px_2()
                        .rounded_md()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .child(icon(section_icon(section)))
                        .child(label(section.label()).flex_1())
                        .child(
                            self.icon_button(
                                format!("up-{section:?}"),
                                "arrow-up",
                                "Move up",
                                Action::Pin(PinEdit::Move(section, -1)),
                                pinned,
                                cx,
                            )
                            .small(),
                        )
                        .child(
                            self.icon_button(
                                format!("down-{section:?}"),
                                "arrow-down",
                                "Move down",
                                Action::Pin(PinEdit::Move(section, 1)),
                                pinned,
                                cx,
                            )
                            .small(),
                        )
                        .child(
                            Switch::new(SharedString::from(format!("edit-{section:?}")))
                                .small()
                                .accessibility_label(format!("Pin {}", section.label()))
                                .checked(pinned)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.action(Action::Pin(PinEdit::Toggle(section)), window, cx)
                                })),
                        ),
                );
            }
            page = page.child(list);
        } else {
            let hero = card()
                .p_5()
                .gap_4()
                .child(
                    row()
                        .gap_3()
                        .child(
                            column().flex_1().child(
                                label(context.game.to_string())
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                        )
                        .child(
                            self.button(
                                "choose-game",
                                "Switch game",
                                Action::GamePicker,
                                self.snapshot.connection.is_none() && self.pending.is_none(),
                                cx,
                            )
                            .when(self.snapshot.connection.is_some(), |s| {
                                s.tooltip("Detach to switch games")
                            }),
                        ),
                )
                .child(
                    row().child(
                        self.button(
                            "continue",
                            format!("Continue {}", context.section.label()),
                            Action::Go(Destination::Tab(Tab::Practice)),
                            true,
                            cx,
                        )
                        .primary(),
                    ),
                );
            let mut cards = div().flex().flex_wrap().gap_3();
            for section in [
                Section::Player,
                Section::Target,
                Section::Travel,
                Section::Items,
                Section::Events,
                Section::Utility,
            ]
            .into_iter()
            .filter(|s| s.available(context.game))
            {
                let pinned = self.pins.contains(section);
                cards = cards.child(
                    div()
                        .id(SharedString::from(format!("feature-{section:?}")))
                        .group("feature-card")
                        .relative()
                        .w(px(card_width))
                        .flex()
                        .flex_col()
                        .p_4()
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .rounded_lg()
                        .cursor_pointer()
                        .hover(|s| s.border_color(rgb(BORDER_STRONG)).bg(rgb(HOVER)))
                        .role(Role::Button)
                        .aria_label(section.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(Action::Go(Destination::Feature(section)), window, cx)
                        }))
                        .child(
                            row()
                                .gap_2()
                                .child(icon(section_icon(section)))
                                .child(label(section.label()).font_weight(FontWeight::MEDIUM))
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .opacity(0.)
                                        .group_hover("feature-card", |s| s.opacity(1.))
                                        .child(
                                            self.icon_button(
                                                format!("toggle-{section:?}"),
                                                "pin",
                                                if pinned {
                                                    "Unpin from sidebar"
                                                } else {
                                                    "Pin to sidebar"
                                                },
                                                Action::Pin(PinEdit::Toggle(section)),
                                                true,
                                                cx,
                                            )
                                            .xsmall()
                                            .selected(pinned),
                                        ),
                                ),
                        ),
                );
            }
            let main = column()
                .flex_1()
                .when(!wide, |s| s.w_full())
                .gap_4()
                .child(hero)
                .child(muted("Practice").text_size(px(12.)))
                .child(cards);
            let mut tools = card().gap_1().p_2();
            for section in [Section::AttachOptions, Section::Diagnostics, Section::Help]
                .into_iter()
                .filter(|s| s.available(context.game))
            {
                tools = tools.child(
                    div()
                        .id(SharedString::from(format!("tool-feature-{section:?}")))
                        .flex()
                        .flex_col()
                        .p_2()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .role(Role::Button)
                        .aria_label(section.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(Action::Go(Destination::Feature(section)), window, cx)
                        }))
                        .child(label(section.label())),
                );
            }
            let right = column()
                .when(!wide, |s| s.w_full())
                .gap_4()
                .when(wide, |s| s.w(px(280.)).flex_shrink_0())
                .child(self.connection_view(cx))
                .child(tools);
            page = page.child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .when(!wide, |s| s.flex_col())
                    .child(main)
                    .child(right),
            );
        }
        let scroll = self.scrolls.entry("home".into()).or_default().clone();
        column()
            .flex_1()
            .child(header)
            .child(
                div()
                    .id("home-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(page),
            )
            .into_any_element()
    }

    pub(super) fn connection_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut content = card().child(
            row().gap_3().child(card_title("Connection")).child(muted(
                self.snapshot
                    .connection
                    .clone()
                    .unwrap_or_else(|| "Not attached".into()),
            )),
        );
        if self.snapshot.connection.is_some() {
            content = content.child(self.button(
                "detach",
                "Detach",
                Action::Detach,
                self.pending.is_none(),
                cx,
            ));
        } else {
            content = content.child(
                column().gap_3().child(
                    row().child(
                        self.button("scan", "Scan", Action::Scan, self.pending.is_none(), cx)
                            .icon(icon("refresh"))
                            .tooltip("Scan for a running game to attach"),
                    ),
                ),
            );
            let processes: Vec<_> = self
                .snapshot
                .processes
                .iter()
                .filter(|p| p.game == self.context().game)
                .collect();
            if self.snapshot.scanned && processes.is_empty() {
                content = content.child(muted("No matching process found"));
            }
            for process in processes {
                content = content.child(self.button(
                    format!("attach-{}", process.pid),
                    process.label.clone(),
                    Action::Attach(process.pid),
                    self.pending.is_none(),
                    cx,
                ));
            }
        }
        content.into_any_element()
    }

    pub(super) fn attach_feedback(&self, cx: &Context<Self>) -> AnyElement {
        let processes: Vec<_> = self
            .snapshot
            .processes
            .iter()
            .filter(|p| p.game == self.context().game)
            .collect();
        let mut view = row()
            .flex_wrap()
            .gap_3()
            .p_3()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_md();
        if processes.is_empty() {
            view = view.child(muted("No matching process found"));
        }
        for process in processes {
            view = view.child(self.button(
                format!("process-{}", process.pid),
                process.label.clone(),
                Action::Attach(process.pid),
                self.pending.is_none(),
                cx,
            ));
        }
        view.into_any_element()
    }
}
