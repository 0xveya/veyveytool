use super::*;
use gpui::component::ElementExt as _;
use gpui::component::menu::DropdownMenu as _;
use gpui::component::menu::{ContextMenuExt as _, PopupMenu};
use gpui::component::switch::Switch;
use veyveytool_core::sidebar::Group as SidebarGroup;
use widgets::{card, card_title, kbd, page_header, page_title};

impl Desktop {
    pub(super) fn main_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let rail = self.pins.is_rail();
        let palette = if rail {
            self.icon_button(
                "palette",
                "search",
                "Search · Ctrl+K · > Commands · @ Games · # Library",
                Action::Palette(String::new()),
                true,
                cx,
            )
            .w_full()
            .into_any_element()
        } else {
            Button::new("palette")
                .w_full()
                .accessibility_label("Search anything")
                .tooltip("Search features and controls · > Commands · @ Games · # Library")
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(icon("search"))
                        .child(label("Search").text_color(rgb(MUTED)))
                        .child(div().flex_1())
                        .child(kbd("Ctrl+K")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.action(Action::Palette(String::new()), window, cx)
                }))
                .into_any_element()
        };
        let mut nav = column().gap_1().child(palette);
        nav = nav.child(div().h_2());
        for tab in [Tab::Home, Tab::Practice] {
            nav = nav.child(self.nav(
                format!("nav-{tab:?}"),
                tab.label(),
                match tab {
                    Tab::Home => "home",
                    Tab::Practice => "tools",
                    _ => "saves",
                },
                Action::Go(Destination::Tab(tab)),
                location.tab == tab && self.open_custom.is_none(),
                cx,
            ));
        }
        for group in self.pins.groups().to_vec() {
            nav = nav.child(self.sidebar_group(group, cx));
        }
        let toggle = self
            .icon_button(
                "sidebar-toggle",
                if rail {
                    "sidebar-open"
                } else {
                    "sidebar-close"
                },
                if rail {
                    "Expand sidebar · Ctrl+B"
                } else {
                    "Collapse sidebar · Ctrl+B"
                },
                Action::Pin(PinEdit::ToggleRail),
                true,
                cx,
            )
            .small();
        let brand = if rail {
            row()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .justify_center()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(toggle)
        } else {
            row()
                .h(px(HEADER_HEIGHT))
                .flex_shrink_0()
                .pl_4()
                .pr_2()
                .gap_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(
                    img(self.app_icon.clone())
                        .size(px(22.))
                        .rounded(px(6.))
                        .object_fit(ObjectFit::Cover),
                )
                .child(label("veyveytool").font_weight(FontWeight::SEMIBOLD))
                .child(div().flex_1())
                .child(toggle)
        };
        let sidebar = column()
            .w(px(self.sidebar_width(window)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(SURFACE))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(brand)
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
                    .children(self.update_button(self.pins.is_rail(), cx))
                    .child(self.nav(
                        "settings",
                        "Settings",
                        "settings",
                        Action::Go(Destination::Tab(Tab::Settings)),
                        location.tab == Tab::Settings,
                        cx,
                    )),
            );
        let custom = self.open_custom.filter(|id| self.custom.get(*id).is_some());
        let page = match location.tab {
            _ if custom.is_some() => self.custom_view(custom.unwrap_or_default(), window, cx),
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
                        .child(label("Save management is coming soon")),
                )
                .into_any_element(),
            Tab::Practice => self.practice_view(window, cx),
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
                    .child(self.status_line(cx)),
            )
            .into_any_element()
    }
    pub(super) fn set_status(&mut self, message: String, error: bool) {
        self.status = message.clone();
        self.observed_status = message.clone();
        self.notification =
            (!message.is_empty()).then(|| service::Notification::new(message, error));
    }

    pub(super) fn sync_status(&mut self) {
        if self.status != self.observed_status {
            self.set_status(self.status.clone(), false);
        }
    }

    pub(super) fn status_line(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.sync_status();
        if let Some(notice) = &self.notification
            && !notice.error
            && self.notification_timer != Some(notice.at)
        {
            let at = notice.at;
            self.notification_timer = Some(at);
            let remaining = std::time::Duration::from_secs(4).saturating_sub(at.elapsed());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(remaining).await;
                let _ = this.update(cx, |this, cx| {
                    // Keep "Working…"-style progress up while a request is in
                    // flight; the next render re-arms the timer once it ends.
                    if this.pending.is_some() {
                        this.notification_timer = None;
                        return;
                    }
                    if this
                        .notification
                        .as_ref()
                        .is_some_and(|notice| notice.at == at)
                    {
                        this.notification = None;
                        cx.notify();
                        cx.refresh_windows();
                    }
                });
            })
            .detach();
        }
        let (text, error) = self
            .notification
            .as_ref()
            .map_or(("Ready".to_string(), false), |notice| {
                (notice.message.clone(), notice.error)
            });
        let tooltip = text.clone();
        row()
            .id("status-line")
            .h(px(26.))
            .flex_shrink_0()
            .px_4()
            .gap_2()
            .border_t_1()
            .border_color(rgb(BORDER))
            .text_size(px(12.))
            .text_color(if error {
                Theme::global(cx).danger
            } else {
                rgb(MUTED).into()
            })
            .child(label(text).truncate())
            .tooltip(move |window, cx| {
                gpui::component::tooltip::Tooltip::new(tooltip.clone()).build(window, cx)
            })
            .into_any_element()
    }

    /// Sidebar width: an icon rail when collapsed.
    pub(super) fn sidebar_width(&self, window: &Window) -> f32 {
        if self.pins.is_rail() {
            56.
        } else if window.viewport_size().width < px(900.) {
            196.
        } else {
            216.
        }
    }

    fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
    fn settings_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let page_scroll = self.scrolls.entry("settings".into()).or_default().clone();
        let wide = f32::from(window.viewport_size().width) >= 1100.;
        let height =
            (f32::from(window.viewport_size().height) - HEADER_HEIGHT - 26. - 32.).max(320.);
        let shortcuts_scroll = self
            .scrolls
            .entry("settings-shortcuts".into())
            .or_default()
            .clone();
        let controls_scroll = self
            .scrolls
            .entry("settings-controls".into())
            .or_default()
            .clone();
        let scroll = if wide {
            controls_scroll.clone()
        } else {
            page_scroll.clone()
        };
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
        let mut appearance = card()
            .id("settings-appearance")
            .on_prepaint(self.settings_anchor("Appearance", scroll.clone(), cx))
            .child(card_title("Appearance"))
            .child(
                row()
                    .gap_4()
                    .child(label("Accent color").flex_1())
                    .child(themes),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        img(self.app_icon.clone())
                            .size(px(28.))
                            .rounded(px(6.))
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(label("App icon").flex_1())
                    .child({
                        let desktop = cx.entity();
                        Button::new("app-icon-change")
                            .small()
                            .label("Change icon")
                            .dropdown_caret(true)
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                menu.item(
                                    Desktop::menu_action(
                                        &desktop,
                                        "Paste image",
                                        Action::PasteImage(APP_ICON),
                                    )
                                    .icon(icon("paste")),
                                )
                                .item(
                                    Desktop::menu_action(
                                        &desktop,
                                        "Choose a file…",
                                        Action::EditImage(APP_ICON),
                                    )
                                    .icon(icon("image")),
                                )
                                .separator()
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Reset to default",
                                    Action::ResetAppIcon,
                                ))
                            })
                    }),
            );
        if let Some((_, path)) = self.image_edit.clone().filter(|(id, _)| *id == APP_ICON) {
            appearance = appearance.child(
                row()
                    .gap_2()
                    .child(
                        div().flex_1().child(
                            self.input(
                                self.context(),
                                Field::ImagePath(APP_ICON),
                                path,
                                "Path to a PNG, JPG, WebP, GIF or SVG",
                                window,
                                cx,
                            )
                            .small(),
                        ),
                    )
                    .child(
                        self.button(
                            "app-icon-use",
                            "Use image",
                            Action::ConfirmImage(APP_ICON),
                            true,
                            cx,
                        )
                        .small()
                        .primary(),
                    ),
            );
        }
        let mut keys = column().gap_2();
        for (heading, shortcuts) in self.shortcut_groups() {
            let mut group = column().gap_2();
            for (name, shortcut) in shortcuts {
                group = group.child(
                    row()
                        .min_h(px(28.))
                        .gap_4()
                        .child(label(name).flex_1())
                        .child(kbd(shortcut)),
                );
            }
            keys = keys.child(
                group
                    .id(SharedString::from(format!("settings-{heading}")))
                    .on_prepaint(self.settings_anchor(
                        heading,
                        if wide {
                            shortcuts_scroll.clone()
                        } else {
                            scroll.clone()
                        },
                        cx,
                    )),
            );
        }
        let keyboard = card()
            .child(card_title("Keyboard shortcuts"))
            .when(wide, |s| s.h_full())
            .child(
                div()
                    .id("settings-shortcut-list")
                    .min_h_0()
                    .when(wide, |s| s.flex_1().overflow_y_scroll())
                    .when(wide, |s| s.track_scroll(&shortcuts_scroll))
                    .when(wide, |s| s.vertical_scrollbar(&shortcuts_scroll))
                    .child(keys.pr(px(10.))),
            );
        // Right padding keeps the cards out of the scrollbar's lane.
        let mut controls = column()
            .gap_4()
            .when(wide, |s| s.min_h(px(height)).pr(px(14.)));
        #[cfg(feature = "inspector")]
        {
            controls = controls.child(self.game_folders_view(window, cx));
        }
        controls = controls
            .child(appearance)
            .child(self.updates_view(scroll.clone(), window, cx))
            .child(self.hotkeys_view(window, cx))
            .child(self.startup_spawn_view(scroll.clone(), cx).flex_1());
        if self.context().game == Game::DarkSouls1 {
            controls = controls.child(self.ds1_shortcuts_view(scroll.clone(), window, cx));
        }
        let page = div()
            .flex()
            .w_full()
            .max_w(px(1800.))
            .gap_4()
            .p_4()
            .when(wide, |s| s.h(px(height + 32.)).items_stretch())
            .when(!wide, |s| s.flex_col())
            .child(
                div()
                    .id("settings-controls")
                    .min_w_0()
                    .when(wide, |s| s.flex_1().h_full().overflow_y_scroll())
                    .when(wide, |s| s.track_scroll(&controls_scroll))
                    .when(wide, |s| s.vertical_scrollbar(&controls_scroll))
                    .child(controls),
            )
            .child(
                div()
                    .min_w_0()
                    .when(wide, |s| s.flex_1().h_full())
                    .child(keyboard),
            );
        column()
            .flex_1()
            .child(page_header().child(page_title("Settings")))
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&page_scroll)
                    .vertical_scrollbar(&page_scroll)
                    .child(page),
            )
            .into_any_element()
    }
    /// Every game's new-game item spawn in one place, whichever game is
    /// selected, so a spawn can always be found and switched off.
    fn startup_spawn_view(
        &mut self,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut content = card()
            .id("settings-startup-spawn")
            .gap_2()
            .on_prepaint(self.settings_anchor("Startup spawn", scroll, cx))
            .child(card_title("Startup spawn"));
        for game in veyveytool_core::custom::GAMES {
            content = content.child(
                row()
                    .gap_3()
                    .items_start()
                    .child(
                        div()
                            .w(px(44.))
                            .pt(px(10.))
                            .flex_shrink_0()
                            .child(muted(veyveytool_core::custom::game_label(game))),
                    )
                    .child(div().flex_1().child(self.startup_spawn_row(game, cx))),
            );
        }
        content
    }
    /// Global hotkeys for any game, registered with the detected desktop.
    fn hotkeys_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let desktop = self.desktop_kind;
        let context = self.context();
        let mut list = column().gap_1();
        for index in 0..self.hotkeys.entries.len() {
            let hotkey = self.hotkeys.entries[index].clone();
            list = list.child(
                column()
                    .gap_2()
                    .py_1()
                    .border_b_1()
                    .border_color(rgb(DIVIDER))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(veyveytool_core::desktop_hotkeys::display_name(
                                    &hotkey.command,
                                ))
                                .flex_1()
                                .truncate(),
                            )
                            .child({
                                // Which games the hotkey runs in; games without the
                                // command are disabled and simply skipped.
                                let available =
                                    veyveytool_core::desktop_hotkeys::games_with(&hotkey.command);
                                let targets = hotkey.targets();
                                let mut chips = row().gap_0p5().flex_shrink_0();
                                for g in veyveytool_core::custom::GAMES {
                                    let id = veyveytool_core::route::game_id(g);
                                    let has = available.iter().any(|a| a == id);
                                    chips = chips.child(
                                        self.button(
                                            format!("hotkey-{index}-game-{id}"),
                                            veyveytool_core::custom::game_label(g),
                                            Action::ToggleHotkeyGame(index, g),
                                            has,
                                            cx,
                                        )
                                        .xsmall()
                                        .ghost()
                                        .selected(has && targets.iter().any(|t| t == id))
                                        .tooltip(if has {
                                            format!("Run in {g}")
                                        } else {
                                            format!("{g} has no {}", hotkey.command)
                                        }),
                                    );
                                }
                                chips
                            }),
                    )
                    .child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .when(hotkey.value.is_some(), |s| {
                                s.child(
                                    div().w(px(84.)).child(
                                        self.input(
                                            context,
                                            Field::HotkeyValue(index),
                                            hotkey.value.clone().unwrap_or_default(),
                                            "Value",
                                            window,
                                            cx,
                                        )
                                        .small()
                                        .text_center(),
                                    ),
                                )
                            })
                            .child(self.capture_field(
                                format!("hotkey-combo-{index}"),
                                &hotkey.combo,
                                super::capture::Capture::Global(index),
                                cx,
                            ))
                            .child(self.capture_field(
                                format!("hotkey-pad-{index}"),
                                &hotkey.pad,
                                super::capture::Capture::Pad(index),
                                cx,
                            ))
                            .child(
                                row()
                                    .gap_2()
                                    .child(muted("Flash").text_size(px(12.)))
                                    .child(
                                        Switch::new(SharedString::from(format!(
                                            "hotkey-flash-{index}"
                                        )))
                                        .small()
                                        .accessibility_label("Flash the control when a hotkey runs")
                                        .tooltip("Flash matching controls when any hotkey runs")
                                        .checked(self.hotkeys.flash)
                                        .on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.action(Action::ToggleHotkeyFlash, window, cx)
                                            }),
                                        ),
                                    ),
                            )
                            .child(div().flex_1())
                            .child(
                                self.icon_button(
                                    format!("hotkey-remove-{index}"),
                                    "close",
                                    "Remove hotkey",
                                    Action::RemoveHotkey(index),
                                    true,
                                    cx,
                                )
                                .small(),
                            ),
                    ),
            );
        }
        if self.hotkeys.entries.is_empty() {
            list = list.child(muted("No hotkeys yet"));
        }
        let explain = match desktop {
            veyveytool_core::desktop_hotkeys::Desktop::Kde => {
                "Creates launchers and opens KDE's Shortcuts settings so you can confirm each binding."
            }
            veyveytool_core::desktop_hotkeys::Desktop::Other => {
                "Copy the commands and add them in your desktop's custom shortcut settings."
            }
            veyveytool_core::desktop_hotkeys::Desktop::Windows => {
                "Active while veyveytool is open, including over borderless and exclusive fullscreen games (a low-level keyboard hook swallows the keys so the game does not see them). For hotkeys without the window, run \"veyveytool hotkeys listen\"."
            }
            _ => {
                "Adds the bindings to your desktop configuration. A backup is kept and Remove undoes it."
            }
        };
        card()
            .id("settings-global-hotkeys")
            .child(
                row()
                    .gap_2()
                    .child(card_title("Global hotkeys").flex_1())
                    .child(muted(format!("Detected: {}", desktop.label())).text_size(px(12.))),
            )
            .child(list)
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        self.button("hotkey-add", "Add hotkey", Action::AddHotkey, true, cx)
                            .icon(icon("add"))
                            .tooltip("Run a command from anywhere, even with the game focused"),
                    )
                    .child(div().flex_1())
                    .when(!self.hotkeys.entries.is_empty(), |s| {
                        s.child(
                            self.icon_button(
                                "hotkey-copy",
                                "copy",
                                "Copy commands",
                                Action::CopyHotkeyCommands,
                                true,
                                cx,
                            )
                            .tooltip(format!("Copy commands · {explain}")),
                        )
                    }),
            )
            .when(
                desktop != veyveytool_core::desktop_hotkeys::Desktop::Other
                    && !self.hotkeys.entries.is_empty(),
                |s| {
                    s.child(
                        row()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                self.button(
                                    "hotkey-apply",
                                    if desktop.in_process() {
                                        "Turn on".to_string()
                                    } else {
                                        format!("Apply to {}", desktop.label())
                                    },
                                    Action::ApplyHotkeys(false),
                                    !self.hotkeys.entries.is_empty() && !self.hotkeys_applying,
                                    cx,
                                )
                                .primary()
                                .tooltip(explain),
                            )
                            .child(
                                self.button(
                                    "hotkey-remove-all",
                                    if desktop.in_process() {
                                        "Pause"
                                    } else {
                                        "Remove"
                                    },
                                    Action::ApplyHotkeys(true),
                                    !self.hotkeys_applying,
                                    cx,
                                )
                                .ghost(),
                            )
                            .child(
                                self.button(
                                    "hotkey-open-settings",
                                    "Open shortcut settings",
                                    Action::OpenShortcutSettings,
                                    true,
                                    cx,
                                )
                                .ghost(),
                            ),
                    )
                },
            )
            .into_any_element()
    }
    fn ds1_shortcuts_view(
        &mut self,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use veyveytool_core::{
            ds1_practice::{Action as Practice, Preference},
            hotkey::SHORTCUTS,
        };
        let context = self.context();
        let mut content = card()
            .id("settings-ds1-shortcuts")
            .on_prepaint(self.settings_anchor("DS1 shortcuts", scroll, cx))
            .child(card_title("Dark Souls Remastered global shortcuts"))
            .child(
                self.button(
                    "ds1-shortcut-enable",
                    if self.snapshot.ds1_settings.global_hotkeys {
                        "Disable global hotkeys"
                    } else {
                        "Enable global hotkeys"
                    },
                    Action::Ds1Practice(Practice::Toggle(Preference::GlobalHotkeys)),
                    self.pending.is_none(),
                    cx,
                )
                .tooltip(
                    "Bindings run only while DSR is foreground and this workspace is attached",
                ),
            );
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
                    .child(
                        self.capture_field(
                            format!("edit-hotkey-{index}"),
                            &self
                                .snapshot
                                .ds1_settings
                                .hotkeys
                                .get(*name)
                                .cloned()
                                .unwrap_or_default(),
                            super::capture::Capture::Ds1(index),
                            cx,
                        ),
                    );
            }
            content = content.child(line);
        }
        content = content.child(row().gap_3().flex_wrap()
                .child(self.button("ds1-export-hotkeys", "Export Niri bindings", Action::Ds1Practice(Practice::ExportHotkeys), self.pending.is_none(), cx)
                    .tooltip("Other desktops can use exported commands with their shortcut settings"))
                .child(self.button("ds1-apply-hotkeys", "Apply to Niri", Action::Ds1Practice(Practice::ApplyNiri { remove: false }), self.pending.is_none(), cx)
                    .tooltip("Installs one managed Niri include and keeps a backup. Existing desktop bindings take precedence. Reapply after edits; disabling global hotkeys takes effect immediately."))
                .child(self.button("ds1-remove-hotkeys", "Remove Niri include", Action::Ds1Practice(Practice::ApplyNiri { remove: true }), self.pending.is_none(), cx)));
        content.into_any_element()
    }
    fn practice_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let context = self.context();
        let compact =
            window.viewport_size().width < px(900.) || window.viewport_size().height < px(600.);
        let mut tabs = row().gap_1().flex_shrink_0();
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
                    .child(muted(status))
                    .when(self.mock.is_some() && attached, |s| {
                        s.child(muted("Mock").text_size(px(11.)))
                    }),
            )
            .child(
                self.button(
                    "practice-scan",
                    if attached { "Detach" } else { "Attach" },
                    if attached {
                        Action::Detach
                    } else {
                        Action::Scan
                    },
                    self.pending.is_none(),
                    cx,
                )
                .when(!attached, |s| s.icon(icon("refresh")))
                .accessibility_label(if attached { "Detach" } else { "Attach" }),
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
            .when(compact, |header| {
                use gpui::component::menu::DropdownMenu as _;
                let desktop = cx.entity();
                header.child(
                    Button::new("practice-more")
                        .ghost()
                        .label("More")
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, _, _| {
                            for section in Section::ALL
                                .into_iter()
                                .filter(|s| s.available(context.game))
                            {
                                menu = menu.item(
                                    Self::menu_action(
                                        &desktop,
                                        section.label(),
                                        Action::Go(Destination::Feature(section)),
                                    )
                                    .checked(section == context.section),
                                );
                            }
                            menu
                        }),
                )
            })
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
            Section::Map => {
                let game = context.game;
                let map_toolbar = self.map_toolbar(game, cx);
                toolbar = toolbar.child(search).child(map_toolbar);
                true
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
            .when(has_layout, |s| s.child(self.layouts_menu(context, cx)));
        if has_layout && self.preset_name.is_some() {
            let draft = self.preset_name.clone().unwrap_or_default();
            toolbar = toolbar.child(
                row()
                    .w_full()
                    .gap_2()
                    .child(muted("Save layout as"))
                    .child(
                        div().w(px(220.)).child(
                            self.input(
                                context,
                                Field::PresetName,
                                draft,
                                "Layout name",
                                window,
                                cx,
                            )
                            .small(),
                        ),
                    )
                    .child(
                        self.button(
                            "preset-save",
                            "Save",
                            Action::ConfirmPreset(context),
                            true,
                            cx,
                        )
                        .small()
                        .primary(),
                    )
                    .child(
                        self.button("preset-cancel", "Cancel", Action::CancelPreset, true, cx)
                            .small()
                            .ghost(),
                    ),
            );
        }
        page = page.child(toolbar);
        if let Some(target) = self
            .scope_edit
            .as_ref()
            .map(|e| e.target)
            .filter(|t| matches!(t, super::map::ScopeTarget::MapInstance(_)))
            && context.section == Section::Map
            && let Some(editor) = self.scope_editor(target, window, cx)
        {
            page = page.child(editor);
        }
        let body = match context.section {
            Section::Help => self.help_view(window),
            Section::Diagnostics => self.diagnostics_view(),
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
    /// A sidebar row with move up/down buttons revealed on hover.
    fn reorderable(
        &self,
        key: String,
        item: AnyElement,
        arrows: Option<(Action, Action)>,
        drag: SidebarDrag,
        cx: &Context<Self>,
    ) -> AnyElement {
        let target = drag.item;
        let target_group = drag.group.clone();
        let drop_group = drag.group.clone();
        let accent = self.appearance.accent();
        div()
            .id(SharedString::from(format!("reorder-{key}")))
            .group("sidebar-item")
            .relative()
            .rounded_md()
            // Drag an item onto another to move it there.
            .on_drag(drag, |drag: &SidebarDrag, _, _, cx| {
                let label = drag.label.clone();
                cx.new(|_| DragPreview(label))
            })
            .drag_over::<SidebarDrag>(move |style, dragged, _, _| {
                if dragged.accepts(target, &target_group) {
                    style.bg(rgba((accent << 8) | 0x30))
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, dragged: &SidebarDrag, window, cx| {
                if dragged.accepts(target, &drop_group)
                    && let Some(action) = this.sidebar_drop(dragged.item, target)
                {
                    this.action(action, window, cx);
                }
            }))
            .child(item)
            .children(arrows.map(|(up, down)| {
                row()
                    .absolute()
                    .top_0()
                    .right_1()
                    .h_full()
                    .gap_0p5()
                    .opacity(0.)
                    .group_hover("sidebar-item", |s| s.opacity(1.))
                    .child(
                        self.icon_button(format!("{key}-up"), "arrow-up", "Move up", up, true, cx)
                            .xsmall(),
                    )
                    .child(
                        self.icon_button(
                            format!("{key}-down"),
                            "arrow-down",
                            "Move down",
                            down,
                            true,
                            cx,
                        )
                        .xsmall(),
                    )
            }))
            .into_any_element()
    }
    /// A collapsible, reorderable sidebar group (T3 Code style).
    fn sidebar_group(&self, group: SidebarGroup, cx: &Context<Self>) -> AnyElement {
        let location = self.workspace.location;
        let game = location.context.game;
        let collapsed = self.pins.is_collapsed(group);
        let position = self
            .pins
            .groups()
            .iter()
            .position(|g| *g == group)
            .unwrap_or(0);
        let last = self.pins.groups().len().saturating_sub(1);
        let workspaces: Vec<_> = self
            .custom
            .entries
            .iter()
            .filter(|w| w.for_game(game))
            .collect();
        let count = match group {
            SidebarGroup::Pinned => self
                .pins
                .pins()
                .iter()
                .filter(|s| s.available(game))
                .count(),
            SidebarGroup::Workspaces => workspaces.len(),
        };
        let key = format!("{group:?}");
        let header = row()
            .id(SharedString::from(format!("group-{key}")))
            .group("sidebar-group")
            .relative()
            .h(px(28.))
            .mt_3()
            .pl_2()
            .pr_1()
            .gap_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Pin(PinEdit::Collapse(group)), window, cx)
            }))
            .child(
                icon(if collapsed { "chevron" } else { "expand" })
                    .size(px(14.))
                    .text_color(rgb(MUTED)),
            )
            .child(muted(group.label()).text_size(px(12.)))
            .child(muted(count.to_string()).text_size(px(11.)))
            .child(div().flex_1())
            .when(group == SidebarGroup::Workspaces, |s| {
                s.child(
                    self.icon_button(
                        "new-custom",
                        "add",
                        "New workspace",
                        Action::NewCustom,
                        true,
                        cx,
                    )
                    .xsmall(),
                )
            })
            // Secondary actions overlay the header on hover instead of taking
            // space from the title.
            .child(
                row()
                    .absolute()
                    .top_0()
                    .right(px(if group == SidebarGroup::Workspaces {
                        26.
                    } else {
                        4.
                    }))
                    .h_full()
                    .gap_0p5()
                    .pl_2()
                    .bg(rgb(HOVER))
                    .opacity(0.)
                    .group_hover("sidebar-group", |s| s.opacity(1.))
                    .when(group == SidebarGroup::Workspaces, |s| {
                        s.child(
                            self.icon_button(
                                "workspace-picker",
                                "search",
                                "Find a workspace · Ctrl+P",
                                Action::WorkspacePicker,
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                        .child(
                            self.icon_button(
                                "import-custom",
                                "paste",
                                "Paste a workspace share code",
                                Action::ImportCustom,
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    })
                    .when(position > 0, |s| {
                        s.child(
                            self.icon_button(
                                format!("group-up-{key}"),
                                "arrow-up",
                                "Move group up",
                                Action::Pin(PinEdit::MoveGroup(group, -1)),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    })
                    .when(position < last, |s| {
                        s.child(
                            self.icon_button(
                                format!("group-down-{key}"),
                                "arrow-down",
                                "Move group down",
                                Action::Pin(PinEdit::MoveGroup(group, 1)),
                                true,
                                cx,
                            )
                            .xsmall(),
                        )
                    }),
            );
        let rail = self.pins.is_rail();
        let mut body = column().gap_1();
        if !collapsed || rail {
            match group {
                SidebarGroup::Pinned => {
                    for (index, section) in self.pins.pins().iter().copied().enumerate() {
                        if !section.available(game) {
                            continue;
                        }
                        let item = self.nav(
                            format!("pin-{index}"),
                            section.label(),
                            section_icon(section),
                            Action::Go(Destination::Feature(section)),
                            location.tab == Tab::Practice
                                && location.context.section == section
                                && self.open_custom.is_none(),
                            cx,
                        );
                        body = body.child(self.reorderable(
                            format!("pin-{index}"),
                            item.into_any_element(),
                            (!rail).then_some((
                                Action::Pin(PinEdit::Move(section, -1)),
                                Action::Pin(PinEdit::Move(section, 1)),
                            )),
                            SidebarDrag {
                                item: SidebarItem::Pin(section),
                                group: SharedString::default(),
                                label: section.label().into(),
                            },
                            cx,
                        ));
                    }
                }
                SidebarGroup::Workspaces => {
                    let mut sorted = workspaces.clone();
                    // Group by run but keep the user's order within a run.
                    sorted.sort_by(|a, b| a.run.cmp(&b.run));
                    let mut run = None;
                    for workspace in sorted {
                        if rail {
                            let id = workspace.id;
                            let selected = self.open_custom == Some(id);
                            let item = div()
                                .id(SharedString::from(format!("custom-menu-{id}")))
                                .w_full()
                                .context_menu(workspace_menu(cx.entity(), id))
                                .child(
                                    Button::new(SharedString::from(format!("custom-{id}")))
                                        .ghost()
                                        .selected(selected)
                                        .w_full()
                                        .accessibility_label(workspace.name.clone())
                                        .tooltip(workspace.name.clone())
                                        .child(
                                            row()
                                                .w_full()
                                                .justify_center()
                                                .text_color(rgb(if selected {
                                                    self.appearance.accent()
                                                } else {
                                                    TEXT
                                                }))
                                                .child(workspace_icon(workspace)),
                                        )
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.action(Action::OpenCustom(id), window, cx)
                                        })),
                                );
                            body = body.child(self.reorderable(
                                format!("custom-{id}"),
                                item.into_any_element(),
                                None,
                                SidebarDrag {
                                    item: SidebarItem::Workspace(id),
                                    group: workspace.run.clone().into(),
                                    label: workspace.name.clone().into(),
                                },
                                cx,
                            ));
                            continue;
                        }
                        if !workspace.run.is_empty() && run != Some(workspace.run.as_str()) {
                            body = body.child(
                                muted(workspace.run.clone())
                                    .text_size(px(11.))
                                    .pl(px(36.))
                                    .pt_1()
                                    .truncate(),
                            );
                        }
                        run = Some(workspace.run.as_str());
                        let id = workspace.id;
                        let selected = self.open_custom == Some(id);
                        body = body.child(
                            self.reorderable(
                                format!("custom-{id}"),
                                div()
                                    .id(SharedString::from(format!("custom-menu-{id}")))
                                    .w_full()
                                    .child(
                                        Button::new(SharedString::from(format!("custom-{id}")))
                                            .ghost()
                                            .selected(selected)
                                            .w_full()
                                            .accessibility_label(workspace.name.clone())
                                            .child(
                                                row()
                                                    .w_full()
                                                    .gap_3()
                                                    .text_color(rgb(if selected {
                                                        self.appearance.accent()
                                                    } else {
                                                        TEXT
                                                    }))
                                                    .child(workspace_icon(workspace))
                                                    .child(
                                                        label(workspace.name.clone()).truncate(),
                                                    ),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.action(Action::OpenCustom(id), window, cx)
                                            }))
                                            .into_any_element(),
                                    )
                                    .context_menu(workspace_menu(cx.entity(), id))
                                    .into_any_element(),
                                Some((Action::MoveWorkspace(id, -1), Action::MoveWorkspace(id, 1))),
                                SidebarDrag {
                                    item: SidebarItem::Workspace(id),
                                    group: workspace.run.clone().into(),
                                    label: workspace.name.clone().into(),
                                },
                                cx,
                            ),
                        );
                    }
                }
            }
        }
        if self.pins.is_rail() {
            return column()
                .gap_1()
                .child(div().mt_2().mb_1().mx_2().h(px(1.)).bg(rgb(BORDER)))
                .child(body)
                .into_any_element();
        }
        column().child(header).child(body).into_any_element()
    }
    /// Saved layouts for the current feature, plus share and reset actions.
    fn layouts_menu(&self, context: FeatureContext, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let names: Vec<String> = self
            .presets
            .for_context(context)
            .map(|p| p.name.clone())
            .collect();
        Button::new("layouts-menu")
            .ghost()
            .icon(icon("dashboard"))
            .tooltip("Layouts")
            .accessibility_label("Layouts")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                if names.is_empty() {
                    menu = menu.label("No saved layouts yet");
                }
                for name in &names {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        name.clone(),
                        Action::ApplyPreset(context, name.clone()),
                    ));
                }
                menu = menu
                    .separator()
                    .item(Desktop::menu_action(
                        &desktop,
                        "Save current layout…",
                        Action::SavePreset,
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Copy layout share code",
                        Action::ExportLayout(context),
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Paste layout from clipboard",
                        Action::ImportLayout(context),
                    ))
                    .item(Desktop::menu_action(
                        &desktop,
                        "Reset to default",
                        Action::ResetLayout(context),
                    ));
                if !names.is_empty() {
                    let desktop = desktop.clone();
                    let names = names.clone();
                    menu = menu.separator().submenu(
                        "Delete layout",
                        window,
                        cx,
                        move |mut menu, _, _| {
                            for name in &names {
                                menu = menu.item(Desktop::menu_action(
                                    &desktop,
                                    name.clone(),
                                    Action::DeletePreset(context, name.clone()),
                                ));
                            }
                            menu
                        },
                    );
                }
                menu
            })
            .into_any_element()
    }
    fn custom_view(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::{custom::Slot, workspace::Feature};
        let Some(workspace) = self.custom.get(id).cloned() else {
            return div().into_any_element();
        };
        let desktop = cx.entity();
        let game = self.context().game;
        let icon_menu = {
            let desktop = desktop.clone();
            let has_image = workspace.image.is_some();
            Button::new("custom-icon")
                .ghost()
                .accessibility_label("Workspace icon")
                .tooltip("Change icon")
                .child(workspace_icon(&workspace))
                .dropdown_menu(move |mut menu, _, _| {
                    for glyph in WORKSPACE_GLYPHS {
                        menu = menu.item(
                            Desktop::menu_action(
                                &desktop,
                                glyph_label(glyph),
                                Action::SetGlyph(id, glyph),
                            )
                            .icon(icon(glyph)),
                        );
                    }
                    menu = menu
                        .separator()
                        .item(
                            Desktop::menu_action(&desktop, "Paste image", Action::PasteImage(id))
                                .icon(icon("paste")),
                        )
                        .item(
                            Desktop::menu_action(
                                &desktop,
                                "Use an image file…",
                                Action::EditImage(id),
                            )
                            .icon(icon("image")),
                        );
                    if has_image {
                        menu = menu.item(Desktop::menu_action(
                            &desktop,
                            "Remove image",
                            Action::ClearImage(id),
                        ));
                    }
                    menu
                })
        };
        fn sections(game: Game) -> impl Iterator<Item = Section> {
            Section::ALL.into_iter().filter(move |s| {
                s.available(game) && !matches!(s, Section::Help | Section::Diagnostics)
            })
        }
        fn panes(context: FeatureContext) -> Vec<Pane> {
            Feature::new(context).default_layout().values()
        }
        let add_menu = {
            let desktop = desktop.clone();
            Button::new("custom-add")
                .icon(icon("add"))
                .label("Add pane")
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, window, cx| {
                    for section in sections(game) {
                        let context = FeatureContext { game, section };
                        let desktop = desktop.clone();
                        menu = menu.submenu(section.label(), window, cx, move |mut menu, _, _| {
                            for pane in panes(context) {
                                menu = menu.item(Desktop::menu_action(
                                    &desktop,
                                    pane.label(),
                                    Action::AddSlot(id, Slot::pane(context, pane)),
                                ));
                            }
                            menu
                        });
                    }
                    menu = menu.separator().item(Desktop::menu_action(
                        &desktop,
                        "Notes",
                        Action::AddSlot(id, Slot::Notes),
                    ));
                    let others: Vec<Game> = veyveytool_core::custom::GAMES
                        .into_iter()
                        .filter(|g| *g != game)
                        .collect();
                    let desktop = desktop.clone();
                    menu.separator().submenu(
                        "Other games",
                        window,
                        cx,
                        move |mut menu, window, cx| {
                            for other in &others {
                                let other = *other;
                                let desktop = desktop.clone();
                                menu = menu.submenu(
                                    other.to_string(),
                                    window,
                                    cx,
                                    move |mut menu, window, cx| {
                                        for section in sections(other) {
                                            let context = FeatureContext {
                                                game: other,
                                                section,
                                            };
                                            let desktop = desktop.clone();
                                            menu = menu.submenu(
                                                section.label(),
                                                window,
                                                cx,
                                                move |mut menu, _, _| {
                                                    for pane in panes(context) {
                                                        menu = menu.item(Desktop::menu_action(
                                                            &desktop,
                                                            pane.label(),
                                                            Action::AddSlot(
                                                                id,
                                                                Slot::pane(context, pane),
                                                            ),
                                                        ));
                                                    }
                                                    menu
                                                },
                                            );
                                        }
                                        menu
                                    },
                                );
                            }
                            menu
                        },
                    )
                })
        };
        let confirming = self.confirm_delete == Some(id);
        let header = page_header()
            .gap_2()
            .child(icon_menu)
            .child(
                div().w(px(260.)).child(
                    self.input(
                        self.context(),
                        Field::WorkspaceName(id),
                        workspace.name.clone(),
                        "Workspace name",
                        window,
                        cx,
                    )
                    .appearance(false),
                ),
            )
            .child({
                let scope = workspace.scope();
                let text = scope.label();
                self.button(
                    "custom-scope",
                    if text.is_empty() {
                        "Add run or tags".to_string()
                    } else {
                        text
                    },
                    Action::EditScope(super::map::ScopeTarget::Workspace(id)),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .when(scope.multi_game(), |b| {
                    b.icon(icon("dashboard").size(px(14.)))
                })
                .tooltip("Which run, category and tags this workspace belongs to")
            })
            .child({
                let desktop = desktop.clone();
                Button::new("custom-game")
                    .ghost()
                    .small()
                    .label(
                        workspace
                            .game()
                            .map(|g| veyveytool_core::custom::game_label(g).to_string())
                            .unwrap_or_else(|| "Any game".into()),
                    )
                    .dropdown_caret(true)
                    .tooltip("Which game this workspace appears for")
                    .dropdown_menu(move |mut menu, _, _| {
                        menu = menu.item(Desktop::menu_action(
                            &desktop,
                            "Any game",
                            Action::SetWorkspaceGame(id, None),
                        ));
                        for game in veyveytool_core::custom::GAMES {
                            menu = menu.item(Desktop::menu_action(
                                &desktop,
                                game.to_string(),
                                Action::SetWorkspaceGame(id, Some(game)),
                            ));
                        }
                        menu
                    })
            })
            .child(div().flex_1())
            .child({
                let desktop = desktop.clone();
                let canvas = workspace.canvas.enabled;
                let zoom = workspace.canvas.zoom;
                Button::new("custom-arrangement")
                    .ghost()
                    .small()
                    .label(if canvas {
                        format!("Canvas · {:.0}%", zoom * 100.)
                    } else {
                        "Tiled".to_string()
                    })
                    .dropdown_caret(true)
                    .tooltip("Arrange panes as tiles or as a scrollable, zoomable canvas")
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        menu = menu
                            .item(
                                Desktop::menu_action(
                                    &desktop,
                                    "Tiled",
                                    Action::CanvasMode(id, false),
                                )
                                .checked(!canvas),
                            )
                            .item(
                                Desktop::menu_action(
                                    &desktop,
                                    "Canvas",
                                    Action::CanvasMode(id, true),
                                )
                                .checked(canvas),
                            );
                        if canvas {
                            menu = menu
                                .separator()
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Zoom in",
                                    Action::CanvasZoom(id, 1.25),
                                ))
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Zoom out",
                                    Action::CanvasZoom(id, 0.8),
                                ))
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Overview",
                                    Action::CanvasZoom(id, 0.4 / zoom),
                                ))
                                .item(Desktop::menu_action(
                                    &desktop,
                                    "Actual size",
                                    Action::CanvasZoom(id, 0.),
                                ));
                        }
                        menu.min_w(px(260.))
                    })
            })
            .child(self.icon_button(
                "custom-find-pane",
                "search",
                "Find a pane to add",
                Action::PanePicker(id),
                true,
                cx,
            ))
            .child(add_menu)
            .child(self.icon_button(
                "custom-share",
                "copy",
                "Copy share code (paste it in Discord)",
                Action::ExportCustom(id),
                true,
                cx,
            ))
            .child(
                self.icon_button(
                    "custom-delete",
                    "delete",
                    if confirming {
                        "Click again to delete"
                    } else {
                        "Delete workspace"
                    },
                    Action::DeleteCustom(id),
                    true,
                    cx,
                )
                .when(confirming, |s| s.danger()),
            );
        let mut page = column().flex_1().min_h_0().gap_3().p_4();
        if let Some((_, path)) = self.image_edit.clone().filter(|(edit, _)| *edit == id) {
            page = page.child(
                row()
                    .gap_2()
                    .child(muted("Icon image"))
                    .child(
                        div().w(px(420.)).child(
                            self.input(
                                self.context(),
                                Field::ImagePath(id),
                                path,
                                "Path to a PNG, JPG, GIF or SVG",
                                window,
                                cx,
                            )
                            .small(),
                        ),
                    )
                    .child(
                        self.button(
                            "image-save",
                            "Use image",
                            Action::ConfirmImage(id),
                            true,
                            cx,
                        )
                        .small()
                        .primary(),
                    )
                    .child(
                        self.button("image-cancel", "Cancel", Action::OpenCustom(id), true, cx)
                            .small()
                            .ghost(),
                    ),
            );
        }
        if let Some(editor) = self.scope_editor(super::map::ScopeTarget::Workspace(id), window, cx)
        {
            page = page.child(editor);
        }
        page = page.child(self.custom_layout_view(id, window, cx));
        column()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(page)
            .into_any_element()
    }
    fn shortcut_groups(&self) -> Vec<(&'static str, Vec<(String, String)>)> {
        let mut groups: Vec<_> = [
            (
                "Navigation",
                vec![
                    ("Command palette", "Ctrl+K"),
                    ("Collapse / expand sidebar", "Ctrl+B"),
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
                    ("Fullscreen pane (under the pointer)", "Ctrl+Space"),
                    ("Cancel dragging", "Esc"),
                    ("Help", "F1"),
                ],
            ),
        ]
        .into_iter()
        .map(|(heading, shortcuts)| {
            (
                heading,
                shortcuts
                    .into_iter()
                    .map(|(label, shortcut)| (label.to_owned(), shortcut.to_owned()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
        for tab in [Tab::Home, Tab::Practice, Tab::Settings] {
            if let Some(shortcut) = self.bindings.for_tab(tab) {
                groups[0].1.push((tab.label().into(), shortcut.to_string()));
            }
        }
        groups
    }

    fn help_view(&self, window: &Window) -> AnyElement {
        let wide = f32::from(window.viewport_size().width) >= 1000.;
        let mut columns = div()
            .flex()
            .w_full()
            .max_w(px(1800.))
            .gap_4()
            .p_4()
            .when(!wide, |style| style.flex_col());
        // Plain sections, no card outlines.
        for (heading, shortcuts) in self.shortcut_groups() {
            let mut group = column()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(card_title(heading).pb_1());
            for (description, shortcut) in shortcuts {
                group = group.child(
                    row()
                        .min_h(px(28.))
                        .gap_4()
                        .child(label(description).flex_1())
                        .child(kbd(shortcut)),
                );
            }
            columns = columns.child(group);
        }
        div()
            .id("help-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(columns)
            .into_any_element()
    }
    fn diagnostics_view(&self) -> AnyElement {
        let line = |name: &str, value: String| {
            row()
                .min_h(px(28.))
                .gap_4()
                .child(muted(name.to_owned()).w(px(140.)).flex_shrink_0())
                .child(label(value))
        };
        let mut process = column().gap_1().child(card_title("Process").pb_1());
        if self.snapshot.connection.is_some() {
            for (name, value) in &self.snapshot.diagnostics {
                process = process.child(line(name, value.clone()));
            }
        } else {
            process = process.child(muted("Not attached"));
        }
        let build = super::updates::provenance();
        let build = column()
            .gap_1()
            .child(card_title("Build").pb_1())
            .child(line(
                "Commit",
                if build.dirty {
                    format!("{} · with local changes", build.short())
                } else {
                    build.short().to_owned()
                },
            ))
            .child(line("Version", env!("CARGO_PKG_VERSION").to_owned()))
            .child(line("Branch", build.branch.clone()))
            .child(line("Remote", build.remote.clone()));
        column()
            .flex_1()
            .min_h_0()
            .max_w(px(720.))
            .gap_6()
            .p_1()
            .child(process)
            .child(build)
            .into_any_element()
    }
    fn events_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        use veyveytool_core::events::Action as Log;
        // The service keeps its logging flag across process loss; without a
        // connection nothing is being recorded.
        let recording = self.snapshot.logging && self.snapshot.connection.is_some();
        let mut view = column().flex_1().min_h_0().gap_1().child(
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
                ))
                .child(div().flex_1())
                .child(
                    row()
                        .gap_2()
                        .items_center()
                        .when(recording, |row| {
                            row.child(div().size(px(8.)).rounded_full().bg(rgb(0xf85149)))
                        })
                        .child(muted(format!(
                            "{} · {} {}",
                            if recording { "Recording" } else { "Stopped" },
                            self.snapshot.events.len(),
                            if self.snapshot.events.len() == 1 {
                                "event"
                            } else {
                                "events"
                            }
                        ))),
                ),
        );
        let filter = self.workspace.feature().filter.trim().to_lowercase();
        let events = self.snapshot.events.clone();
        // Rows to show, newest first: every event, or the filter's matches
        // (computed once per history change and filter).
        let matches: Option<std::rc::Rc<Vec<usize>>> = (!filter.is_empty()).then(|| {
            let key = (
                std::sync::Arc::as_ptr(&events) as usize,
                events.len(),
                filter.clone(),
            );
            match &self.event_matches {
                Some((cached, rows)) if *cached == key => rows.clone(),
                _ => {
                    let rows: Vec<usize> = (0..events.len())
                        .rev()
                        .filter(|&i| {
                            let row = events[i];
                            let text = format!(
                                "{} {} {}",
                                veyveytool_core::events::clock(row.at_ms),
                                row.flag,
                                if row.state { "set true" } else { "clear false" }
                            );
                            filter.split_whitespace().all(|word| text.contains(word))
                        })
                        .collect();
                    let rows = std::rc::Rc::new(rows);
                    self.event_matches = Some((key, rows.clone()));
                    rows
                }
            }
        });
        let count = matches.as_ref().map_or(events.len(), |m| m.len());
        let connected = self.connected();
        let entity = cx.entity();
        let scroll = self.lists.entry("events".into()).or_default().clone();
        let list = uniform_list(
            "events-list",
            count,
            cx.processor(
                move |_, range: std::ops::Range<usize>, _: &mut Window, _: &mut Context<Self>| {
                    range
                        .filter_map(|row| {
                            let index = match &matches {
                                Some(matches) => *matches.get(row)?,
                                None => events.len().checked_sub(row + 1)?,
                            };
                            Some((index, *events.get(index)?))
                        })
                        .map(|(index, event)| {
                            let entity = entity.clone();
                            row()
                                .id(("event", index))
                                .w_full()
                                .h(px(ROW_HEIGHT))
                                .gap_4()
                                .border_b_1()
                                .border_color(rgb(DIVIDER))
                                .child(
                                    muted(veyveytool_core::events::clock(event.at_ms)).w(px(100.)),
                                )
                                .child(label(event.flag.to_string()).flex_1())
                                .child(if event.state { "Set" } else { "Clear" })
                                .child(
                                    gpui::component::button::Button::new(("exclude", index))
                                        .label("Exclude flag")
                                        .ghost()
                                        .disabled(!connected)
                                        .on_click(move |_, window, cx| {
                                            entity.update(cx, |this, cx| {
                                                this.action(
                                                    Action::Log(Log::Exclude(event.flag)),
                                                    window,
                                                    cx,
                                                )
                                            })
                                        }),
                                )
                                .into_any_element()
                        })
                        .collect()
                },
            ),
        )
        .track_scroll(&scroll)
        .h_full();
        if count == 0 {
            view = view.child(muted(
                if !filter.is_empty() && !self.snapshot.events.is_empty() {
                    "No events match"
                } else if recording {
                    "Waiting for the first event"
                } else {
                    "No events recorded"
                },
            ));
        }
        view.child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(list)
                .vertical_scrollbar(&scroll),
        )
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
        let placeholder = palette.placeholder;
        let only_items = palette.only_items;
        let picked: Vec<_> = palette
            .picked
            .iter()
            .filter_map(|i| palette.items.get(*i))
            .map(|item| (item.title.clone(), item.detail.clone()))
            .collect();
        let offset = picked.len();
        let mut rows: Vec<(usize, String, String)> = picked
            .into_iter()
            .enumerate()
            .map(|(index, (title, detail))| (index, title, detail))
            .collect();
        if !only_items {
            rows.extend(palette.matched.iter().enumerate().map(|(index, entry)| {
                let (title, detail) = if palette.history {
                    let location = self.workspace.history[*entry];
                    (location.label(), "Jump history".to_string())
                } else {
                    let entry = &palette.index.entries[*entry];
                    (entry.label.clone(), entry.detail.clone())
                };
                (offset + index, title, detail)
            }));
        }
        let input = self.input(
            self.context(),
            Field::Palette,
            query,
            "Search features, games, commands…",
            window,
            cx,
        );
        let key = self.field_key(self.context(), Field::Palette, window);
        if let Some(entry) = self.inputs.get_mut(&key)
            && entry.placeholder.as_ref() != placeholder
        {
            entry.placeholder = placeholder.into();
            entry.state.update(cx, |state, cx| {
                state.set_placeholder(placeholder, window, cx)
            });
        }
        let mut results = column().gap_1().p_2();
        if rows.is_empty() {
            results = results.child(self.no_matches(self.context(), Field::Palette, cx));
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
                                .child(div().flex_1().child(input)),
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
                                ),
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
    pub(super) fn settings_anchor(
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
                        (offset.y + scroll.bounds().origin.y - bounds.origin.y).min(px(0.)),
                    ));
                    cx.notify();
                }
            });
        }
    }
}

const WORKSPACE_GLYPHS: [&str; 9] = [
    "dashboard",
    "target",
    "travel",
    "items",
    "person",
    "events",
    "tools",
    "saves",
    "pin",
];
fn glyph_label(glyph: &str) -> &'static str {
    match glyph {
        "dashboard" => "Dashboard",
        "target" => "Target",
        "travel" => "Travel",
        "items" => "Items",
        "person" => "Player",
        "events" => "Events",
        "tools" => "Tools",
        "saves" => "Saves",
        _ => "Pin",
    }
}
/// Sidebar and header icon for a custom workspace: its image if set,
/// otherwise its built-in glyph.
fn workspace_icon(workspace: &veyveytool_core::custom::CustomWorkspace) -> AnyElement {
    match &workspace.image {
        Some(path) => img(std::path::PathBuf::from(path))
            .size(px(18.))
            .rounded(px(4.))
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => icon(workspace.glyph.as_deref().unwrap_or("dashboard")).into_any_element(),
    }
}

/// Right-click menu of a workspace in the sidebar.
fn workspace_menu(
    desktop: Entity<Desktop>,
    id: u64,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        menu.item(Desktop::menu_action(
            &desktop,
            "Rename",
            Action::RenameCustom(id),
        ))
        .item(Desktop::menu_action(
            &desktop,
            "Delete…",
            Action::DeleteCustom(id),
        ))
    }
}

/// What is being dragged in the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SidebarItem {
    Pin(Section),
    Workspace(u64),
}

impl SidebarItem {
    fn same_list(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Pin(_), Self::Pin(_)) | (Self::Workspace(_), Self::Workspace(_))
        )
    }
}

#[derive(Clone)]
pub(super) struct SidebarDrag {
    item: SidebarItem,
    /// Items reorder within one group (a workspace run); "" for pins.
    group: SharedString,
    label: SharedString,
}

impl SidebarDrag {
    /// Whether dropping this on `target` (in `group`) moves it there.
    fn accepts(&self, target: SidebarItem, group: &SharedString) -> bool {
        self.item.same_list(target) && self.item != target && &self.group == group
    }
}

/// The label that follows the pointer while dragging a sidebar item.
struct DragPreview(SharedString);

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(rgb(HOVER))
            .text_color(rgb(TEXT))
            .text_size(px(13.))
            .child(self.0.clone())
    }
}

impl Desktop {
    /// The move that drops `dragged` where `target` is.
    fn sidebar_drop(&self, dragged: SidebarItem, target: SidebarItem) -> Option<Action> {
        match (dragged, target) {
            (SidebarItem::Pin(from), SidebarItem::Pin(to)) if from != to => {
                let pins = self.pins.pins();
                let a = pins.iter().position(|s| *s == from)?;
                let b = pins.iter().position(|s| *s == to)?;
                Some(Action::Pin(PinEdit::Move(from, b as isize - a as isize)))
            }
            (SidebarItem::Workspace(from), SidebarItem::Workspace(to)) if from != to => {
                let entries = &self.custom.entries;
                let a = entries.iter().position(|w| w.id == from)?;
                let b = entries.iter().position(|w| w.id == to)?;
                Some(Action::MoveWorkspace(from, b as isize - a as isize))
            }
            _ => None,
        }
    }
}
