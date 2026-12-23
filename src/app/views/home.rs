use super::*;

impl Desktop {
    pub(super) fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let sidebar = self.sidebar_width(window);
        let available = f32::from(window.viewport_size().width) - sidebar - 32.;
        let wide = available >= 820.;
        let header = page_header()
            .child(page_title("Home"))
            .child(div().flex_1())
            .child(
                self.button(
                    "edit-pins",
                    if self.ui.editing_pins {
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
                .when(!self.ui.editing_pins, |s| s.icon(icon("pin"))),
            );
        let mut page = column().gap_5().p_4();
        if self.ui.editing_pins {
            let mut list = card().gap_1().p_2().max_w(px(640.));
            for section in Section::ALL
                .into_iter()
                .filter(|s| s.available(context.game))
            {
                let pinned = self.ui.pins.contains(section);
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
            let attached = self.snapshot.connection.is_some();
            let connection_label = self
                .snapshot
                .connection
                .clone()
                .unwrap_or_else(|| "Not attached".into());
            let mut hero = card()
                .p_5()
                .gap_4()
                .child(
                    row()
                        .gap_3()
                        .items_center()
                        .child(
                            column()
                                .flex_1()
                                .gap_1()
                                .child(
                                    label(context.game.to_string())
                                        .text_size(px(22.))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(muted(connection_label).text_size(px(12.))),
                        )
                        .when(!attached, |r| {
                            r.child(self.button(
                                "choose-game",
                                "Switch game",
                                Action::GamePicker,
                                self.practice.pending.is_none(),
                                cx,
                            ))
                        }),
                )
                .child(
                    row()
                        .gap_2()
                        .child(
                            self.button(
                                "continue",
                                format!("Continue {}", context.section.label()),
                                Action::Go(Destination::Tab(Tab::Practice)),
                                true,
                                cx,
                            )
                            .primary(),
                        )
                        .child(if attached {
                            self.button(
                                "detach",
                                "Detach",
                                Action::Detach,
                                self.practice.pending.is_none(),
                                cx,
                            )
                        } else {
                            self.button(
                                "scan",
                                "Scan",
                                Action::Scan,
                                self.practice.pending.is_none(),
                                cx,
                            )
                            .icon(icon("refresh"))
                            .tooltip("Scan for a running game to attach")
                        }),
                );
            if !attached {
                let processes: Vec<_> = self
                    .snapshot
                    .processes
                    .iter()
                    .filter(|p| p.game == context.game)
                    .cloned()
                    .collect();
                if self.snapshot.scanned && processes.is_empty() {
                    hero = hero.child(muted("No matching process found"));
                }
                for process in processes {
                    let pid = process.pid;
                    hero = hero.child(
                        row()
                            .gap_2()
                            .child(label(process.label.clone()).flex_1())
                            .child(
                                self.button(
                                    format!("attach-{pid}"),
                                    "Attach",
                                    Action::Attach(pid),
                                    self.practice.pending.is_none(),
                                    cx,
                                )
                                .small(),
                            ),
                    );
                }
            }
            let main = column()
                .flex_1()
                .when(!wide, |s| s.w_full())
                .gap_4()
                .child(hero);
            let mut tools = card().gap_1().p_2();
            for section in [Section::AttachOptions, Section::Diagnostics]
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
                .when(wide, |s| s.w(px(260.)).flex_shrink_0())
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
        let scroll = self.ui.scrolls.entry("home".into()).or_default().clone();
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
                self.practice.pending.is_none(),
                cx,
            ));
        }
        view.into_any_element()
    }
}
