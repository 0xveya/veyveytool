use super::*;

impl Desktop {
    pub(super) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
    pub(super) fn startup_spawn_view(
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
    pub(super) fn hotkeys_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                                super::super::capture::Capture::Global(index),
                                cx,
                            ))
                            .child(self.capture_field(
                                format!("hotkey-pad-{index}"),
                                &hotkey.pad,
                                super::super::capture::Capture::Pad(index),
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

    pub(super) fn ds1_shortcuts_view(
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
                            super::super::capture::Capture::Ds1(index),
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

    pub(in crate::app) fn settings_anchor(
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
