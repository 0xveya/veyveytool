use super::*;
use gpui::component::ElementExt as _;
use gpui::component::switch::Switch;
use widgets::{card, card_title, kbd, page_header, page_title};

impl Desktop {
    pub(super) fn main_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let mut nav = column().gap_1().child(
            Button::new("palette")
                .w_full()
                .accessibility_label("Search anything")
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(icon("search"))
                        .child(label("Search").text_color(rgb(MUTED)))
                        .child(div().flex_1())
                        .child(kbd("Ctrl K")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Palette(String::new()), window, cx)
                })),
        );
        nav = nav.child(div().h_2());
        for tab in [Tab::Home, Tab::Practice, Tab::Saves] {
            nav = nav.child(self.nav(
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
        nav = nav.child(muted("Pinned").text_size(px(12.)).px_2().pt_4().pb_1());
        for (index, section) in self.pins.pins().iter().copied().enumerate() {
            if !section.available(location.context.game) {
                continue;
            }
            nav = nav.child(self.nav(
                format!("pin-{index}"),
                section.label(),
                section_icon(section),
                Action::Go(Destination::Feature(section)),
                location.tab == Tab::Practice && location.context.section == section,
                cx,
            ));
        }
        let sidebar = column()
            .w(px(if window.viewport_size().width < px(900.) {
                196.
            } else {
                216.
            }))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                row()
                    .h(px(HEADER_HEIGHT))
                    .flex_shrink_0()
                    .px_4()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .bg(rgb(self.appearance.accent())),
                    )
                    .child(label("veyveytool").font_weight(FontWeight::SEMIBOLD)),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .p_2()
                    .overflow_y_scrollbar()
                    .child(nav),
            )
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(self.nav(
                        "settings",
                        "Settings",
                        "settings",
                        Action::Go(Destination::Tab(Tab::Settings)),
                        location.tab == Tab::Settings,
                        cx,
                    )),
            );
        let page = match location.tab {
            Tab::Home => self.home_view(window, cx),
            Tab::Settings => self.settings_view(window, cx),
            Tab::Saves => column()
                .flex_1()
                .child(page_header().child(page_title("Saves")))
                .child(
                    column()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .p_4()
                        .child(icon("saves").size(px(28.)).text_color(rgb(MUTED)))
                        .child(label("Save management is coming soon"))
                        .child(muted("Backups and save swapping will live here.")),
                )
                .into_any_element(),
            Tab::Practice => self.practice_view(window, cx),
        };
        let status = if self.pending.is_some() {
            "Working…".to_string()
        } else if !self.status.is_empty() {
            self.status.clone()
        } else {
            self.snapshot.status.clone()
        };
        row()
            .size_full()
            .items_stretch()
            .child(sidebar)
            .child(
                column()
                    .flex_1()
                    .h_full()
                    .child(column().flex_1().min_h_0().child(page))
                    .child(
                        row()
                            .h(px(26.))
                            .flex_shrink_0()
                            .px_4()
                            .gap_2()
                            .border_t_1()
                            .border_color(rgb(BORDER))
                            .text_size(px(12.))
                            .text_color(rgb(MUTED))
                            .child(
                                label(if status.is_empty() {
                                    "Ready".into()
                                } else {
                                    status
                                })
                                .truncate(),
                            ),
                    ),
            )
            .into_any_element()
    }
    fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let sidebar = if window.viewport_size().width < px(900.) {
            196.
        } else {
            216.
        };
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
            page = page
                .child(muted(
                    "Pinned features appear in the sidebar and get Ctrl+1–9 shortcuts.",
                ))
                .child(list);
        } else {
            let hero = card()
                .p_5()
                .gap_4()
                .child(
                    row()
                        .gap_3()
                        .child(
                            column()
                                .flex_1()
                                .gap_1()
                                .child(
                                    label(context.game.to_string())
                                        .text_size(px(22.))
                                        .font_weight(FontWeight::SEMIBOLD),
                                )
                                .child(muted(format!(
                                    "Last opened {} · {}",
                                    context.section.label(),
                                    context.section.description()
                                ))),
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
                        .gap_2()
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
                                        .when(!pinned, |s| {
                                            s.opacity(0.)
                                                .group_hover("feature-card", |s| s.opacity(1.))
                                        })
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
                        )
                        .child(muted(section.description())),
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
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(HOVER)))
                        .role(Role::Button)
                        .aria_label(section.label())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(Action::Go(Destination::Feature(section)), window, cx)
                        }))
                        .child(label(section.label()))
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
    fn connection_view(&self, cx: &Context<Self>) -> AnyElement {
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
        let mut page = column().gap_4().p_4();
        let mut themes = row().gap_2();
        for appearance in Appearance::ALL {
            let action = Action::Go(Destination::Theme(appearance));
            themes = themes.child(
                Button::new(SharedString::from(format!("theme-{appearance:?}")))
                    .ghost()
                    .selected(self.appearance == appearance)
                    .accessibility_label(appearance.label())
                    .child(
                        row()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(12.))
                                    .rounded_full()
                                    .bg(rgb(appearance.accent())),
                            )
                            .child(appearance.label()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.action(action.clone(), window, cx)
                    })),
            );
        }
        let appearance = card()
            .id("settings-appearance")
            .on_prepaint(self.settings_anchor("Appearance", scroll.clone(), cx))
            .child(card_title("Appearance"))
            .child(
                row()
                    .gap_4()
                    .child(label("Accent color").flex_1())
                    .child(themes),
            );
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
                    ("Pop out / dock pane", "Ctrl+Shift+O"),
                    ("Cancel dragging", "Esc"),
                    ("Help", "F1"),
                ],
            ),
        ] {
            let mut group = card().gap_2().child(card_title(heading).pb_1());
            for (name, shortcut) in shortcuts {
                group = group.child(
                    row()
                        .h(px(28.))
                        .gap_4()
                        .child(label(name).flex_1())
                        .child(kbd(shortcut)),
                );
            }
            if heading == "Navigation" {
                for tab in [Tab::Home, Tab::Practice, Tab::Saves, Tab::Settings] {
                    if let Some(shortcut) = self.bindings.for_tab(tab) {
                        group = group.child(
                            row()
                                .h(px(28.))
                                .gap_4()
                                .child(label(tab.label()).flex_1())
                                .child(kbd(shortcut.to_string())),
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
        let wide = f32::from(window.viewport_size().width) - 216. - 32. >= 820.;
        page = page.max_w(px(1120.)).child(
            div()
                .flex()
                .gap_4()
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
        column()
            .flex_1()
            .child(page_header().child(page_title("Settings")))
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .vertical_scrollbar(&scroll)
                    .child(page),
            )
            .into_any_element()
    }
    fn ds1_shortcuts_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::{
            ds1_practice::{Action as Practice, Preference},
            hotkey::SHORTCUTS,
        };
        let context = self.context();
        let scroll = self.scrolls.entry("settings".into()).or_default().clone();
        let mut content = card().id("settings-ds1-shortcuts").on_prepaint(self.settings_anchor("DS1 shortcuts", scroll, cx))
            .child(card_title("Dark Souls Remastered global shortcuts"))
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
        let compact =
            window.viewport_size().width < px(900.) || window.viewport_size().height < px(600.);
        let mut tabs = row().gap_1();
        for section in Section::ALL
            .into_iter()
            .filter(|s| s.available(context.game))
        {
            if section == Section::AttachOptions {
                tabs = tabs.child(div().w(px(1.)).h(px(18.)).mx_1().bg(rgb(BORDER)));
            }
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
        let attached = self.snapshot.connection.is_some();
        let (status, status_color) = if attached {
            if context.game == Game::DarkSouls1 && !self.snapshot.ds1_ready {
                ("Loading", 0xe0b25c)
            } else {
                ("Attached", 0x5cc98a)
            }
        } else {
            ("Not attached", 0x6b6873)
        };
        let connection = row()
            .flex_shrink_0()
            .gap_2()
            .child(
                div()
                    .w(px(if compact { 168. } else { 208. }))
                    .flex_shrink_0()
                    .child(self.game_picker(cx)),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .px_1()
                    .child(div().size(px(8.)).rounded_full().bg(rgb(status_color)))
                    .child(muted(status)),
            )
            .child(
                self.button(
                    "practice-scan",
                    if attached { "Detach" } else { "Scan" },
                    if attached {
                        Action::Detach
                    } else {
                        Action::Scan
                    },
                    self.pending.is_none(),
                    cx,
                )
                .when(!attached, |s| s.icon(icon("refresh")))
                .accessibility_label(if attached { "Detach" } else { "Scan" }),
            );
        // Narrow windows give the tab strip the whole header and move the
        // connection controls down into the toolbar.
        let (header_connection, toolbar_connection) = if compact {
            (None, Some(connection))
        } else {
            (Some(connection), None)
        };
        let header = page_header()
            .gap_2()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("practice-tabs")
                            .size_full()
                            .flex()
                            .items_center()
                            .overflow_x_scroll()
                            .child(tabs.pr_6()),
                    )
                    // Fade the trailing edge so clipped tabs read as scrollable.
                    .child(div().absolute().top_0().right_0().h_full().w(px(28.)).bg(
                        linear_gradient(
                            90.,
                            linear_color_stop(rgba(BG << 8), 0.),
                            linear_color_stop(rgb(BG), 1.),
                        ),
                    )),
            )
            .children(header_connection);
        let mut page = column()
            .flex_1()
            .min_h_0()
            .gap_3()
            .p_4()
            .when(compact, |s| s.gap_2().p_3());
        if self.snapshot.scanned && !attached {
            page = page.child(self.attach_feedback(cx));
        }
        let search = div()
            .w(px(SEARCH_WIDTH))
            .flex_shrink_1()
            .min_w(px(140.))
            .child(
                self.input(
                    context,
                    Field::Filter,
                    self.workspace.feature().filter.clone(),
                    "Search",
                    window,
                    cx,
                )
                .prefix(icon("search").text_color(rgb(MUTED))),
            );
        let mut toolbar = row().flex_shrink_0().flex_wrap().gap_2();
        let segment = |this: &Self, id: &'static str, text: &str, action: Action, on: bool| {
            this.button(id, text.to_owned(), action, true, cx)
                .ghost()
                .selected(on)
        };
        let has_layout = match context.section {
            Section::Travel | Section::Items => {
                let library = self.workspace.feature().library;
                let (a, b, a_label, b_label) = if context.section == Section::Travel {
                    (
                        Library::Checkpoints,
                        Library::Bosses,
                        library::checkpoint_label(context.game),
                        "Bosses",
                    )
                } else {
                    (Library::Items, Library::Categories, "Items", "Categories")
                };
                toolbar = toolbar.child(search).child(
                    row()
                        .gap_1()
                        .child(segment(
                            self,
                            "library-a",
                            a_label,
                            Action::Library(context, a),
                            library == a,
                        ))
                        .child(segment(
                            self,
                            "library-b",
                            b_label,
                            Action::Library(context, b),
                            library == b,
                        )),
                );
                true
            }
            Section::Events => {
                let log = self.workspace.feature().show_event_log;
                toolbar = toolbar.child(search).child(
                    row()
                        .gap_1()
                        .child(segment(
                            self,
                            "event-flags",
                            "Flags",
                            Action::ShowLog(false),
                            !log,
                        ))
                        .child(segment(
                            self,
                            "event-log",
                            "Event log",
                            Action::ShowLog(true),
                            log,
                        )),
                );
                !log
            }
            Section::Diagnostics | Section::Help => false,
            _ => {
                toolbar = toolbar.child(search);
                true
            }
        };
        let pinned = self.pins.contains(context.section);
        toolbar = toolbar
            .child(div().flex_1())
            .children(toolbar_connection)
            .child(
                self.icon_button(
                    "pin-current",
                    "pin",
                    if pinned {
                        "Unpin from sidebar"
                    } else {
                        "Pin to sidebar"
                    },
                    Action::Pin(PinEdit::Toggle(context.section)),
                    true,
                    cx,
                )
                .when(pinned, |s| {
                    s.icon(icon("pin").text_color(rgb(self.appearance.accent())))
                }),
            )
            .when(has_layout, |s| {
                s.child(self.icon_button(
                    "reset-layout",
                    "refresh",
                    "Reset pane layout",
                    Action::ResetLayout(context),
                    true,
                    cx,
                ))
            });
        page = page.child(toolbar);
        let body = match context.section {
            Section::Help => self.help_view(cx),
            Section::Diagnostics => self.diagnostics_view(cx),
            Section::Events if self.workspace.feature().show_event_log => self.events_view(cx),
            _ => self.layout_view(context, window, cx),
        };
        column()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(page.child(body))
            .into_any_element()
    }
    fn help_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut shortcuts = card().gap_2().child(card_title("Keyboard").pb_1());
        for (shortcut, description) in [
            ("Ctrl+K", "Open or close the command palette"),
            ("↑ / ↓", "Select a palette result"),
            ("Enter / Esc", "Activate a result or dismiss the palette"),
            ("Ctrl+1–9", "Jump to a sidebar pin"),
            ("Ctrl+Tab", "Switch feature tabs"),
            ("F6", "Switch browser panes"),
            ("Ctrl+F6", "Focus the next pane"),
            ("Ctrl+Shift+O", "Pop out or dock the focused pane"),
            ("F12", "Find a theme"),
        ] {
            shortcuts = shortcuts.child(
                row()
                    .h(px(28.))
                    .gap_4()
                    .child(label(description).flex_1())
                    .child(kbd(shortcut)),
            );
        }
        let tips = card()
            .child(card_title("Tips"))
            .child(muted("Search features, games, commands, bosses, checkpoints, items, and individual controls. Use > for commands, @ for games, and # for the game library. Hover a control to reveal the terminal button that copies its CLI command."))
            .child(muted("Drag a pane header to rearrange it and a divider to resize. Use the pop-out button or drag outside the window to detach a pane. Escape cancels dragging."))
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(self.button("help-terminal", "Open Gubtool terminal tools", Action::Go(Destination::Terminal), true, cx).icon(icon("terminal")))
                    .child(self.button("help-settings", "All keyboard shortcuts", Action::Go(Destination::Tab(Tab::Settings)), true, cx).ghost()),
            );
        div()
            .id("help-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                column()
                    .max_w(px(720.))
                    .gap_4()
                    .child(shortcuts)
                    .child(tips),
            )
            .into_any_element()
    }
    fn diagnostics_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut view = card().max_w(px(720.)).child(card_title("Process"));
        if self.snapshot.connection.is_some() {
            for (name, value) in &self.snapshot.diagnostics {
                view = view.child(
                    row()
                        .min_h(px(28.))
                        .gap_4()
                        .child(muted(*name).w(px(140.)).flex_shrink_0())
                        .child(label(value.clone())),
                );
            }
        } else {
            view = view.child(muted("Attach to a game to see its process diagnostics."));
        }
        column()
            .flex_1()
            .min_h_0()
            .child(
                view.child(
                    row().child(
                        self.button(
                            "terminal",
                            "Open Gubtool terminal tools",
                            Action::Go(Destination::Terminal),
                            true,
                            cx,
                        )
                        .icon(icon("terminal")),
                    ),
                ),
            )
            .into_any_element()
    }
    fn events_view(&self, cx: &Context<Self>) -> AnyElement {
        use veyveytool_core::events::Action as Log;
        let mut view = column().flex_1().gap_1().child(
            row()
                .gap_2()
                .pb_2()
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
                    .min_h(px(ROW_HEIGHT))
                    .gap_4()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(muted(time.clone()).w(px(100.)))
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
                                        .gap_2()
                                        .child(kbd("↑ ↓"))
                                        .child(muted("Navigate").text_size(px(12.)))
                                        .child(kbd("Enter").ml_2())
                                        .child(muted("Open").text_size(px(12.)))
                                        .child(div().flex_1())
                                        .child(kbd("Esc"))
                                        .child(muted("Close").text_size(px(12.))),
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
