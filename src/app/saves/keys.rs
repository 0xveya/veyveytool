//! bawa's keys in the tab, and the list of them.
use super::{prompt::Prompt, *};
use widgets::{card, kbd};

/// The app's own shortcuts keep working whatever bawa's config binds.
pub(in crate::app) fn is_app_key(pressed: &gpui::Keystroke) -> bool {
    let (held, key) = (pressed.modifiers, pressed.key.as_str());
    held.platform
        || (held.control && !held.alt && matches!(key, "k" | "b" | "p" | "o" | "i"))
        || ((held.alt || held.control) && key.parse::<u8>().is_ok())
}

/// Keys every file manager has. They work too, unless bawa's config gives them
/// something else to do.
const USUAL: [(&str, Command); 2] = [("delete", Command::DeleteFile), ("f2", Command::Rename)];

fn usual(config: &Config) -> impl Iterator<Item = (Chord, Command)> {
    (USUAL.into_iter())
        .map(|(key, command)| (Chord::new(key, false, false, false), command))
        .filter(|(chord, _)| config.command(chord).is_none())
}

/// What a key does.
fn command(config: &Config, chord: &Chord) -> Option<Command> {
    (config.command(chord)).or_else(|| usual(config).find(|(key, _)| key == chord).map(|u| u.1))
}

/// Every command that has keys, with them.
fn listed_keys(config: &Config) -> Vec<(&'static str, Vec<String>)> {
    let commands = (Command::ALL.iter())
        .filter(|command| **command != Command::Quit)
        .map(|command| {
            let usual = (usual(config)).filter_map(|(key, on)| (on == *command).then_some(key));
            let keys = config.keys(*command).cloned().chain(usual);
            let keys: Vec<_> = keys.map(|key| key.to_string()).collect();
            (command.label(), keys)
        });
    let counted = [
        ("5 rows down", Command::OnDown),
        ("Row 5", Command::SelectLast),
    ]
    .into_iter()
    .map(|(name, command)| {
        let key = config.keys(command).next();
        (
            name,
            key.map(|key| format!("5 {key}")).into_iter().collect(),
        )
    });
    let extras = Extra::ALL.into_iter().map(|extra| {
        let key = config.extra_key(extra).map(|chord| chord.to_string());
        (extra.label(), key.into_iter().collect())
    });
    (commands.chain(extras).chain(counted))
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

impl Desktop {
    /// Whether bawa's keys work now: in the tab, or in its pane of the open
    /// workspace while that's in use and not hidden behind another zoomed pane.
    fn saves_has_keys(&self) -> bool {
        match self.workspaces.open {
            Some(id) => {
                if !self.saves.has_keys || !self.has_saves_pane(id) {
                    return false;
                }
                if let Some((panes::Scope::Custom(zoom_id), slot)) = self.panes.zoomed
                    && zoom_id == id
                    && slot != veyveytool_core::custom::Slot::Saves
                {
                    return false;
                }
                true
            }
            None => self.workspace.location.tab == Tab::Saves,
        }
    }

    pub(in crate::app) fn has_saves_pane(&self, workspace: u64) -> bool {
        (self.slots_of(workspace)).contains(&veyveytool_core::custom::Slot::Saves)
    }

    /// bawa's keys, while the tab is open and nothing is being typed.
    pub(in crate::app) fn saves_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_main = window.window_handle().window_id() == self.ui.main_window.window_id();
        if !is_main || !self.saves_has_keys() {
            return false;
        }
        let picker = match &self.ui.palette {
            // Keys are for the search once it has the focus.
            Some(palette) if palette.window.is_none() || !self.ui.focus.is_focused(window) => {
                return false;
            }
            Some(palette) => palette.window,
            None => None,
        };
        let held = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let is_app = is_app_key(&event.keystroke);
        let chord = Chord::new(key, held.control, held.alt, held.shift);
        // Only a command that comes right after it has a count.
        let had_count = self.saves.count.get().is_some();
        if had_count && (key == "escape" || is_app) {
            self.saves.count.take();
            cx.notify();
            if !is_app {
                return true;
            }
        }
        if let Some(picker) = picker {
            if self.saves.config.window_command(picker, &chord).is_none()
                && self.saves.count.push(&self.saves.config, &chord)
            {
                cx.notify();
                return true;
            }
            return !is_app && self.picker_key(picker, &chord, window, cx);
        }
        // Nothing happens behind the list of keys.
        if self.saves.help && !is_app {
            self.help_key(key, &chord, cx);
            return true;
        }
        if self.saves.prompt.as_ref().is_some_and(Prompt::is_text) {
            if key == "escape" {
                self.saves_action(SavesAction::Cancel, window, cx);
                return true;
            }
            return false;
        }
        if Self::typing(window) {
            return self.typing_key(key, held.control, window, cx);
        }
        if self.saves.prompt.is_some() {
            // The buttons take Enter and Space when they have the focus.
            if matches!(key, "space" | "enter") && !self.ui.focus.is_focused(window) {
                return false;
            }
            if !is_app {
                match self.saves.config.answer(&chord) {
                    Some(true) => self.saves_action(SavesAction::Confirm, window, cx),
                    Some(false) => self.saves_action(SavesAction::Cancel, window, cx),
                    None => {}
                }
                return true;
            }
        }
        // Space and Enter press the focused button, if it's one.
        let is_press = matches!(key, "space" | "enter") && !self.ui.focus.is_focused(window);
        if is_app || is_press {
            return false;
        }
        if self.saves.count.push(&self.saves.config, &chord) {
            cx.notify();
            return true;
        }
        match command(&self.saves.config, &chord) {
            Some(command) => {
                self.saves_command(command, window, cx);
                true
            }
            // A modifier by itself comes before the key it's for.
            None if matches!(key, "shift" | "control" | "alt" | "platform") => false,
            None => match self.saves.config.extra(&chord) {
                Some(extra) => {
                    self.saves.count.take();
                    self.saves_extra(extra, window, cx);
                    true
                }
                None => {
                    if self.saves.count.take().is_some() {
                        cx.notify();
                    }
                    false
                }
            },
        }
    }

    /// The list of keys is open: scroll or close it.
    fn help_key(&mut self, key: &str, chord: &Chord, cx: &mut Context<Self>) {
        let scroll = self.ui.scrolls.get("saves-keys").cloned();
        let step = |delta: f32| {
            if let Some(scroll) = &scroll {
                let before = scroll.offset();
                let to = (before.y + px(delta)).clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(point(before.x, to));
            }
        };
        if key == "escape" || self.saves.config.command(chord) == Some(Command::ToggleHelp) {
            self.saves.help = false;
            cx.notify();
        } else if key == "pagedown" {
            step(-180.);
        } else if key == "pageup" {
            step(180.);
        } else if let Some(cmd) = self.saves.config.help_command(chord) {
            match cmd {
                HelpCommand::Abort => {
                    self.saves.help = false;
                    cx.notify();
                }
                HelpCommand::ScrollDown => step(-32.),
                HelpCommand::ScrollUp => step(32.),
                HelpCommand::GoToTop => {
                    if let Some(scroll) = &scroll {
                        scroll.set_offset(point(px(0.), px(0.)));
                    }
                }
                HelpCommand::GoToBottom => {
                    if let Some(scroll) = &scroll {
                        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
                    }
                }
            }
        }
    }

    /// A key while something is typed; `false` if it's only text.
    fn typing_key(
        &mut self,
        key: &str,
        control: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let in_splits = self
            .saves
            .run_list
            .editor
            .as_ref()
            .is_some_and(|ed| ed.state.read(cx).focus_handle(cx).is_focused(window));
        if in_splits && ((control && key == "enter") || key == "escape") {
            self.saves_action(SavesAction::EditSplits(false), window, cx);
            return true;
        }
        if key == "escape" {
            let filter = self.field_key(self.context(), Field::SavesFilter, window);
            if (self.ui.inputs.get(&filter))
                .is_some_and(|input| input.state.read(cx).focus_handle(cx).is_focused(window))
            {
                self.filter_saves(String::new());
            }
            self.saves.send_note();
            window.focus(&self.ui.focus, cx);
            cx.notify();
            return true;
        }
        false
    }

    /// Every command with the keys bawa's config binds to it.
    pub(super) fn saves_keys_view(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.saves.help {
            return None;
        }
        let scroll = self
            .ui
            .scrolls
            .entry("saves-keys".into())
            .or_default()
            .clone();
        let rows: Vec<_> = (listed_keys(&self.saves.config).into_iter())
            .map(|(name, keys)| {
                row()
                    .h(dp(26.))
                    .gap_1()
                    .child(label(name).text_size(dp(13.)).flex_1().truncate())
                    .children(keys.into_iter().map(kbd))
            })
            .collect();
        let narrow = self.saves.room.get().width < dp(640.);
        let half = if narrow {
            rows.len()
        } else {
            rows.len().div_ceil(2)
        };
        let mut rows = rows.into_iter();
        let left: Vec<_> = rows.by_ref().take(half).collect();
        Some(
            div()
                .id("saves-keys-back")
                .absolute()
                .inset_0()
                .bg(rgba(0x000000aa))
                .flex()
                .justify_center()
                .items_start()
                .when(!narrow, |back| back.pt(dp(60.)))
                .occlude()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.saves.help = false;
                    cx.notify();
                }))
                .child(
                    card()
                        .id("saves-keys-card")
                        .relative()
                        .w(dp(if narrow { 380. } else { 700. }))
                        .max_w_full()
                        .max_h(relative(0.9))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(|_, _, cx| cx.stop_propagation())
                        .child(
                            div()
                                .id("saves-keys-list")
                                .max_h(relative(1.))
                                .overflow_y_scroll()
                                .track_scroll(&scroll)
                                .child(
                                    div()
                                        .flex()
                                        .gap_8()
                                        .child(column().flex_1().children(left))
                                        .when(!narrow, |list| {
                                            list.child(column().flex_1().children(rows))
                                        }),
                                ),
                        )
                        .vertical_scrollbar(&scroll),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Chord, Command, Config, command, is_app_key, listed_keys};
    use gpui_kit::Keystroke;

    #[test]
    fn the_app_keeps_its_own_shortcuts() {
        let is_app = |keys| is_app_key(&Keystroke::parse(keys).unwrap());
        for keys in ["ctrl-k", "ctrl-shift-k", "ctrl-1", "alt-2", "cmd-j"] {
            assert!(is_app(keys), "{keys}");
        }
        for keys in ["k", "5", "ctrl-d", "ctrl-alt-k", "alt-k"] {
            assert!(!is_app(keys), "{keys}");
        }
    }

    #[test]
    fn the_usual_keys_work_unless_bawa_uses_them() {
        let delete = Chord::new("delete", false, false, false);
        let bound = |config: &Config| command(config, &delete);
        assert_eq!(bound(Config::defaults()), Some(Command::DeleteFile));
        let config = Config::parse("[key_bindings]\ndelete = \"rename\"").unwrap();
        assert_eq!(bound(&config), Some(Command::Rename));
    }

    #[test]
    fn only_commands_with_keys_are_listed() {
        let listed = listed_keys(Config::defaults());
        assert!(listed.iter().all(|(_, keys)| !keys.is_empty()));
        assert!(
            listed
                .iter()
                .all(|(name, _)| *name != Command::Quit.label())
        );
        let (_, keys) = listed.iter().find(|(name, _)| *name == "Row 5").unwrap();
        assert!(matches!(&keys[..], [key] if key.starts_with("5 ")));
    }
}
