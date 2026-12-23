use super::*;
use widgets::SettingsSection;

mod saves;

/// The subjects of the settings, each on a page of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum SettingsPage {
    #[default]
    General,
    Saves,
    SaveKeys,
    Games,
    Hotkeys,
    Shortcuts,
    Updates,
}

impl SettingsPage {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Saves,
        Self::SaveKeys,
        Self::Games,
        Self::Hotkeys,
        Self::Shortcuts,
        Self::Updates,
    ];

    /// The page with the section that's called `name`.
    pub(in crate::app) fn with(name: &str) -> Self {
        match name {
            "Saves" => Self::Saves,
            "Saves keys" => Self::SaveKeys,
            "Game folders" | "Startup spawn" | "DS1 shortcuts" => Self::Games,
            "Global hotkeys" => Self::Hotkeys,
            "Navigation" | "Practice" => Self::Shortcuts,
            "Updates" => Self::Updates,
            _ => Self::General,
        }
    }

    pub(in crate::app) fn is_about_saves(self) -> bool {
        matches!(self, Self::Saves | Self::SaveKeys)
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Saves => "Saves",
            Self::SaveKeys => "Saves keys",
            Self::Games => "Games",
            Self::Hotkeys => "Global hotkeys",
            Self::Shortcuts => "Shortcuts",
            Self::Updates => "Updates",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Saves => "saves",
            Self::SaveKeys => "terminal",
            Self::Games => "folder",
            Self::Hotkeys => "gamepad",
            Self::Shortcuts => "keyboard",
            Self::Updates => "refresh",
        }
    }
}

const PAGE_WIDTH: f32 = 760.;
const NAV_WIDTH: f32 = 190.;

impl Desktop {
    pub(super) fn settings_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = self.settings.page;
        let scroll = self
            .ui
            .scrolls
            .entry(format!("settings-{page:?}"))
            .or_default()
            .clone();
        let sections: Vec<AnyElement> = match page {
            SettingsPage::General => vec![self.appearance_view(scroll.clone(), window, cx)],
            SettingsPage::Saves => self.saves_settings(&scroll, cx),
            SettingsPage::SaveKeys => self.save_keys_settings(&scroll, cx),
            SettingsPage::Games => {
                vec![
                    #[cfg(feature = "inspector")]
                    self.game_folders_view(scroll.clone(), cx),
                    self.startup_spawn_view(scroll.clone(), cx)
                        .into_any_element(),
                    self.ds1_shortcuts_view(scroll.clone(), window, cx),
                ]
            }
            SettingsPage::Hotkeys => vec![self.hotkeys_view(window, cx)],
            SettingsPage::Shortcuts => self.shortcuts_view(&scroll, cx),
            SettingsPage::Updates => vec![
                self.updates_view(scroll.clone(), window, cx)
                    .into_any_element(),
            ],
        };
        let room = f32::from(window.viewport_size().width) - self.sidebar_width(window);
        let beside = room > PAGE_WIDTH;
        let nav = SettingsPage::ALL.map(|other| {
            let updates = other == SettingsPage::Updates && self.updates.available();
            Button::new(SharedString::from(format!("settings-page-{other:?}")))
                .ghost()
                .selected(other == page)
                .when(beside, |button| button.w_full())
                .accessibility_label(other.label())
                .child(
                    row()
                        .w_full()
                        .gap_3()
                        .when(other == page, |line| {
                            line.text_color(rgb(self.ui.appearance.accent()))
                        })
                        .child(icon(other.icon()))
                        .child(label(other.label()))
                        .when(updates, |line| {
                            line.child(div().flex_1()).child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(rgb(self.ui.appearance.accent())),
                            )
                        }),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.action(Action::SettingsPage(other), window, cx)
                }))
        });
        let nav = if beside {
            column()
                .w(px(NAV_WIDTH))
                .flex_shrink_0()
                .gap_1()
                .p_3()
                .border_r_1()
                .border_color(rgb(BORDER))
                .children(nav)
        } else {
            row()
                .flex_shrink_0()
                .flex_wrap()
                .gap_1()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgb(BORDER))
                .children(nav)
        };
        column()
            .flex_1()
            .child(page_header().child(page_title("Settings")))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .when(!beside, |line| line.flex_col())
                    .child(nav)
                    .child(
                        div()
                            .id("settings-page")
                            .flex_1()
                            .min_h_0()
                            .min_w_0()
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .vertical_scrollbar(&scroll)
                            .child(
                                column().items_center().px_6().py_6().child(
                                    column()
                                        .w_full()
                                        .max_w(px(PAGE_WIDTH))
                                        .gap_8()
                                        .children(sections),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn appearance_view(
        &mut self,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut themes = row().gap_1();
        for appearance in Appearance::ALL {
            let action = Action::Go(Destination::Theme(appearance));
            themes = themes.child(
                Button::new(SharedString::from(format!("theme-{appearance:?}")))
                    .ghost()
                    .selected(self.ui.appearance == appearance)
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
        let mut appearance = SettingsSection::new("Appearance")
            .setting("Accent color", themes)
            .setting(
                "App icon",
                row()
                    .gap_3()
                    .child(
                        img(self.ui.app_icon.clone())
                            .size(px(28.))
                            .rounded(px(6.))
                            .object_fit(ObjectFit::Cover),
                    )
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
        if let Some((_, path)) = self
            .workspaces
            .image_edit
            .clone()
            .filter(|(id, _)| *id == APP_ICON)
        {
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
        (appearance.view())
            .id("settings-appearance")
            .on_prepaint(self.settings_anchor("Appearance", scroll, cx))
            .into_any_element()
    }

    /// The app's own shortcuts, which can't be changed.
    fn shortcuts_view(&self, scroll: &ScrollHandle, cx: &Context<Self>) -> Vec<AnyElement> {
        (self.shortcut_groups().into_iter())
            .map(|(heading, shortcuts)| {
                let mut section = SettingsSection::new(heading);
                for (name, shortcut) in shortcuts {
                    section = section.setting(name, kbd(shortcut));
                }
                (section.view())
                    .id(SharedString::from(format!("settings-{heading}")))
                    .on_prepaint(self.settings_anchor(heading, scroll.clone(), cx))
                    .into_any_element()
            })
            .collect()
    }

    /// Every game's new-game item spawn in one place, whichever game is
    /// selected, so a spawn can always be found and switched off.
    pub(super) fn startup_spawn_view(
        &mut self,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut content = SettingsSection::new("Startup spawn");
        for game in veyveytool_core::custom::GAMES {
            let entry = self.snapshot.startup_spawn.get(game);
            if veyveytool_core::startup_spawn::unsupported_reason(game).is_some() && !entry.enabled
            {
                continue;
            }
            content = content.child(
                row()
                    .gap_3()
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .child(muted(veyveytool_core::custom::game_label(game))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(self.startup_spawn_row(game, false, cx)),
                    ),
            );
        }
        (content.view())
            .id("settings-startup-spawn")
            .on_prepaint(self.settings_anchor("Startup spawn", scroll, cx))
    }

    /// Global hotkeys for any game, registered with the detected desktop.
    pub(super) fn hotkeys_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let desktop = self.hotkeys.desktop_kind;
        let context = self.context();
        let mut list: Vec<AnyElement> = Vec::new();
        for index in 0..self.hotkeys.config.entries.len() {
            let hotkey = self.hotkeys.config.entries[index].clone();
            let is_save = hotkey.command == veyveytool_core::saves::COMMAND;
            list.push(
                column()
                    .gap_2()
                    .child(
                        row()
                            .gap_2()
                            .child(label(hotkey.label()).flex_1().truncate())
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
                            .when(hotkey.value.is_some() && !is_save, |s| {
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
                    )
                    .into_any_element(),
            );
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
        let some = !self.hotkeys.config.entries.is_empty();
        let mut section = SettingsSection::new("Global hotkeys");
        if desktop != veyveytool_core::desktop_hotkeys::Desktop::Other {
            section =
                section.action(muted(format!("Detected: {}", desktop.label())).text_size(px(12.)));
        }
        if some {
            section = section.action(
                self.icon_button(
                    "hotkey-copy",
                    "copy",
                    format!("Copy commands · {explain}"),
                    Action::CopyHotkeyCommands,
                    true,
                    cx,
                )
                .small(),
            );
        }
        section = section
            .action(
                self.button("hotkey-add", "Add hotkey", Action::AddHotkey, true, cx)
                    .small()
                    .icon(icon("add"))
                    .tooltip("Run a command from anywhere, even with the game focused"),
            )
            .children(list);
        if some {
            section = section.setting(
                "Flash the control when a hotkey runs",
                Switch::new("hotkey-flash")
                    .small()
                    .accessibility_label("Flash the control when a hotkey runs")
                    .checked(self.hotkeys.config.flash)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action(Action::ToggleHotkeyFlash, window, cx)
                    })),
            );
        } else {
            section = section.child(muted("No hotkeys yet"));
        }
        if desktop != veyveytool_core::desktop_hotkeys::Desktop::Other && some {
            section = section.child(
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
                            !self.hotkeys.applying,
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
                            !self.hotkeys.applying,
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
            );
        }
        section
            .view()
            .id("settings-global-hotkeys")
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
        let mut content = SettingsSection::new("Dark Souls Remastered shortcuts").setting(
            "Run while the game is in front",
            Switch::new("ds1-shortcut-enable")
                .small()
                .accessibility_label("Run DS1 shortcuts while the game is in front")
                .tooltip("Bindings run only while DSR is foreground and this workspace is attached")
                .checked(self.snapshot.ds1_settings.global_hotkeys)
                .disabled(self.practice.pending.is_some())
                .on_click(cx.listener(|this, _, window, cx| {
                    let toggle = Practice::Toggle(Preference::GlobalHotkeys);
                    this.action(Action::Ds1Practice(toggle), window, cx)
                })),
        );
        for (index, (name, title)) in SHORTCUTS.iter().enumerate() {
            let mut line = row()
                .group("control-row")
                .gap_3()
                .items_center()
                .child(label(*title).flex_1());
            if let Some((edit_index, value, conflict)) = self
                .hotkeys
                .ds1_edit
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
                        self.practice.pending.is_none(),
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
                        div()
                            .opacity(0.)
                            .group_hover("control-row", |s| s.opacity(1.))
                            .child(
                                self.icon_button(
                                    format!("copy-hotkey-{index}"),
                                    "terminal",
                                    "Copy CLI command",
                                    Action::Go(Destination::Copy(search::cli(
                                        Game::DarkSouls1,
                                        name,
                                        argument,
                                    ))),
                                    true,
                                    cx,
                                )
                                .xsmall(),
                            ),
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
        if self.hotkeys.desktop_kind == veyveytool_core::desktop_hotkeys::Desktop::Niri {
            content = content.child(row().gap_3().flex_wrap()
                .child(self.button("ds1-export-hotkeys", "Export Niri bindings", Action::Ds1Practice(Practice::ExportHotkeys), self.practice.pending.is_none(), cx)
                    .tooltip("Other desktops can use exported commands with their shortcut settings"))
                .child(self.button("ds1-apply-hotkeys", "Apply to Niri", Action::Ds1Practice(Practice::ApplyNiri { remove: false }), self.practice.pending.is_none(), cx)
                    .tooltip("Installs one managed Niri include and keeps a backup. Existing desktop bindings take precedence. Reapply after edits; disabling global hotkeys takes effect immediately."))
                .child(self.button("ds1-remove-hotkeys", "Remove Niri include", Action::Ds1Practice(Practice::ApplyNiri { remove: true }), self.practice.pending.is_none(), cx)));
        }
        (content.view())
            .id("settings-ds1-shortcuts")
            .on_prepaint(self.settings_anchor("DS1 shortcuts", scroll, cx))
            .into_any_element()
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
                if this.settings.target == Some(name) {
                    this.settings.target = None;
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
