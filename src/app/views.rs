use super::*;
use gpui::component::ElementExt as _;

impl Desktop {
    pub(super) fn main_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let mut sidebar = column()
            .w(px(220.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .p_3()
            .gap_1()
            .child(
                row()
                    .h(px(38.))
                    .px_2()
                    .gap_2()
                    .text_color(rgb(self.appearance.accent()))
                    .child(icon("pin"))
                    .child(
                        label("veyveytool")
                            .text_color(rgb(TEXT))
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
            )
            .child(
                self.button(
                    "palette",
                    "Search anything",
                    Action::Palette(String::new()),
                    true,
                    cx,
                )
                .icon(icon("search"))
                .w_full()
                .justify_start()
                .tooltip("Command palette · Ctrl+K"),
            );
        for tab in [Tab::Home, Tab::Practice, Tab::Saves] {
            sidebar = sidebar.child(self.nav(
                format!("nav-{tab:?}"),
                tab.label(),
                match tab {
                    Tab::Home => "home",
                    Tab::Practice => "tools",
                    _ => "saves",
                },
                Action::Go(Destination::Tab(tab)),
                location.tab == tab,
                cx,
            ));
        }
        sidebar = sidebar.child(muted("Practice pins").px_2().mt_5().mb_2());
        for (index, section) in self.pins.pins().iter().copied().enumerate() {
            if !section.available(location.context.game) {
                continue;
            }
            sidebar = sidebar.child(self.nav(
                format!("pin-{index}"),
                section.label(),
                section_icon(section),
                Action::Go(Destination::Feature(section)),
                location.tab == Tab::Practice && location.context.section == section,
                cx,
            ));
        }
        sidebar = sidebar.child(div().flex_1()).child(self.nav(
            "settings",
            "Settings",
            "settings",
            Action::Go(Destination::Tab(Tab::Settings)),
            location.tab == Tab::Settings,
            cx,
        ));
        let page = match location.tab {
            Tab::Home => self.home_view(window, cx),
            Tab::Settings => self.settings_view(window, cx),
            Tab::Saves => column()
                .gap_3()
                .p_6()
                .child(self.heading("Saves", 26.))
                .child(muted("Save management is not available yet."))
                .into_any_element(),
            Tab::Practice => self.practice_view(window, cx),
        };
        let status = if !self.status.is_empty() {
            self.status.clone()
        } else {
            self.snapshot.status.clone()
        };
        row()
            .size_full()
            .items_stretch()
            .child(sidebar)
            .child(
                column().size_full().child(page).child(
                    row()
                        .h(px(28.))
                        .flex_shrink_0()
                        .px_4()
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(12.))
                        .text_color(rgb(MUTED))
                        .child(if self.pending.is_some() {
                            "Working…".to_string()
                        } else {
                            status
                        })
                        .child(div().flex_1())
                        .child("Ctrl+K  Search"),
                ),
            )
            .into_any_element()
    }
    fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let available = f32::from(window.viewport_size().width) - 220. - 48.;
        let wide = available >= 850.;
        let main_width = if wide { available - 300. } else { available };
        let columns = if main_width >= 720. {
            3
        } else if main_width >= 460. {
            2
        } else {
            1
        };
        let card_width = ((main_width - (columns - 1) as f32 * 12.) / columns as f32).max(120.);
        let mut page = column().gap_5().p_6().child(
            row()
                .justify_between()
                .child(self.heading("Home", 26.))
                .child(self.button(
                    "edit-pins",
                    if self.editing_pins {
                        "Done"
                    } else {
                        "Customize pins"
                    },
                    Action::EditPins,
                    true,
                    cx,
                )),
        );
        if self.editing_pins {
            for section in Section::ALL
                .into_iter()
                .filter(|s| s.available(context.game))
            {
                let pinned = self.pins.contains(section);
                page = page.child(
                    row()
                        .gap_3()
                        .p_3()
                        .bg(rgb(SURFACE))
                        .rounded_md()
                        .child(icon(section_icon(section)))
                        .child(label(section.label()).flex_1())
                        .child(self.button(
                            format!("edit-{section:?}"),
                            if pinned { "Unpin" } else { "Pin" },
                            Action::Pin(PinEdit::Toggle(section)),
                            true,
                            cx,
                        ))
                        .child(self.button(
                            format!("up-{section:?}"),
                            "Move up",
                            Action::Pin(PinEdit::Move(section, -1)),
                            pinned,
                            cx,
                        ))
                        .child(self.button(
                            format!("down-{section:?}"),
                            "Move down",
                            Action::Pin(PinEdit::Move(section, 1)),
                            pinned,
                            cx,
                        )),
                );
            }
        } else {
            let mut main = column()
                .flex_1()
                .when(!wide, |s| s.w_full())
                .gap_5()
                .child(
                    column()
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .rounded_lg()
                        .p_5()
                        .gap_4()
                        .child(
                            row()
                                .justify_between()
                                .child(label(context.game.to_string()).text_size(px(25.)))
                                .child(self.button(
                                    "choose-game",
                                    "Switch game",
                                    Action::GamePicker,
                                    self.snapshot.connection.is_none() && self.pending.is_none(),
                                    cx,
                                )),
                        )
                        .child(muted(context.section.description()))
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
                        ),
                )
                .child(label("Practice").text_size(px(18.)));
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
                cards = cards.child(
                    column()
                        .w(px(card_width))
                        .h(px(148.))
                        .p_4()
                        .gap_2()
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .rounded_lg()
                        .child(
                            row().child(
                                self.button(
                                    format!("feature-{section:?}"),
                                    section.label(),
                                    Action::Go(Destination::Feature(section)),
                                    true,
                                    cx,
                                )
                                .ghost()
                                .icon(icon(section_icon(section))),
                            ),
                        )
                        .child(muted(section.description()))
                        .child(div().flex_1())
                        .child(
                            row().justify_end().child(
                                self.button(
                                    format!("toggle-{section:?}"),
                                    if self.pins.contains(section) {
                                        "Unpin"
                                    } else {
                                        "Pin"
                                    },
                                    Action::Pin(PinEdit::Toggle(section)),
                                    true,
                                    cx,
                                )
                                .ghost(),
                            ),
                        ),
                );
            }
            main = main.child(cards);
            let mut tools = column()
                .p_4()
                .gap_3()
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(rgb(BORDER))
                .rounded_lg()
                .child(label("Tools").text_size(px(18.)));
            for section in [Section::AttachOptions, Section::Diagnostics, Section::Help]
                .into_iter()
                .filter(|s| s.available(context.game))
            {
                tools = tools.child(
                    column()
                        .gap_1()
                        .child(
                            row().child(
                                self.button(
                                    format!("tool-feature-{section:?}"),
                                    section.label(),
                                    Action::Go(Destination::Feature(section)),
                                    true,
                                    cx,
                                )
                                .ghost(),
                            ),
                        )
                        .child(muted(section.description())),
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
                    .gap_5()
                    .items_start()
                    .when(!wide, |s| s.flex_col())
                    .child(main)
                    .child(right),
            );
        }
        let scroll = self.scrolls.entry("home".into()).or_default().clone();
        div()
            .id("home-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(page)
            .into_any_element()
    }
    fn connection_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut content = column()
            .gap_3()
            .p_4()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .child(
                row()
                    .gap_3()
                    .child(label("Connection").font_weight(FontWeight::MEDIUM))
                    .child(muted(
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
                column()
                    .gap_3()
                    .child(
                        row().child(
                            self.button("scan", "Scan", Action::Scan, self.pending.is_none(), cx)
                                .icon(icon("refresh")),
                        ),
                    )
                    .child(muted(if self.snapshot.scanned {
                        "Select a running game to attach."
                    } else {
                        "Scan for a running game to attach."
                    })),
            );
            let processes: Vec<_> = self
                .snapshot
                .processes
                .iter()
                .filter(|p| p.game == self.context().game)
                .collect();
            if self.snapshot.scanned && processes.is_empty() {
                content = content.child(muted(
                    "No matching process found. Start the game, then scan again.",
                ));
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
    fn attach_feedback(&self, cx: &Context<Self>) -> AnyElement {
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
            view = view.child(muted(
                "No matching process found. Start the game, then scan again.",
            ));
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
    fn settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scroll = self.scrolls.entry("settings".into()).or_default().clone();
        let mut page = column().gap_5().p_6().child(self.heading("Settings", 26.));
        let mut themes = row().gap_3();
        for appearance in Appearance::ALL {
            themes = themes.child(
                self.button(
                    format!("theme-{appearance:?}"),
                    appearance.label(),
                    Action::Go(Destination::Theme(appearance)),
                    true,
                    cx,
                )
                .selected(self.appearance == appearance),
            );
        }
        let appearance = column()
            .gap_4()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded_lg()
            .p_5()
            .id("settings-appearance")
            .on_prepaint(self.settings_anchor("Appearance", scroll.clone(), cx))
            .child(label("Appearance").text_size(px(18.)))
            .child(muted("Accent color"))
            .child(themes);
        let mut groups = Vec::new();
        for (heading, shortcuts) in [
            (
                "Navigation",
                vec![
                    ("Command palette", "Ctrl+K"),
                    ("Back / forward", "Ctrl+O / Ctrl+I"),
                    ("Search jump history", "Ctrl+Shift+K"),
                    ("Return from Settings", "Esc"),
                    ("Theme picker", "F12"),
                ],
            ),
            (
                "Practice",
                vec![
                    ("Find in feature", "Ctrl+F or /"),
                    ("Pinned features", "Ctrl+1–9"),
                    ("Practice tabs", "Alt+Shift+1–9"),
                    ("Previous / next section", "Ctrl+PgUp / PgDn"),
                    ("Feature tabs", "Ctrl+Tab"),
                    ("Next / previous pane", "Ctrl+F6 / Ctrl+Shift+F6"),
                    ("Browser panes", "F6"),
                    ("Cancel dragging", "Esc"),
                    ("Help", "F1"),
                ],
            ),
        ] {
            let mut group = column()
                .gap_3()
                .p_5()
                .rounded_lg()
                .bg(rgb(SURFACE))
                .border_1()
                .border_color(rgb(BORDER))
                .child(label(heading).text_size(px(18.)));
            for (name, shortcut) in shortcuts {
                group = group.child(
                    row()
                        .gap_4()
                        .child(label(name).flex_1())
                        .child(muted(shortcut).flex_shrink_0()),
                );
            }
            if heading == "Navigation" {
                for tab in [Tab::Home, Tab::Practice, Tab::Saves, Tab::Settings] {
                    if let Some(shortcut) = self.bindings.for_tab(tab) {
                        group = group.child(
                            row()
                                .gap_4()
                                .child(label(tab.label()).flex_1())
                                .child(muted(shortcut.to_string()).flex_shrink_0()),
                        );
                    }
                }
            }
            groups.push(
                group
                    .id(SharedString::from(format!("settings-{heading}")))
                    .on_prepaint(self.settings_anchor(heading, scroll.clone(), cx)),
            );
        }
        let mut groups = groups.into_iter();
        let navigation = groups.next().expect("navigation group");
        let practice = groups.next().expect("practice group");
        let wide = f32::from(window.viewport_size().width) - 220. - 48. >= 850.;
        page = page.max_w(px(1168.)).child(
            div()
                .flex()
                .gap_5()
                .items_start()
                .when(!wide, |s| s.flex_col())
                .child(
                    column()
                        .flex_1()
                        .when(!wide, |s| s.w_full())
                        .gap_4()
                        .child(appearance)
                        .child(navigation),
                )
                .child(div().flex_1().when(!wide, |s| s.w_full()).child(practice)),
        );
        if self.context().game == Game::DarkSouls1 {
            page = page.child(self.ds1_shortcuts_view(window, cx));
        }
        div()
            .id("settings-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .vertical_scrollbar(&scroll)
            .child(page)
            .into_any_element()
    }
    fn ds1_shortcuts_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::{
            ds1_practice::{Action as Practice, Preference},
            hotkey::SHORTCUTS,
        };
        let context = self.context();
        let scroll = self.scrolls.entry("settings".into()).or_default().clone();
        let mut content = column().id("settings-ds1-shortcuts").on_prepaint(self.settings_anchor("DS1 shortcuts", scroll, cx)).gap_3().p_5().rounded_lg().bg(rgb(SURFACE)).border_1().border_color(rgb(BORDER))
            .child(label("Dark Souls Remastered global shortcuts").text_size(px(18.)))
            .child(muted("Bindings run only while DSR is foreground and this workspace is attached. Use Ctrl, Alt, Shift, Super and a letter, digit or F1–F24. Empty clears a binding."))
            .child(self.button("ds1-shortcut-enable", if self.snapshot.ds1_settings.global_hotkeys { "Disable global hotkeys" } else { "Enable global hotkeys" }, Action::Ds1Practice(Practice::Toggle(Preference::GlobalHotkeys)), self.pending.is_none(), cx));
        for (index, (name, title)) in SHORTCUTS.iter().enumerate() {
            let mut line = row().gap_3().items_center().child(label(*title).flex_1());
            if let Some((edit_index, value, conflict)) = self
                .hotkey_edit
                .clone()
                .filter(|(edit_index, _, _)| *edit_index == index)
            {
                line = line
                    .child(
                        self.input(context, Field::Hotkey, value, "Ctrl+Alt+F1", window, cx)
                            .w(px(200.)),
                    )
                    .child(self.button(
                        format!("confirm-hotkey-{edit_index}"),
                        if conflict {
                            "Replace binding"
                        } else {
                            "Confirm"
                        },
                        Action::ConfirmHotkey(conflict),
                        self.pending.is_none(),
                        cx,
                    ))
                    .child(self.button(
                        format!("cancel-hotkey-{edit_index}"),
                        "Cancel",
                        Action::CancelHotkey,
                        true,
                        cx,
                    ));
            } else {
                let argument = veyveytool_core::game::commands(Game::DarkSouls1)
                    .get_command(name)
                    .and_then(veyveytool_core::action::template_value);
                line = line
                    .child(
                        self.button(
                            format!("copy-hotkey-{index}"),
                            "Copy command",
                            Action::Go(Destination::Copy(search::cli(
                                Game::DarkSouls1,
                                name,
                                argument,
                            ))),
                            true,
                            cx,
                        )
                        .ghost(),
                    )
                    .child(muted(
                        self.snapshot
                            .ds1_settings
                            .hotkeys
                            .get(*name)
                            .cloned()
                            .unwrap_or_else(|| "Unbound".into()),
                    ))
                    .child(self.button(
                        format!("edit-hotkey-{index}"),
                        "Edit",
                        Action::EditHotkey(index),
                        self.pending.is_none(),
                        cx,
                    ));
            }
            content = content.child(line);
        }
        content = content.child(muted("Apply explicitly installs one managed include in Niri config and keeps a backup. Existing desktop bindings take precedence. Reapply after edits; disabling above takes effect immediately. Other desktops can use exported commands with their shortcut settings."))
            .child(row().gap_3().flex_wrap()
                .child(self.button("ds1-export-hotkeys", "Export Niri bindings", Action::Ds1Practice(Practice::ExportHotkeys), self.pending.is_none(), cx))
                .child(self.button("ds1-apply-hotkeys", "Apply to Niri", Action::Ds1Practice(Practice::ApplyNiri { remove: false }), self.pending.is_none(), cx))
                .child(self.button("ds1-remove-hotkeys", "Remove Niri include", Action::Ds1Practice(Practice::ApplyNiri { remove: true }), self.pending.is_none(), cx)));
        content.into_any_element()
    }
    fn practice_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let mut tabs = row().gap_1().py_2().border_b_1().border_color(rgb(BORDER));
        for section in Section::ALL
            .into_iter()
            .filter(|s| s.available(context.game))
        {
            tabs = tabs.child(
                self.button(
                    format!("tab-{section:?}"),
                    if self.modifiers.alt && self.modifiers.shift {
                        format!(
                            "{}  {}",
                            section.label(),
                            veyveytool_core::keybind::feature(section)
                        )
                    } else {
                        section.label().into()
                    },
                    Action::Go(Destination::Feature(section)),
                    true,
                    cx,
                )
                .ghost()
                .selected(section == context.section),
            );
        }
        let game_picker = self
            .select(
                (context, widgets::Selection::Game),
                GAMES.into_iter().map(|g| g.to_string()).collect(),
                GAMES.iter().position(|g| *g == context.game),
                "Game",
                window,
                cx,
            )
            .disabled(self.snapshot.connection.is_some() || self.pending.is_some());
        let header = row()
            .flex_wrap()
            .gap_3()
            .justify_between()
            .child(
                label("Practice")
                    .text_size(px(26.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                row()
                    .gap_2()
                    .child(div().w(px(190.)).child(game_picker))
                    .child(muted(if self.snapshot.connection.is_some() {
                        if context.game == Game::DarkSouls1 && !self.snapshot.ds1_ready {
                            "Attached · Loading / menu"
                        } else {
                            "Attached"
                        }
                    } else {
                        "Disconnected"
                    }))
                    .child(self.button(
                        "practice-scan",
                        if self.snapshot.connection.is_some() {
                            "Detach"
                        } else {
                            "Scan"
                        },
                        if self.snapshot.connection.is_some() {
                            Action::Detach
                        } else {
                            Action::Scan
                        },
                        self.pending.is_none(),
                        cx,
                    )),
            );
        let mut page = column()
            .size_full()
            .gap_3()
            .p_5()
            .child(header)
            .child(div().id("practice-tabs").overflow_x_scroll().child(tabs));
        if self.snapshot.scanned && self.snapshot.connection.is_none() {
            page = page.child(self.attach_feedback(cx));
        }
        let actions = row()
            .flex_wrap()
            .justify_between()
            .child(
                row()
                    .gap_3()
                    .child(self.heading(context.section.label(), 18.))
                    .child(muted(context.section.description())),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        self.button(
                            "pin-current",
                            if self.pins.contains(context.section) {
                                "Unpin feature"
                            } else {
                                "Pin feature"
                            },
                            Action::Pin(PinEdit::Toggle(context.section)),
                            true,
                            cx,
                        )
                        .ghost()
                        .icon(icon("pin")),
                    )
                    .child(
                        self.button(
                            "reset-layout",
                            "Reset layout",
                            Action::ResetLayout(context),
                            true,
                            cx,
                        )
                        .ghost(),
                    ),
            );
        page = page.child(actions);
        let search = self.input(
            context,
            Field::Filter,
            self.workspace.feature().filter.clone(),
            "Search",
            window,
            cx,
        );
        match context.section {
            Section::Travel | Section::Items => {
                let feature = self.workspace.feature();
                let library = feature.library;
                let (a, b) = if context.section == Section::Travel {
                    (Library::Checkpoints, Library::Bosses)
                } else {
                    (Library::Items, Library::Categories)
                };
                let a_label = if context.section == Section::Travel {
                    library::checkpoint_label(context.game)
                } else {
                    "Items"
                };
                let b_label = if context.section == Section::Travel {
                    "Bosses"
                } else {
                    "Categories"
                };
                page = page.child(
                    row()
                        .gap_2()
                        .child(
                            self.button(
                                "library-a",
                                a_label,
                                Action::Library(context, a),
                                true,
                                cx,
                            )
                            .selected(library == a),
                        )
                        .child(
                            self.button(
                                "library-b",
                                b_label,
                                Action::Library(context, b),
                                true,
                                cx,
                            )
                            .selected(library == b),
                        )
                        .child(div().flex_1())
                        .child(div().w(px(300.)).child(search)),
                );
            }
            Section::Events => {
                let mut tabs = row()
                    .gap_2()
                    .child(
                        self.button("event-flags", "Flags", Action::ShowLog(false), true, cx)
                            .selected(!self.workspace.feature().show_event_log),
                    )
                    .child(
                        self.button("event-log", "Event log", Action::ShowLog(true), true, cx)
                            .selected(self.workspace.feature().show_event_log),
                    )
                    .child(div().flex_1());
                tabs = tabs.child(div().w(px(300.)).child(search));
                page = page.child(tabs);
            }
            Section::Diagnostics | Section::Help => {}
            _ => {
                page = page.child(div().max_w(px(380.)).child(search));
            }
        }
        let body = match context.section {
            Section::Help => self.help_view(cx),
            Section::Diagnostics => self.diagnostics_view(cx),
            Section::Events if self.workspace.feature().show_event_log => self.events_view(cx),
            _ => self.layout_view(context, window, cx),
        };
        page.child(body).into_any_element()
    }
    fn help_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut view = column().flex_1().gap_3().p_4();
        for (shortcut, description) in [
            ("Ctrl+K", "Open or close the command palette"),
            ("↑ / ↓", "Select a palette result"),
            ("Enter / Esc", "Activate a result or dismiss the palette"),
            ("Ctrl+1–9", "Jump to a sidebar pin"),
            ("Ctrl+Tab", "Switch feature tabs"),
            ("F6", "Switch browser panes"),
            ("Ctrl+F6", "Focus the next pane"),
            ("F12", "Find a theme"),
        ] {
            view = view.child(
                row()
                    .gap_4()
                    .child(label(shortcut).w(px(130.)))
                    .child(muted(description)),
            );
        }
        view.child(muted("Search features, games, commands, bosses, checkpoints, items, and individual controls. Use > for commands, @ for games, and # for the game library. The keyboard icon beside a control copies its CLI command."))
            .child(muted("Drag a pane header to rearrange it. Drag a divider to resize. Use the pop-out button or drag outside the window to detach a pane. Escape cancels dragging."))
            .child(row().flex_wrap().gap_2()
                .child(self.button("help-terminal", "Open Gubtool terminal tools", Action::Go(Destination::Terminal), true, cx))
                .child(self.button("help-settings", "All keyboard shortcuts", Action::Go(Destination::Tab(Tab::Settings)), true, cx)))
            .into_any_element()
    }
    fn diagnostics_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut view = column().flex_1().gap_4().p_4();
        if self.snapshot.connection.is_some() {
            for (name, value) in &self.snapshot.diagnostics {
                view = view.child(
                    row()
                        .gap_4()
                        .child(label(*name).w(px(130.)))
                        .child(muted(value.clone())),
                );
            }
        } else {
            view = view.child(muted("Attach to a game to see its process diagnostics."));
        }
        view.child(self.button(
            "terminal",
            "Open Gubtool terminal tools",
            Action::Go(Destination::Terminal),
            true,
            cx,
        ))
        .into_any_element()
    }
    fn events_view(&self, cx: &Context<Self>) -> AnyElement {
        use veyveytool_core::events::Action as Log;
        let mut view = column().flex_1().gap_3().child(
            row()
                .gap_2()
                .child(self.button(
                    "log-toggle",
                    if self.snapshot.logging {
                        "Stop logging"
                    } else {
                        "Start logging"
                    },
                    Action::Log(Log::Toggle),
                    self.connected(),
                    cx,
                ))
                .child(self.button(
                    "log-clear",
                    "Clear",
                    Action::Log(Log::Clear),
                    self.connected() && !self.snapshot.events.is_empty(),
                    cx,
                ))
                .child(self.button(
                    "log-duplicates",
                    if self.snapshot.duplicates {
                        "Hide duplicates"
                    } else {
                        "Show duplicates"
                    },
                    Action::Log(Log::Duplicates),
                    self.connected(),
                    cx,
                ))
                .child(self.button(
                    "log-export",
                    "Export",
                    Action::Log(Log::Export),
                    self.connected() && !self.snapshot.events.is_empty(),
                    cx,
                )),
        );
        let filter = self.workspace.feature().filter.trim().to_lowercase();
        for (index, (time, flag, state)) in self
            .snapshot
            .events
            .iter()
            .enumerate()
            .filter(|(_, (time, flag, state))| {
                let text = format!(
                    "{time} {flag} {}",
                    if *state { "set true" } else { "clear false" }
                );
                filter.split_whitespace().all(|word| text.contains(word))
            })
            .take(60)
        {
            view = view.child(
                row()
                    .gap_4()
                    .child(label(time.clone()).w(px(100.)))
                    .child(label(flag.to_string()).flex_1())
                    .child(if *state { "Set" } else { "Clear" })
                    .child(
                        self.button(
                            format!("exclude-{index}"),
                            "Exclude flag",
                            Action::Log(Log::Exclude(*flag)),
                            self.connected(),
                            cx,
                        )
                        .ghost(),
                    ),
            );
        }
        if self.snapshot.events.is_empty() {
            view = view.child(muted("No events recorded."));
        }
        div()
            .id("events-scroll")
            .flex_1()
            .overflow_y_scroll()
            .child(view)
            .into_any_element()
    }
    pub(super) fn palette_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let query = palette.query.clone();
        let selected = palette.selected;
        let history = palette.history;
        let rows: Vec<_> = palette
            .matched
            .iter()
            .enumerate()
            .map(|(index, entry)| {
                let (title, detail) = if palette.history {
                    let location = self.workspace.history[*entry];
                    (location.label(), "Jump history".to_string())
                } else {
                    let entry = &palette.index.entries[*entry];
                    (entry.label.clone(), entry.detail.clone())
                };
                (index, title, detail)
            })
            .collect();
        let input = self.input(
            self.context(),
            Field::Palette,
            query,
            "Search features, games, commands…",
            window,
            cx,
        );
        let mut results = column().gap_1().p_2();
        if rows.is_empty() {
            results = results.child(muted("No matching results.").p_4());
        }
        for (index, title, detail) in rows {
            results = results.child(
                Button::new(SharedString::from(format!("result-{index}")))
                    .ghost()
                    .selected(index == selected)
                    .w_full()
                    .h(px(48.))
                    .accessibility_label(title.clone())
                    .child(
                        column()
                            .w_full()
                            .gap_1()
                            .items_start()
                            .child(label(title).truncate())
                            .child(muted(detail).truncate()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(Action::PaletteRun(index), window, cx)
                    })),
            );
        }
        let palette_scroll = self.scrolls.entry("palette".into()).or_default().clone();
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .inset_0()
                .bg(rgba(0x000000aa))
                .flex()
                .justify_center()
                .pt(px(70.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.action(Action::ClosePalette, window, cx)
                    }),
                )
                .child(
                    column()
                        .w(px(620.))
                        .h(px(440.))
                        .bg(rgb(SURFACE))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .rounded_lg()
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(
                            row()
                                .gap_2()
                                .p_3()
                                .border_b_1()
                                .border_color(rgb(BORDER))
                                .child(icon("search"))
                                .child(div().flex_1().child(input))
                                .child(
                                    self.button(
                                        "palette-close",
                                        "",
                                        Action::ClosePalette,
                                        true,
                                        cx,
                                    )
                                    .ghost()
                                    .icon(icon("close")),
                                ),
                        )
                        .child(
                            div()
                                .id("palette-results")
                                .track_scroll(&palette_scroll)
                                .vertical_scrollbar(&palette_scroll)
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(results),
                        )
                        .child(
                            column()
                                .gap_2()
                                .px_4()
                                .py_2()
                                .border_t_1()
                                .border_color(rgb(BORDER))
                                .child(
                                    row()
                                        .justify_between()
                                        .child(muted("↑ ↓  Navigate     Enter  Open"))
                                        .child(muted("Esc  Close")),
                                )
                                .when(!history, |footer| footer.child(
                                    muted("# Library: bosses, checkpoints, items    @ Games    > Commands")
                                        .text_size(px(12.)),
                                )),
                        ),
                )
                .on_mouse_up(MouseButton::Left, move |_, _, _| {
                    let _ = &weak;
                })
                .into_any_element(),
        )
    }
}

impl Desktop {
    fn settings_anchor(
        &self,
        name: &'static str,
        scroll: ScrollHandle,
        cx: &Context<Self>,
    ) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let entity = cx.weak_entity();
        move |bounds, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                if this.settings_target == Some(name) {
                    this.settings_target = None;
                    let offset = scroll.offset();
                    scroll.set_offset(point(
                        px(0.),
                        (offset.y + px(20.) - bounds.origin.y).min(px(0.)),
                    ));
                    cx.notify();
                }
            });
        }
    }
}
