//! What the files do by themselves: keys, rows for Ctrl+K and functions that
//! wait for something.
use super::*;
use gpui::Keystroke;
use veyveytool_core::desktop_hotkeys::{self, Hotkey, combination, from_keystroke};
use veyveytool_lua_config::{Ask, Command, Does, Done, Event};

/// What functions may be told about, to see what's new.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Seen {
    game: Option<Game>,
    theme: String,
    split: Option<Split>,
}

/// Where a run is.
#[derive(Clone, Debug, PartialEq)]
struct Split {
    run: String,
    attempts: u32,
    at: usize,
}

/// `Ctrl+Shift+E` for a key that's pressed.
fn combo_of(key: &Keystroke) -> Option<String> {
    let held = key.modifiers;
    let text = from_keystroke(&key.key, held.control, held.alt, held.shift, held.platform)?;
    combination(&text).ok()?
}

/// The key that has this name.
fn keystroke(combo: &str) -> Option<Keystroke> {
    let (held, name) = combo.rsplit_once('+').unwrap_or(("", combo));
    let has = |name| held.split('+').any(|held| held == name);
    let modifiers = gpui::Modifiers {
        control: has("Ctrl"),
        alt: has("Alt"),
        shift: has("Shift"),
        platform: has("Super"),
        function: false,
    };
    let signs = "-=[];',./\\`".chars().map(String::from);
    let mut names = std::iter::once(name.to_lowercase()).chain(signs);
    names.find_map(|key| {
        let key = Keystroke {
            modifiers,
            key,
            key_char: None,
        };
        (combo_of(&key).as_deref() == Some(combo)).then_some(key)
    })
}

impl Desktop {
    /// Does what a file says for a key, and whether it says anything.
    pub(in crate::app) fn lua_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.lua.is_other_key {
            return false;
        }
        let Some(script) = &self.lua.script else {
            return false;
        };
        let does = combo_of(&event.keystroke).and_then(|combo| script.key(&combo));
        let Some(does) = does else {
            return false;
        };
        let is_repeated = event.is_held && !matches!(does, Does::Key(_));
        if !is_repeated {
            self.do_lua(does, window, cx);
        }
        true
    }

    /// What a key or a row in a file is for.
    pub(in crate::app) fn do_lua(
        &mut self,
        does: Does,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match does {
            Does::Nothing => {}
            Does::Command(command) => self.run_lua_command(command, cx),
            Does::Call(function) => {
                let done = (self.lua.script.as_ref()).map(|script| script.call(function));
                self.lua_done(done.unwrap_or_default(), cx);
            }
            Does::Key(combo) => {
                let Some(keystroke) = keystroke(&combo) else {
                    return self.set_status(format!("{combo} can't be pressed"), true);
                };
                let event = KeyDownEvent {
                    keystroke,
                    is_held: false,
                    prefer_character_input: false,
                };
                self.lua.is_other_key = true;
                self.key(&event, window, cx);
                self.lua.is_other_key = false;
            }
        }
    }

    /// Runs a command as a hotkey for every game that has it does.
    fn run_lua_command(&mut self, command: Command, cx: &mut Context<Self>) {
        let games = desktop_hotkeys::games_with(&command.name);
        let games = if games.is_empty() {
            let all = custom::GAMES.map(veyveytool_core::route::game_id);
            all.map(str::to_owned).to_vec()
        } else {
            games
        };
        let hotkey = Hotkey {
            game: games.first().cloned().unwrap_or_default(),
            games,
            command: command.name,
            value: command.value,
            combo: String::new(),
            pad: String::new(),
        };
        self.run_hotkey(&hotkey, cx);
    }

    /// Takes over what a function did.
    pub(super) fn lua_done(&mut self, done: Done, cx: &mut Context<Self>) {
        for ask in done.asks {
            match ask {
                Ask::Command(command) => self.run_lua_command(command, cx),
                Ask::Say(text) => self.set_status(text, false),
            }
        }
        let layer = self.lua.script.as_ref().map(Script::layer);
        if let Some(layer) = layer.filter(|layer| *layer != *config::layer()) {
            self.take_layer(layer, cx);
        }
        if !done.problems.is_empty() {
            self.set_status(done.problems.join("; "), true);
        }
        self.tell_lua(cx);
        cx.notify();
    }

    /// The rows of the files for Ctrl+K.
    pub(in crate::app) fn lua_items(&self) -> Vec<PickItem> {
        let entries = self.lua.script.iter().flat_map(Script::entries);
        let items = entries.map(|entry| PickItem {
            title: entry.title,
            detail: entry.detail,
            action: Action::Lua(entry.does),
            game: None,
        });
        items.collect()
    }

    /// The keys of the files, with what they're for.
    pub(in crate::app) fn lua_shortcuts(&self) -> Vec<(String, String)> {
        let keys = self.lua.script.iter().flat_map(Script::keys);
        keys.map(|key| (key.about, key.combo)).collect()
    }

    /// Tells the functions that wait for it what's new since the last time.
    pub(in crate::app) fn tell_lua(&mut self, cx: &mut Context<Self>) {
        if self.lua.script.is_none() || self.lua.is_telling {
            return;
        }
        let snapshot = &self.snapshot;
        let run = self.hit_run().filter(|run| !run.splits.is_empty());
        let split = run.map(|run| {
            let tally = self.hits.board.get(&run.key);
            Split {
                run: run.key.clone(),
                attempts: tally.attempts,
                at: tally.position(run),
            }
        });
        let now = Seen {
            game: snapshot.game.filter(|_| snapshot.connection.is_some()),
            theme: self.ui.look.themes.current().name.clone(),
            split,
        };
        let before = self.lua.seen.replace(now.clone());
        let Some(before) = before.filter(|before| *before != now) else {
            return;
        };
        let events = self.events(&before, &now);
        // What a function changes here isn't told to the others, or two could
        // go on forever.
        self.lua.is_telling = true;
        for event in events {
            let done = (self.lua.script.as_ref()).map(|script| script.tell(&event));
            self.lua_done(done.unwrap_or_default(), cx);
        }
        self.lua.is_telling = false;
        self.lua.seen = Some(Seen {
            theme: self.ui.look.themes.current().name.clone(),
            ..now
        });
    }

    fn events(&self, before: &Seen, now: &Seen) -> Vec<Event> {
        let mut events = Vec::new();
        if before.game != now.game {
            let id = |game| veyveytool_core::route::game_id(game).to_owned();
            events.extend(before.game.map(|game| Event::Detach { game: id(game) }));
            events.extend(now.game.map(|game| Event::Attach { game: id(game) }));
        }
        if before.theme != now.theme {
            let name = now.theme.clone();
            events.push(Event::Theme { name });
        }
        if let (Some(before), Some(now), Some(run)) = (&before.split, &now.split, self.hit_run())
            && (&before.run, before.attempts) == (&now.run, now.attempts)
        {
            let tally = self.hits.board.get(&run.key);
            let done = run.splits.iter().enumerate();
            let done = done.skip(before.at).take(now.at.saturating_sub(before.at));
            events.extend(done.map(|(at, split)| {
                Event::Split {
                    run: run.name.clone(),
                    split: split.name.clone(),
                    next: (run.splits.get(at + 1)).map(|next| next.name.clone()),
                    hits: tally
                        .now
                        .marks
                        .get(&split.key)
                        .map_or(0, |mark| mark.total()),
                }
            }));
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::{combo_of, keystroke};

    #[test]
    fn a_key_is_found_by_its_name() {
        for combo in [
            "Ctrl+K",
            "Ctrl+Shift+1",
            "Alt+PageUp",
            "Ctrl+Minus",
            "Ctrl+Shift+Equal",
            "F12",
            "Ctrl+Space",
            "Ctrl+Alt+Shift+Super+A",
        ] {
            let key = keystroke(combo).unwrap_or_else(|| panic!("no key for {combo}"));
            assert_eq!(combo_of(&key).as_deref(), Some(combo));
        }
        assert!(keystroke("Ctrl+Nope").is_none());
    }
}
