//! Actions on global hotkeys and the DS1 tool's shortcuts.
use super::*;

/// Toggles `game_id` in a hotkey's target-game list, refusing to remove the
/// last remaining game.
fn toggle_hotkey_game_targets(mut games: Vec<String>, game_id: &str) -> Vec<String> {
    if games.iter().any(|g| g == game_id) {
        if games.len() > 1 {
            games.retain(|g| g != game_id);
        }
    } else {
        games.push(game_id.to_owned());
    }
    games
}

impl Desktop {
    /// Handles global hotkey actions. Returns `false` when an apply request was
    /// queued behind an in-flight apply and the caller should return early.
    pub(super) fn global_hotkey_action(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match action {
            Action::AddHotkey => {
                let game = self.context().game;
                let items = veyveytool_core::desktop_hotkeys::commands(game)
                    .into_iter()
                    .map(|(name, value, description)| PickItem {
                        title: description,
                        detail: format!("{game} · {name}"),
                        action: Action::NewHotkey(game, name, value),
                        game: Some(game),
                    })
                    .collect();
                self.open_picker(items, "Pick a command to bind…", window, cx);
            }
            Action::NewHotkey(game, command, value) => {
                // Default to every game that has the command; the row's game
                // chips narrow it down.
                let games = veyveytool_core::desktop_hotkeys::games_with(&command);
                self.hotkeys
                    .config
                    .entries
                    .push(veyveytool_core::desktop_hotkeys::Hotkey {
                        game: veyveytool_core::route::game_id(game).into(),
                        games,
                        command,
                        value,
                        combo: String::new(),
                        pad: String::new(),
                    });
                let index = self.hotkeys.config.entries.len() - 1;
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                // Start recording right away: the next key press is the shortcut.
                self.hotkeys.capture_error = None;
                self.set_capture(Some(capture::Capture::Global(index)), cx);
                window.focus(&self.ui.focus, cx);
            }
            Action::RemoveHotkey(index) => {
                if index < self.hotkeys.config.entries.len() {
                    self.hotkeys.config.entries.remove(index);
                    // Field states are keyed by row; rebuild them.
                    self.ui.inputs.retain(|key, _| !key.contains("Hotkey"));
                }
                self.set_capture(None, cx);
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
                self.restart_hotkey_listener(cx);
            }
            Action::ApplyHotkeys(remove) => return self.apply_global_hotkeys(remove, cx),
            Action::OpenShortcutSettings => {
                if let Err(error) =
                    veyveytool_core::desktop_hotkeys::open_settings(self.hotkeys.desktop_kind)
                {
                    self.set_status(format!("{error:#}"), true);
                }
            }
            Action::CopyHotkeyCommands => match std::env::current_exe() {
                Ok(executable) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.hotkeys.config.commands_text(&executable),
                    ));
                    self.feedback.status =
                        "Copied hotkey commands (combination, tab, command)".into();
                }
                Err(error) => self.set_status(format!("{error:#}"), true),
            },
            Action::ToggleHotkeyGame(index, game) => {
                if let Some(hotkey) = self.hotkeys.config.entries.get_mut(index) {
                    let id = veyveytool_core::route::game_id(game);
                    hotkey.games = toggle_hotkey_game_targets(hotkey.targets(), id);
                }
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            Action::ToggleHotkeyFlash => {
                self.hotkeys.config.flash = !self.hotkeys.config.flash;
                if let Err(error) = self.hotkeys.config.save() {
                    self.set_status(format!("Save hotkeys: {error:#}"), true);
                }
            }
            _ => {}
        }
        true
    }

    fn apply_global_hotkeys(&mut self, remove: bool, cx: &mut Context<Self>) -> bool {
        // Writing desktop configs and running gsettings/KDE tools can take a
        // while: do it in the background, one at a time, and only change the
        // active state when it worked.
        if self.hotkeys.applying {
            self.hotkeys.apply_again = Some(remove);
            return false;
        }
        self.hotkeys.applying = true;
        self.feedback.status = if remove {
            "Removing hotkeys…".into()
        } else {
            "Applying hotkeys…".into()
        };
        let hotkeys = self.hotkeys.config.clone();
        let desktop = self.hotkeys.desktop_kind;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { hotkeys.apply(desktop, remove) })
                .await;
            let window = this.update(cx, |this, _| this.ui.main_window);
            let again = this.update(cx, |this, cx| {
                this.hotkeys.applying = false;
                match result {
                    Ok(message) => {
                        this.hotkeys.active = !remove;
                        this.set_status(message, false);
                    }
                    Err(error) => this.set_status(
                        format!(
                            "{} hotkeys: {error:#}",
                            if remove { "Remove" } else { "Apply" }
                        ),
                        true,
                    ),
                }
                this.restart_hotkey_listener(cx);
                cx.notify();
                this.hotkeys.apply_again.take()
            });
            // Something was set while this was on its way.
            if let (Ok(Some(remove)), Ok(window)) = (again, window) {
                let _ = window.update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.action(Action::ApplyHotkeys(remove), window, cx)
                    })
                });
            }
        })
        .detach();
        true
    }

    pub(super) fn confirm_ds1_hotkey(&mut self, replace: bool) {
        let Some((index, value, _)) = self.hotkeys.ds1_edit.clone() else {
            return;
        };
        let mut bindings = self.snapshot.ds1_settings.hotkeys.clone();
        let duplicate = veyveytool_core::ds1_hotkeys::combination(&value)
            .ok()
            .flatten()
            .is_some_and(|combo| {
                bindings.iter().any(|(name, binding)| {
                    name != veyveytool_core::hotkey::SHORTCUTS[index].0 && *binding == combo
                })
            });
        match veyveytool_core::ds1_hotkeys::set(&mut bindings, index, &value, replace) {
            Ok(()) => {
                self.request(Request::Ds1Practice(
                    veyveytool_core::ds1_practice::Action::SetHotkey {
                        index,
                        combination: value,
                        replace,
                    },
                ));
                self.hotkeys.ds1_edit = None;
            }
            Err(error) => {
                self.set_status(error.to_string(), true);
                if let Some((_, _, conflict)) = &mut self.hotkeys.ds1_edit {
                    *conflict = duplicate;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::toggle_hotkey_game_targets;

    #[test]
    fn toggle_hotkey_game_targets_keeps_at_least_one_game() {
        let one = vec!["dark-souls-1".into()];
        assert_eq!(
            toggle_hotkey_game_targets(one, "dark-souls-1"),
            vec!["dark-souls-1"]
        );

        let two = toggle_hotkey_game_targets(vec!["dark-souls-1".into()], "elden-ring");
        assert_eq!(two, vec!["dark-souls-1", "elden-ring"]);

        let back = toggle_hotkey_game_targets(two, "dark-souls-1");
        assert_eq!(back, vec!["elden-ring"]);
    }
}
