//! Global hotkeys for any game, and Dark Souls Remastered's own shortcuts.
use super::{hits::HOTKEYS, *};
use crate::app::capture::Capture;
use veyveytool_core::{
    desktop_hotkeys::{self, Desktop as DesktopKind, Hotkey},
    step,
};

/// What applying the hotkeys does on this desktop.
fn about_applying(desktop: DesktopKind) -> &'static str {
    match desktop {
        DesktopKind::Kde => {
            "Creates launchers and opens KDE's Shortcuts settings so you can confirm each binding."
        }
        DesktopKind::Other => {
            "Copy the commands and add them in your desktop's custom shortcut settings."
        }
        DesktopKind::Windows => {
            "Active while veyveytool is open, including over borderless and exclusive fullscreen games. For hotkeys without the window, run \"veyveytool hotkeys listen\"."
        }
        _ => {
            "Adds the bindings to your desktop configuration. A backup is kept and Remove undoes it."
        }
    }
}

impl Desktop {
    /// Global hotkeys for any game, registered with the detected desktop.
    pub(super) fn hotkeys_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SettingsSection {
        let desktop = self.hotkeys.desktop_kind;
        let rows: Vec<_> = (0..self.hotkeys.config.entries.len())
            .map(|index| {
                let name = self.hotkeys.config.entries[index].label();
                (name, self.hotkey_row(index, window, cx))
            })
            .collect();
        let some = !rows.is_empty();
        let can_add = config::layer().place(HOTKEYS).is_none();
        let mut section = SettingsSection::new("Global hotkeys");
        if desktop != DesktopKind::Other {
            let status = if desktop.in_process() {
                if self.hotkeys.active {
                    format!("Detected: {} · Active", desktop.label())
                } else {
                    format!("Detected: {} · Paused", desktop.label())
                }
            } else {
                format!("Detected: {}", desktop.label())
            };
            section = section.action(muted(status).text_size(dp(12.)));
        }
        if some {
            section = section.action(
                self.icon_button(
                    "hotkey-copy",
                    "copy",
                    format!("Copy commands · {}", about_applying(desktop)),
                    Action::CopyHotkeyCommands,
                    true,
                    cx,
                )
                .small(),
            );
        }
        section = section.action(
            self.button("hotkey-add", "Add hotkey", Action::AddHotkey, can_add, cx)
                .small()
                .icon(icon("add"))
                .tooltip("Run a command from anywhere, even with the game focused"),
        );
        for (name, line) in rows {
            section = section.named(name, line).kept(HOTKEYS);
        }
        if some {
            section = section.setting(
                "Flash the control when a hotkey runs",
                scale::switch("hotkey-flash")
                    .accessibility_label("Flash the control when a hotkey runs")
                    .checked(self.hotkeys.config.flash)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.action(Action::ToggleHotkeyFlash, window, cx)
                    })),
            );
            section = section.kept("global-hotkeys.flash");
            if desktop.in_process() {
                let config = &self.hotkeys.config;
                for (id, name, path, is_on, action) in [
                    (
                        "hotkey-focus",
                        "Only while the attached game has the focus",
                        "global-hotkeys.only_in_game",
                        config.only_in_game,
                        Action::ToggleHotkeyFocus,
                    ),
                    (
                        "hotkey-share",
                        "The game gets the keys too",
                        "global-hotkeys.share_keys",
                        config.share_keys,
                        Action::ToggleHotkeyShare,
                    ),
                ] {
                    section = section
                        .setting(name, self.setting_switch(id, name, is_on, action, cx))
                        .kept(path);
                }
            }
            let records = (self.hotkeys.config.entries.iter())
                .any(|hotkey| hotkey.command == veyveytool_core::fights::hotkey::COMMAND);
            if records {
                let name = "Show over the game when recording changes";
                section = section.setting(
                    name,
                    scale::switch("hotkey-on-screen")
                        .accessibility_label(name)
                        .checked(self.hotkeys.config.on_screen)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.action(Action::ToggleHotkeyOnScreen, window, cx)
                        })),
                );
                section = section.kept("global-hotkeys.on_screen");
            }
        } else {
            section = section.child(muted("No hotkeys yet"));
        }
        if desktop != DesktopKind::Other && some {
            section = section.child(self.apply_hotkeys_row(desktop, cx));
        }
        section
    }

    fn hotkey_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = self.context();
        let hotkey = self.hotkeys.config.entries[index].clone();
        let value = (hotkey.takes_value()).then(|| hotkey.value.clone().unwrap_or_default());
        column()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(label(hotkey.label()).flex_1().truncate())
                    .child(self.hotkey_games(index, &hotkey, cx)),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .when_some(value, |s, value| {
                        s.child(
                            div()
                                .id(("hotkey-value", index))
                                .w(dp(84.))
                                .when(hotkey.takes_number(), |s| {
                                    s.tooltip(|window, cx| {
                                        crate::app::widgets::tip(step::HINT, window, cx)
                                    })
                                })
                                .child(
                                    self.input(
                                        context,
                                        Field::HotkeyValue(index),
                                        value,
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
                        Capture::Global(index),
                        cx,
                    ))
                    .child(self.capture_field(
                        format!("hotkey-pad-{index}"),
                        &hotkey.pad,
                        Capture::Pad(index),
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
            .into_any_element()
    }

    /// Which games the hotkey runs in; games without the command are disabled
    /// and simply skipped.
    fn hotkey_games(&self, index: usize, hotkey: &Hotkey, cx: &Context<Self>) -> Div {
        let available = desktop_hotkeys::games_with(&hotkey.command);
        let targets = hotkey.targets();
        let chips = veyveytool_core::custom::GAMES.map(|game| {
            let id = veyveytool_core::route::game_id(game);
            let has = available.iter().any(|a| a == id);
            self.button(
                format!("hotkey-{index}-game-{id}"),
                veyveytool_core::custom::game_label(game),
                Action::ToggleHotkeyGame(index, game),
                has,
                cx,
            )
            .xsmall()
            .ghost()
            .selected(has && targets.iter().any(|t| t == id))
            .tooltip(if has {
                format!("Run in {game}")
            } else {
                format!("{game} has no {}", hotkey.command)
            })
        });
        row().gap_0p5().flex_shrink_0().children(chips)
    }

    fn apply_hotkeys_row(&self, desktop: DesktopKind, cx: &Context<Self>) -> Div {
        let idle = !self.hotkeys.applying;
        let can_enable = idle && (!desktop.in_process() || !self.hotkeys.active);
        let can_disable = idle && (!desktop.in_process() || self.hotkeys.active);
        let mut actions = row()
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
                    can_enable,
                    cx,
                )
                .primary()
                .tooltip(about_applying(desktop)),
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
                    can_disable,
                    cx,
                )
                .ghost(),
            );
        if !desktop.in_process() {
            actions = actions.child(
                self.button(
                    "hotkey-open-settings",
                    "Open shortcut settings",
                    Action::OpenShortcutSettings,
                    true,
                    cx,
                )
                .ghost(),
            );
        }
        actions
    }

    pub(super) fn ds1_shortcuts_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> SettingsSection {
        use veyveytool_core::{
            ds1_practice::{Action as Practice, Preference},
            hotkey::SHORTCUTS,
        };
        let context = self.context();
        let mut content = (SettingsSection::new("Dark Souls Remastered shortcuts")
            .alias("DS1 shortcuts"))
        .setting(
            "Run while the game is in front",
            scale::switch("ds1-shortcut-enable")
                .accessibility_label("Run DS1 shortcuts while the game is in front")
                .tooltip("Bindings run only while DSR is foreground and this workspace is attached")
                .checked(self.snapshot.ds1_settings.global_hotkeys)
                .disabled(self.practice.pending.is_some())
                .on_click(cx.listener(|this, _, window, cx| {
                    let toggle = Practice::Toggle(Preference::GlobalHotkeys);
                    this.action(Action::Ds1Practice(toggle), window, cx)
                })),
        )
        .kept("darksouls1-practice.global_hotkeys");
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
                            .w(dp(200.)),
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
                                    Action::Go(Destination::Copy(veyveytool_core::search::cli(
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
                            Capture::Ds1(index),
                            cx,
                        ),
                    );
            }
            content =
                (content.named(*title, line)).kept(&format!("darksouls1-practice.hotkeys.{name}"));
        }
        if self.hotkeys.desktop_kind == veyveytool_core::desktop_hotkeys::Desktop::Niri {
            content = content.child(row().gap_3().flex_wrap()
                .child(self.button("ds1-export-hotkeys", "Export Niri bindings", Action::Ds1Practice(Practice::ExportHotkeys), self.practice.pending.is_none(), cx)
                    .tooltip("Other desktops can use exported commands with their shortcut settings"))
                .child(self.button("ds1-apply-hotkeys", "Apply to Niri", Action::Ds1Practice(Practice::ApplyNiri { remove: false }), self.practice.pending.is_none(), cx)
                    .tooltip("Installs one managed Niri include and keeps a backup. Existing desktop bindings take precedence. Reapply after edits; disabling global hotkeys takes effect immediately."))
                .child(self.button("ds1-remove-hotkeys", "Remove Niri include", Action::Ds1Practice(Practice::ApplyNiri { remove: true }), self.practice.pending.is_none(), cx)));
        }
        content
    }
}
