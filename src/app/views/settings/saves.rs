//! The Saves page: bawa's own settings, written to its config so both apps
//! follow them, and apart from those what only this app does.
use super::*;
use crate::app::{capture::Capture, saves::SavesAction};
use veyveytool_saves::{
    keys::{Bound, Command, RenameCursor, RenameEmpty, Window as Picker, WindowCommand},
    settings::Change,
};

fn keys() -> Vec<(&'static str, Vec<Bound>)> {
    use Command as C;
    let commands = |list: &[C]| list.iter().copied().map(Bound::Command).collect::<Vec<_>>();
    let window = |window| {
        (WindowCommand::ALL.into_iter())
            // A profile has no save file of its own.
            .filter(|command| window == Picker::Games || *command != WindowCommand::SetSaveFile)
            .map(|command| Bound::Window(window, command))
            .collect::<Vec<_>>()
    };
    vec![
        (
            "Saves",
            commands(&[
                C::LoadSaveFile,
                C::LoadActiveSaveFile,
                C::LoadRandomSaveFile,
                C::MarkSaveFile,
                C::ImportSaveFile,
                C::ImportSaveFileTopLevel,
                C::ReplaceSaveFile,
                C::Rename,
                C::DeleteFile,
                C::CreateFolder,
                C::CreateFolderTopLevel,
            ]),
        ),
        (
            "Move",
            commands(&[
                C::MarkEntry,
                C::Reset,
                C::MoveEntries,
                C::MoveEntriesTopLevel,
                C::MoveUp,
                C::MoveDown,
            ]),
        ),
        (
            "Go to",
            commands(&[
                C::OnDown,
                C::OnUp,
                C::OnLeft,
                C::OnRight,
                C::SelectFirst,
                C::SelectLast,
                C::DownDirectory,
                C::UpDirectory,
                C::JumpToParent,
                C::OpenAllFolds,
                C::CloseAllFolds,
            ]),
        ),
        (
            "Find",
            commands(&[
                C::OpenFuzzyFinder,
                C::OpenFuzzyFinderGlobal,
                C::EnterSearch,
                C::RepeatLastSearch,
                C::RepeatLastSearchBackward,
            ]),
        ),
        (
            "Open",
            commands(&[
                C::OpenGameWindow,
                C::OpenProfileWindow,
                C::ToggleHelp,
                C::Quit,
            ]),
        ),
        ("Games window", window(Picker::Games)),
        ("Profiles window", window(Picker::Profiles)),
        (
            "Confirmations",
            vec![Bound::Answer(true), Bound::Answer(false)],
        ),
    ]
}

fn setting(change: Change) -> Action {
    Action::Saves(SavesAction::Setting(change))
}

impl Desktop {
    pub(super) fn saves_settings(
        &mut self,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.start_saves(cx);
        let mut sections = vec![
            (self.shared_settings(cx).view())
                .id("settings-saves")
                .on_prepaint(self.settings_anchor("Saves", scroll.clone(), cx))
                .into_any_element(),
            self.save_hotkeys(cx).view().into_any_element(),
            self.own_settings(cx).view().into_any_element(),
        ];
        sections.extend(
            self.source_settings(cx)
                .map(|sources| sources.view().into_any_element()),
        );
        sections
    }

    pub(super) fn save_keys_settings(
        &mut self,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        self.start_saves(cx);
        let anchor = self.settings_anchor("Saves keys", scroll.clone(), cx);
        let heading = self.shared_section(cx);
        let keys = match &self.saves.config_problem {
            Some(problem) => self.broken_config(heading, problem, cx).view(),
            None => {
                let groups = keys().into_iter().map(|(heading, bounds)| {
                    let rows =
                        (bounds.into_iter()).map(|bound| self.save_key_row(heading, bound, cx));
                    SettingsSection::new(heading).minor().children(rows).view()
                });
                column()
                    .gap_4()
                    .child(heading.heading())
                    .children(groups.collect::<Vec<_>>())
            }
        };
        vec![
            keys.id("settings-saves-keys")
                .on_prepaint(anchor)
                .into_any_element(),
        ]
    }

    /// Everything under this heading is written to bawa's config.
    fn shared_section(&self, cx: &Context<Self>) -> SettingsSection {
        let path = self.saves.config_path.clone().unwrap_or_default();
        SettingsSection::new("Shared with bawa")
            .about(format!(
                "Changes are written to {}. bawa uses them from its next start.",
                veyveytool_saves::paths::short(&path)
            ))
            .action(
                self.icon_button(
                    "settings-saves-config",
                    "open",
                    "Open bawa's config.toml",
                    Action::Saves(SavesAction::OpenConfig),
                    true,
                    cx,
                )
                .small(),
            )
    }

    /// A config with a mistake in it is left alone until that's fixed.
    fn broken_config(
        &self,
        section: SettingsSection,
        problem: &str,
        cx: &Context<Self>,
    ) -> SettingsSection {
        section.child(
            row()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(Theme::global(cx).danger)
                        .child(problem.to_owned()),
                )
                .child(
                    self.button(
                        "settings-fix-config",
                        "Open config.toml",
                        Action::Saves(SavesAction::OpenConfig),
                        true,
                        cx,
                    )
                    .small(),
                ),
        )
    }

    fn reset_setting(
        &self,
        id: impl Into<SharedString>,
        change: Change,
        cx: &Context<Self>,
    ) -> Button {
        self.icon_button(
            id,
            "undo",
            "Back to bawa's default",
            setting(change),
            true,
            cx,
        )
        .small()
    }

    fn setting_switch(
        &self,
        id: &'static str,
        name: &'static str,
        on: bool,
        action: Action,
        cx: &Context<Self>,
    ) -> Switch {
        Switch::new(id)
            .small()
            .accessibility_label(name)
            .checked(on)
            .on_click(
                cx.listener(move |this, _, window, cx| this.action(action.clone(), window, cx)),
            )
    }

    /// One of a few values, chosen from a menu.
    fn setting_choice(
        &self,
        id: &'static str,
        name: &'static str,
        choices: Vec<(&'static str, bool, Action)>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let desktop = cx.entity();
        let chosen = (choices.iter().find(|(_, chosen, _)| *chosen)).map_or("", |(name, ..)| name);
        Button::new(id)
            .small()
            .label(chosen)
            .accessibility_label(format!("{name}: {chosen}"))
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (name, chosen, action) in &choices {
                    menu = menu
                        .item(Self::menu_action(&desktop, *name, action.clone()).checked(*chosen));
                }
                menu
            })
    }

    fn shared_settings(&self, cx: &Context<Self>) -> SettingsSection {
        let section = self.shared_section(cx);
        let section = match &self.saves.config_problem {
            Some(problem) => self.broken_config(section, problem, cx),
            None => self.shared_options(section, cx),
        };
        let library_path = if !self.saves.library().as_os_str().is_empty() {
            Some(self.saves.library().to_path_buf())
        } else {
            veyveytool_saves::default_state_dir()
        };
        let library_text = library_path
            .as_deref()
            .map(veyveytool_saves::paths::short)
            .unwrap_or_else(|| "Not set".into());
        let library_exists = library_path.as_deref().is_some_and(std::path::Path::exists);
        section.setting(
            "Library",
            row()
                .gap_2()
                .child(muted(library_text).text_size(px(12.)).truncate())
                .child(
                    self.icon_button(
                        "settings-library",
                        "folder",
                        if library_exists {
                            "Show in file manager · bawa uses the same folder"
                        } else {
                            "The library folder hasn't been created yet"
                        },
                        Action::Saves(SavesAction::ShowLibrary),
                        library_exists,
                        cx,
                    )
                    .small(),
                ),
        )
    }

    fn shared_options(&self, mut section: SettingsSection, cx: &Context<Self>) -> SettingsSection {
        let config = self.saves.config();
        let default = veyveytool_saves::keys::Config::defaults();
        // With the way back to how bawa has it by itself.
        let resets = |name: &str, change: Change, is_default: bool, control: AnyElement| {
            row()
                .gap_1()
                .when(!is_default, |line| {
                    line.child(self.reset_setting(format!("reset-{name}"), change, cx))
                })
                .child(control)
        };
        let switches = [
            (
                "Hide file extensions",
                None,
                (config.hide_extensions, default.hide_extensions),
                Change::HideExtensions as fn(bool) -> Change,
            ),
            (
                "Make a save active when it's selected",
                Some("The active save is the one \"Load the active save again\" loads"),
                (config.auto_mark_save_file, default.auto_mark_save_file),
                Change::AutoMark,
            ),
            (
                "Search while typing",
                None,
                (config.incremental_search, default.incremental_search),
                Change::IncrementalSearch,
            ),
        ];
        for (name, hint, (on, default), change) in switches {
            let mut control = self.setting_switch(name, name, on, setting(change(!on)), cx);
            if let Some(hint) = hint {
                control = control.tooltip(hint);
            }
            let control = control.into_any_element();
            section = section.setting(name, resets(name, change(default), on == default, control));
        }
        let name = "Cursor when renaming";
        let choices = RenameCursor::ALL.map(|cursor| {
            let chosen = cursor == config.rename_cursor;
            let action = setting(Change::RenameCursor(cursor));
            (cursor.label(), chosen, action)
        });
        section = section.setting(
            name,
            resets(
                name,
                Change::RenameCursor(default.rename_cursor),
                config.rename_cursor == default.rename_cursor,
                self.setting_choice("saves-rename-cursor", name, choices.into(), cx)
                    .into_any_element(),
            ),
        );
        let name = "Keep when renaming";
        let choices = (std::iter::once(None).chain(RenameEmpty::ALL.map(Some)))
            .map(|empty| {
                let label = empty.map_or("Everything", RenameEmpty::label);
                let action = setting(Change::RenameEmpty(empty));
                (label, empty == config.rename_empty, action)
            })
            .collect();
        section = section.setting(
            name,
            resets(
                name,
                Change::RenameEmpty(default.rename_empty),
                config.rename_empty == default.rename_empty,
                self.setting_choice("saves-rename-empty", name, choices, cx)
                    .into_any_element(),
            ),
        );
        section
    }

    /// Keys and buttons that work while the game has the focus.
    fn save_hotkeys(&mut self, cx: &mut Context<Self>) -> SettingsSection {
        use veyveytool_core::desktop_hotkeys::Desktop as System;
        let now = self.saves.preferences;
        let mut section = SettingsSection::new("Global hotkeys").action(
            self.icon_button(
                "settings-all-hotkeys",
                "open",
                "All global hotkeys",
                Action::SettingsPage(SettingsPage::Hotkeys),
                true,
                cx,
            )
            .small(),
        );
        let has_combos = self
            .hotkeys
            .config
            .entries
            .iter()
            .any(|hotkey| !hotkey.combo.trim().is_empty());
        if self.hotkeys.desktop_kind == System::Other && has_combos {
            section = section.action(
                self.icon_button(
                    "settings-copy-hotkeys",
                    "copy",
                    "Copy the commands for your desktop's shortcut settings",
                    Action::CopyHotkeyCommands,
                    true,
                    cx,
                )
                .small(),
            );
        }
        for (index, (value, name)) in veyveytool_saves::quick::Quick::ALL.iter().enumerate() {
            let set = (self.save_hotkey_index(index)).map(|at| &self.hotkeys.config.entries[at]);
            let (combo, pad) = set.map_or_else(Default::default, |hotkey| {
                (hotkey.combo.clone(), hotkey.pad.clone())
            });
            let field = |this: &mut Self, what: &str, text: &str, pad: bool| {
                let id = format!("save-hotkey-{value}-{what}");
                this.capture_field(id, text, Capture::Quick(index, pad), cx)
            };
            let controls = row()
                .gap_2()
                .flex_wrap()
                .child(field(self, "keys", &combo, false))
                .child(field(self, "pad", &pad, true));
            section = section.setting(*name, controls);
        }
        let name = "Show what a hotkey did over the game";
        let mut to = now;
        to.on_screen = !now.on_screen;
        section.setting(
            name,
            self.setting_switch(
                "saves-on-screen",
                name,
                now.on_screen,
                Action::Saves(SavesAction::Preferences(to)),
                cx,
            ),
        )
    }

    fn own_settings(&self, cx: &Context<Self>) -> SettingsSection {
        let now = self.saves.preferences;
        let change = |to| Action::Saves(SavesAction::Preferences(to));
        let mut describe = now;
        describe.describe = !now.describe;
        let mut run = now;
        run.add_to_run = !now.add_to_run;
        SettingsSection::new("Only in veyveytool")
            .setting(
                "Detect what a save is about when importing",
                self.setting_switch(
                    "saves-describe",
                    "Detect what a save is about when importing",
                    now.describe,
                    change(describe),
                    cx,
                )
                .tooltip("The boss, weapon, area, level and place of the attached game"),
            )
            .setting(
                "Add imported saves to the open run",
                self.setting_switch(
                    "saves-add-to-run",
                    "Add imported saves to the open run",
                    now.add_to_run,
                    change(run),
                    cx,
                ),
            )
    }

    fn save_key_row(&self, group: &str, bound: Bound, cx: &Context<Self>) -> AnyElement {
        let config = self.saves.config();
        let name = bound.label();
        let id = |what: &str| SharedString::from(format!("saves-key-{group}-{name}-{what}"));
        let target = Capture::Saves(bound);
        let recording = self.hotkeys.capture == Some(target);
        let error = (self.hotkeys.capture_error.as_ref())
            .filter(|(field, _)| *field == target)
            .map(|(_, text)| text.clone());
        let mut line = row().gap_1().child(label(name).flex_1().truncate());
        line = line.children(error.map(|text| {
            label(text)
                .text_size(px(12.))
                .text_color(Theme::global(cx).danger)
        }));
        if !config.is_default(bound) {
            line = line.child(self.reset_setting(id("reset"), Change::Reset(bound), cx));
        }
        for key in config.bound(bound) {
            let text = key.to_string();
            let action = setting(Change::Unbind(bound, key.clone()));
            line = line.child(
                kbd(text.clone()).flex().items_center().gap_1().child(
                    div()
                        .id(id(&text))
                        .cursor_pointer()
                        .hover(|cross| cross.text_color(rgb(TEXT)))
                        .child(icon("close").size(px(12.)))
                        .tooltip(move |window, cx| {
                            let text = format!("Remove {text}");
                            gpui::component::tooltip::Tooltip::new(text).build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.action(action.clone(), window, cx)
                        })),
                ),
            );
        }
        line = line.child(if recording {
            Button::new(id("add"))
                .small()
                .label("Press a key… Esc cancels")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set_capture(None, cx);
                    cx.notify();
                }))
        } else {
            Button::new(id("add"))
                .small()
                .ghost()
                .icon(icon("add").size(px(16.)))
                .accessibility_label(format!("Add a key for {name}"))
                .tooltip("Add a key")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_capture(Some(target), cx);
                    this.hotkeys.capture_error = None;
                    window.focus(&this.ui.focus, cx);
                    cx.notify();
                }))
        });
        line.into_any_element()
    }
}
