//! What a file does by itself: keys, rows in the palette and what happens after
//! something else did.
use crate::{
    hotkeys::{Extra, hotkey},
    shape::{close, pairs, shown},
    state::State,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};
use veyveytool_core::{
    desktop_hotkeys::{self, Hotkey},
    own, startup_spawn,
};
use veyveytool_hotkeys::{combination, is_alone};
use veyveytool_lua::{
    Place, Runtime,
    mlua::{self, Function, Lua, Table, Value, Variadic},
    place,
};

/// More can't be read or done at once anyway.
const MOST_ASKS: usize = 20;

/// What a function wants the app to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Something a hotkey can do.
    Command(Command),
    Say(String),
}

/// What a hotkey can do, like `saves next`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Does {
    /// What another key does, like `Ctrl+K`.
    Key(String),
    Command(Command),
    /// A function, for [`Script::call`](crate::Script::call).
    Call(usize),
    /// Nothing, not even what the app does with it.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// Like `Ctrl+Shift+E`.
    pub combo: String,
    pub does: Does,
    /// What it's for.
    pub about: String,
}

/// A row in the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub title: String,
    pub detail: String,
    pub does: Does,
}

/// Something a file can wait for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The app is attached to a game.
    Attach {
        game: String,
    },
    /// It isn't anymore.
    Detach {
        game: String,
    },
    /// A split of a run is done.
    Split {
        run: String,
        split: String,
        /// The one after it, if there is one.
        next: Option<String>,
        hits: u32,
    },
    Theme {
        name: String,
    },
}

impl Event {
    /// Their names, with what a function is given.
    pub(crate) const ALL: [(&str, &[(&str, &str)]); 4] = [
        ("attach", &[("game", "string")]),
        ("detach", &[("game", "string")]),
        (
            "split",
            &[
                ("run", "string"),
                ("split", "string"),
                ("next", "string?"),
                ("hits", "integer"),
            ],
        ),
        ("theme", &[("name", "string")]),
    ];

    fn name(&self) -> &'static str {
        match self {
            Self::Attach { .. } => "attach",
            Self::Detach { .. } => "detach",
            Self::Split { .. } => "split",
            Self::Theme { .. } => "theme",
        }
    }

    fn table(&self, lua: &Lua) -> mlua::Result<Table> {
        let table = lua.create_table()?;
        match self {
            Self::Attach { game } | Self::Detach { game } => table.raw_set("game", &**game)?,
            Self::Theme { name } => table.raw_set("name", &**name)?,
            Self::Split {
                run,
                split,
                next,
                hits,
            } => {
                table.raw_set("run", &**run)?;
                table.raw_set("split", &**split)?;
                table.raw_set("next", next.as_deref())?;
                table.raw_set("hits", *hits)?;
            }
        }
        Ok(table)
    }
}

#[derive(Default)]
pub(crate) struct Acts {
    pub keys: RefCell<Vec<Key>>,
    pub entries: RefCell<Vec<Entry>>,
    waiting: RefCell<Vec<(&'static str, usize)>>,
    functions: RefCell<HashMap<usize, Function>>,
    asks: RefCell<Vec<Ask>>,
    /// One of its functions runs, and not the file or one of Vim's keys.
    is_running: Cell<bool>,
    is_reading: Cell<bool>,
}

/// So that a number of a function is never one of another file's.
static NEXT: AtomicUsize = AtomicUsize::new(0);

impl Acts {
    fn bind(&self, function: Function) -> usize {
        let at = NEXT.fetch_add(1, Ordering::Relaxed);
        self.functions.borrow_mut().insert(at, function);
        at
    }

    fn ask(&self, ask: Ask) {
        let mut asks = self.asks.borrow_mut();
        if asks.len() < MOST_ASKS {
            asks.push(ask);
        }
    }

    pub fn take_asks(&self) -> Vec<Ask> {
        self.asks.take()
    }

    pub fn read<R>(&self, run: impl FnOnce() -> R) -> R {
        self.is_reading.set(true);
        let result = run();
        self.is_reading.set(false);
        result
    }

    /// The functions that wait for this.
    pub fn waiting_for(&self, event: &Event) -> Vec<usize> {
        let waiting = self.waiting.borrow();
        let waiting = waiting.iter().filter(|(name, _)| *name == event.name());
        waiting.map(|(_, function)| *function).collect()
    }

    pub fn call(&self, lua: &Runtime, function: usize, event: Option<&Event>) -> mlua::Result<()> {
        let Some(function) = self.functions.borrow().get(&function).cloned() else {
            return Ok(());
        };
        let event = event.map(|event| event.table(lua.lua())).transpose()?;
        self.is_running.set(true);
        let result = lua.call::<()>(&function, event);
        self.is_running.set(false);
        result
    }

    /// What a value that isn't a function means.
    fn does(&self, value: Value) -> Result<Does, String> {
        match value {
            Value::Function(function) => Ok(Does::Call(self.bind(function))),
            Value::String(text) => {
                let text = text.to_string_lossy();
                match combo(&text) {
                    Ok(combo) => Ok(Does::Key(combo)),
                    // `<C-` starts no command.
                    Err(problem) if text.starts_with('<') => Err(problem),
                    Err(_) => Command::read(&text).map(Does::Command),
                }
            }
            other => Err(format!(
                "it needs a function, a command or another key to do, not {}",
                shown(&other)
            )),
        }
    }
}

impl Command {
    /// Reads `saves next`.
    pub(crate) fn read(line: &str) -> Result<Self, String> {
        let line = line.trim();
        let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        if name != startup_spawn::COMMAND && desktop_hotkeys::games_with(name).is_empty() {
            let games = veyveytool_core::custom::GAMES;
            let names = games.map(desktop_hotkeys::commands).into_iter().flatten();
            let mut names: Vec<_> = names.map(|(name, ..)| name).collect();
            names.extend(own::ALL.map(|own| own.name.to_owned()));
            let close = close(name, names.iter().map(String::as_str));
            let close = close.map_or(String::new(), |name| format!(" Did you mean {name:?}?"));
            return Err(format!("There's no command {name:?}.{close}"));
        }
        let value = value.trim();
        Ok(Self {
            name: name.to_owned(),
            value: (!value.is_empty()).then(|| value.to_owned()),
        })
    }
}

impl std::fmt::Display for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.name)?;
        self.value
            .iter()
            .try_for_each(|value| write!(f, " {value}"))
    }
}

/// `<C-S-e>` or `Ctrl+Shift+E` as `Ctrl+Shift+E`.
pub(crate) fn combo(name: &str) -> Result<String, String> {
    let inner = name
        .strip_prefix('<')
        .and_then(|name| name.strip_suffix('>'));
    let written = match inner {
        None => name.to_owned(),
        Some(inner) => {
            let mut parts: Vec<_> = inner.split('-').collect();
            // `<C-->`
            if inner.ends_with("--") {
                parts.truncate(parts.len() - 2);
                parts.push("-");
            }
            let last = parts.len() - 1;
            let parts = parts.iter().enumerate().map(|(at, part)| {
                let part = match part.to_lowercase().as_str() {
                    "c" if at < last => "Ctrl",
                    "a" | "m" if at < last => "Alt",
                    "s" if at < last => "Shift",
                    "d" if at < last => "Super",
                    "bslash" => "\\",
                    _ => part,
                };
                part.to_owned()
            });
            parts.collect::<Vec<_>>().join("+")
        }
    };
    match combination(&written) {
        Ok(Some(combo)) => Ok(combo),
        Ok(None) => Err("It needs a key".into()),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

/// Adds the functions to `table`, which is `veyveytool`.
pub(crate) fn add(
    lua: &Lua,
    table: &Table,
    state: &Rc<State>,
    acts: &Rc<Acts>,
) -> mlua::Result<()> {
    let keymap = lua.create_table()?;
    let (here, told) = (acts.clone(), state.clone());
    let set = move |lua: &Lua, (key, does, how): (Value, Value, Value)| {
        let place = place(lua);
        if let Err(problem) = here.set_key(&key, does, &how, &place) {
            told.problem(format!("{place}: {problem}"));
        }
        Ok(())
    };
    keymap.raw_set("set", lua.create_function(set)?)?;
    let (here, told) = (acts.clone(), state.clone());
    let del = move |lua: &Lua, key: Value| {
        let place = place(lua);
        match text(&key, "vt.keymap.del", "a key").and_then(|key| combo(&key)) {
            Ok(combo) => here.del_key(combo),
            Err(problem) => told.problem(format!("{place}: {problem}")),
        }
        Ok(())
    };
    keymap.raw_set("del", lua.create_function(del)?)?;
    table.raw_set("keymap", keymap)?;

    let hotkey = lua.create_table()?;
    let here = state.clone();
    let set = move |lua: &Lua, (key, command, how): (Value, Value, Value)| {
        let place = place(lua);
        match read_hotkey(&key, &command, &how) {
            Ok(hotkey) => here.add_hotkey(hotkey, &place),
            Err(problem) => here.problem(format!("{place}: {problem}")),
        }
        Ok(())
    };
    hotkey.raw_set("set", lua.create_function(set)?)?;
    let here = state.clone();
    let del = move |lua: &Lua, key: Value| {
        let place = place(lua);
        match text(&key, "vt.hotkey.del", "a key").and_then(|key| combo(&key)) {
            Ok(combo) => here.remove_hotkey(&combo, &place),
            Err(problem) => here.problem(format!("{place}: {problem}")),
        }
        Ok(())
    };
    hotkey.raw_set("del", lua.create_function(del)?)?;
    table.raw_set("hotkey", hotkey)?;

    let palette = lua.create_table()?;
    let (here, told) = (acts.clone(), state.clone());
    let new = move |lua: &Lua, (title, does, how): (Value, Value, Value)| {
        if let Err(problem) = here.add_entry(&title, does, &how) {
            told.problem(format!("{}: {problem}", place(lua)));
        }
        Ok(())
    };
    palette.raw_set("add", lua.create_function(new)?)?;
    table.raw_set("palette", palette)?;

    let (here, told) = (acts.clone(), state.clone());
    let on = move |lua: &Lua, (event, function): (Value, Value)| {
        if let Err(problem) = here.wait(&event, function) {
            told.problem(format!("{}: {problem}", place(lua)));
        }
        Ok(())
    };
    table.raw_set("on", lua.create_function(on)?)?;

    let (here, told) = (acts.clone(), state.clone());
    let run = move |lua: &Lua, line: Value| {
        // A file that's read when the app starts does nothing by itself.
        let command = if here.is_running.get() {
            text(&line, "vt.cmd", "a command").and_then(|line| Command::read(&line))
        } else {
            Err("cmd only works in a function of a key, a row or an event".into())
        };
        match command {
            Ok(command) => here.ask(Ask::Command(command)),
            Err(problem) => told.problem(format!("{}: {problem}", place(lua))),
        }
        Ok(())
    };
    table.raw_set("cmd", lua.create_function(run)?)?;

    let globals = lua.globals();
    let say = says(lua, acts, globals.get("print").ok())?;
    globals.raw_set("print", &say)?;
    table.raw_set("notify", &say)?;
    if let Value::Table(vim) = globals.get("vim")? {
        vim.set("notify", says(lua, acts, vim.get("notify").ok())?)?;
    }
    Ok(())
}

/// A function that shows a line, or does what `other` does in one of Vim's keys.
fn says(lua: &Lua, acts: &Rc<Acts>, other: Option<Function>) -> mlua::Result<Function> {
    let acts = acts.clone();
    lua.create_function(move |_, values: Variadic<Value>| {
        if !(acts.is_running.get() || acts.is_reading.get())
            && let Some(other) = &other
        {
            return other.call(values);
        }
        let words = values.iter().map(Value::to_string);
        acts.ask(Ask::Say(words.collect::<mlua::Result<Vec<_>>>()?.join(" ")));
        Ok(())
    })
}

/// What's written as `value`, which `function` takes as `what`.
fn text(value: &Value, function: &str, what: &str) -> Result<String, String> {
    match value.as_string() {
        Some(text) => Ok(text.to_string_lossy()),
        None => Err(format!("{function} takes {what}, not {}", shown(value))),
    }
}

/// What `vt.hotkey.set` is given.
fn read_hotkey(key: &Value, command: &Value, how: &Value) -> Result<Hotkey, String> {
    let key = text(key, "vt.hotkey.set", "a key")?;
    let combo = match key.as_str() {
        // It's only on a controller.
        "" => String::new(),
        key => combo(key)?,
    };
    let command = text(command, "vt.hotkey.set", "a command")?;
    let command = Command::read(&command).map_err(|problem| format!("{key}: {problem}"))?;
    let mut extra = Extra::default();
    let table = match how {
        Value::Nil => Vec::new(),
        how => (how.as_table().and_then(pairs)).ok_or_else(|| {
            format!("{key}: it takes a table with games or pad after the command")
        })?,
    };
    for (name, value) in table {
        match (name.as_str(), &value) {
            ("games", Value::Table(games)) => {
                let games: mlua::Result<Vec<_>> = games.sequence_values().collect();
                extra.games = games.map_err(|_| format!("{key}: games takes a list of games"))?;
            }
            ("games", other) => extra.games = vec![text(other, "games", "a list of games")?],
            ("pad", other) => extra.pad = text(other, "pad", "buttons like \"R1+R2\"")?,
            _ => return Err(format!("{key}: There's no {name}, only games and pad")),
        }
    }
    if combo.is_empty() && extra.pad.is_empty() {
        return Err("vt.hotkey.set needs a key, or pad for a controller".into());
    }
    Ok(hotkey(combo, command, extra))
}

fn text_in(table: &Value, name: &str) -> Option<String> {
    let pairs = pairs(table.as_table()?)?;
    let (_, value) = pairs.into_iter().find(|(known, _)| known == name)?;
    Some(value.as_string()?.to_string_lossy())
}

impl Acts {
    fn set_key(&self, key: &Value, does: Value, how: &Value, place: &Place) -> Result<(), String> {
        // As in Neovim, where the mode comes first.
        if !matches!(how, Value::Nil | Value::Table(_)) {
            let takes = "a key, what it does and maybe { desc = \"…\" }, but no mode";
            return Err(format!("vt.keymap.set takes {takes}"));
        }
        let key = text(key, "vt.keymap.set", "a key")?;
        let combo = combo(&key)?;
        if is_alone(&combo) {
            return Err(format!("{key}: this key only works in vt.hotkey.set"));
        }
        let does = self
            .does(does)
            .map_err(|problem| format!("{key}: {problem}"))?;
        let about = text_in(how, "desc").unwrap_or_else(|| match &does {
            Does::Key(key) => key.clone(),
            Does::Command(command) => command.to_string(),
            Does::Call(_) | Does::Nothing => place.to_string(),
        });
        self.put(Key { combo, does, about });
        Ok(())
    }

    fn add_entry(&self, title: &Value, does: Value, how: &Value) -> Result<(), String> {
        let title = text(title, "vt.palette.add", "a title")?;
        let does = self.does(does);
        let does = does.map_err(|problem| format!("{title}: {problem}"))?;
        self.entries.borrow_mut().push(Entry {
            title,
            detail: text_in(how, "detail").unwrap_or_default(),
            does,
        });
        Ok(())
    }

    fn wait(&self, event: &Value, function: Value) -> Result<(), String> {
        let event = text(event, "vt.on", "an event")?;
        let names = Event::ALL.map(|(name, _)| name);
        let Some(name) = names.into_iter().find(|name| *name == event) else {
            let close = close(&event, names.into_iter());
            let close = close.map_or(String::new(), |name| format!(" Did you mean {name:?}?"));
            return Err(format!("There's no event {event:?}.{close}"));
        };
        let Value::Function(function) = function else {
            let is = shown(&function);
            return Err(format!("{name}: it needs a function to run, not {is}"));
        };
        let function = self.bind(function);
        self.waiting.borrow_mut().push((name, function));
        Ok(())
    }

    /// Takes away what the file has for a key, or what the app has.
    fn del_key(&self, combo: String) {
        let mut keys = self.keys.borrow_mut();
        let before = keys.len();
        keys.retain(|key| key.combo != combo);
        if keys.len() == before {
            drop(keys);
            self.put(Key {
                combo,
                does: Does::Nothing,
                about: "Nothing".into(),
            });
        }
    }

    fn put(&self, key: Key) {
        let mut keys = self.keys.borrow_mut();
        keys.retain(|other| other.combo != key.combo);
        keys.push(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_neovims_names_or_those_in_settings() {
        for (written, meant) in [
            ("<C-S-e>", "Ctrl+Shift+E"),
            ("<c-space>", "Ctrl+Space"),
            ("<M-PageUp>", "Alt+PageUp"),
            ("<F5>", "F5"),
            ("<C-->", "Ctrl+Minus"),
            ("ctrl+k", "Ctrl+K"),
        ] {
            assert_eq!(combo(written).as_deref(), Ok(meant), "{written}");
        }
        assert!(combo("e").unwrap_err().contains("needs Ctrl"));
        assert!(combo("<C-nope>").unwrap_err().starts_with("<C-nope>: "));
    }

    #[test]
    fn commands_are_those_of_hotkeys() {
        let command = Command::read(" saves  next ").unwrap();
        assert_eq!(command.to_string(), "saves next");
        assert_eq!(Command::read("no-death").unwrap().value, None);
        let problem = Command::read("no-deaht").unwrap_err();
        assert!(problem.ends_with("Did you mean \"no-death\"?"), "{problem}");
    }
}
