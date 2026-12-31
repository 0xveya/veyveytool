//! What a file has set so far, and the table it's done with.
use crate::{
    hotkeys::{is_instead, is_same, usual_hotkeys},
    shape::{Shape, close, lua_name, pairs},
};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    rc::Rc,
};
use toml::{Table as Settings, Value as Setting};
use veyveytool_core::{
    config::{Layer, merge},
    desktop_hotkeys::{Hotkey, combination},
    settings::Part,
};
use veyveytool_lua::{
    Place,
    mlua::{self, Function, Lua, Table, Value},
    place,
};

/// More of them can't be read anyway.
const MOST_PROBLEMS: usize = 20;

const HOTKEYS: &str = "global-hotkeys";

struct Known {
    part: Part,
    lua: String,
    shape: OnceCell<Rc<Shape>>,
    /// Without what's set in Lua.
    stored: OnceCell<Settings>,
}

impl Known {
    fn shape(&self) -> Rc<Shape> {
        let shape = || Rc::new(Shape::of(&self.part.schema().to_value()));
        self.shape.get_or_init(shape).clone()
    }

    fn stored(&self) -> &Settings {
        // What's wrong with the file is told when it's read for the app.
        (self.stored).get_or_init(|| self.part.stored().unwrap_or_default())
    }
}

/// A list a file got, to see whether it changed it.
struct List {
    at: At,
    table: Table,
    was: Setting,
    place: Place,
}

/// A value for a place in the settings.
struct Leaf {
    at: At,
    value: Setting,
    place: Place,
}

/// A place in the settings.
#[derive(Clone)]
struct At {
    /// As in the files, with the part first.
    path: Vec<String>,
    /// As in Lua.
    shown: String,
    shape: Rc<Shape>,
}

impl At {
    fn inside(&self, name: &str) -> Result<Self, String> {
        let (name, shown, shape) = match &*self.shape {
            Shape::Map(each) => (name, name, (**each).clone()),
            shape => match shape.field(name) {
                Some(field) => (field.name.as_str(), field.lua.as_str(), field.shape.clone()),
                None => return Err(shape.unknown(name, &self.shown)),
            },
        };
        let mut path = self.path.clone();
        path.push(name.to_owned());
        Ok(Self {
            path,
            shown: format!("{}.{shown}", self.shown),
            shape: Rc::new(shape),
        })
    }
}

pub(crate) struct State {
    known: Vec<Known>,
    /// The lines of the files, by their names.
    sources: RefCell<HashMap<String, Vec<String>>>,
    layer: RefCell<Layer>,
    problems: RefCell<Vec<String>>,
    lists: RefCell<Vec<List>>,
    /// The hotkeys of the files, which don't take keys away from each other.
    hotkeys: RefCell<Vec<Hotkey>>,
}

impl State {
    pub fn new(parts: Vec<Part>) -> Self {
        let known = parts.into_iter().map(|part| Known {
            part,
            lua: lua_name(part.name()),
            shape: OnceCell::new(),
            stored: OnceCell::new(),
        });
        Self {
            known: known.collect(),
            sources: RefCell::default(),
            layer: RefCell::default(),
            problems: RefCell::default(),
            lists: RefCell::default(),
            hotkeys: RefCell::default(),
        }
    }

    pub fn add_source(&self, name: &str, source: &str) {
        let lines = source.lines().map(str::to_owned).collect();
        (self.sources.borrow_mut()).insert(name.to_owned(), lines);
    }

    pub fn layer(&self) -> Layer {
        self.layer.borrow().clone()
    }

    /// What was wrong since the last time.
    pub fn take_problems(&self) -> Vec<String> {
        self.problems.take()
    }

    pub fn problem(&self, text: String) {
        let mut problems = self.problems.borrow_mut();
        if problems.len() < MOST_PROBLEMS && !problems.contains(&text) {
            problems.push(text);
        }
    }

    /// The names after `veyveytool.`.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let parts = self.known.iter().map(|known| known.lua.as_str());
        parts.chain(["keymap", "hotkey", "palette", "on", "cmd", "notify"])
    }

    fn known(&self, name: &str) -> Option<&Known> {
        self.known.iter().find(|known| known.part.name() == name)
    }

    /// The part of the settings with this name in Lua.
    pub fn part(self: &Rc<Self>, name: &str, lua: &Lua) -> mlua::Result<Option<Table>> {
        let known = self.known.iter().find(|known| known.lua == lua_name(name));
        let Some(known) = known else {
            return Ok(None);
        };
        let at = At {
            path: vec![known.part.name().to_owned()],
            shown: known.lua.clone(),
            shape: known.shape(),
        };
        self.table(at, lua).map(Some)
    }

    /// Sets a whole part.
    pub fn set_part(&self, name: &str, value: &Value, place: Place) -> bool {
        let known = self.known.iter().find(|known| known.lua == lua_name(name));
        let Some(known) = known else {
            return false;
        };
        let at = At {
            path: vec![known.part.name().to_owned()],
            shown: known.lua.clone(),
            shape: known.shape(),
        };
        self.set(&at, value, place);
        true
    }

    /// A table that reads and writes the settings at `at`.
    fn table(self: &Rc<Self>, at: At, lua: &Lua) -> mlua::Result<Table> {
        let meta = lua.create_table()?;
        let (state, here) = (self.clone(), at.clone());
        meta.raw_set(
            "__index",
            lua.create_function(move |lua, (_, name): (Table, Value)| {
                let place = place(lua);
                match here.inside(&text(&name)) {
                    Ok(at) if at.shape.has_names() => state.table(at, lua).map(Value::Table),
                    Ok(at) => state.get(at, place, lua),
                    Err(problem) => {
                        state.problem(format!("{place}: {problem}"));
                        nothing(lua).map(Value::Table)
                    }
                }
            })?,
        )?;
        let (state, here) = (self.clone(), at.clone());
        meta.raw_set(
            "__newindex",
            lua.create_function(move |lua, (_, name, value): (Table, Value, Value)| {
                let place = place(lua);
                match here.inside(&text(&name)) {
                    Ok(at) => state.set(&at, &value, place),
                    Err(problem) => state.problem(format!("{place}: {problem}")),
                }
                Ok(())
            })?,
        )?;
        let state = self.clone();
        meta.raw_set(
            "__pairs",
            lua.create_function(move |lua, _: Table| {
                let now = Setting::Table(state.all(&at));
                let next: Function = lua.globals().raw_get("next")?;
                Ok((next, at.shape.give(&now, lua)?, Value::Nil))
            })?,
        )?;
        meta.raw_set("__metatable", false)?;
        let table = lua.create_table()?;
        table.set_metatable(Some(meta))?;
        Ok(table)
    }

    /// What a table of the settings has now.
    fn all(&self, at: &At) -> Settings {
        let Some(known) = at.path.first().and_then(|name| self.known(name)) else {
            return Settings::new();
        };
        let mut all = known.stored().clone();
        if let Some(set) = self.layer.borrow().part(known.part.name()) {
            merge(&mut all, set);
        }
        for name in &at.path[1..] {
            all = match all.remove(name) {
                Some(Setting::Table(inner)) => inner,
                _ => return Settings::new(),
            };
        }
        all
    }

    fn get(&self, at: At, place: Place, lua: &Lua) -> mlua::Result<Value> {
        let [folder @ .., name] = at.path.as_slice() else {
            return Ok(Value::Nil);
        };
        let folder = At {
            path: folder.to_vec(),
            ..at.clone()
        };
        let Some(was) = self.all(&folder).remove(name) else {
            return Ok(Value::Nil);
        };
        let value = at.shape.give(&was, lua)?;
        if let Value::Table(table) = &value {
            self.lists.borrow_mut().push(List {
                at,
                table: table.clone(),
                was,
                place,
            });
        }
        Ok(value)
    }

    /// Takes over what a file did to the lists it got.
    pub fn read_lists(&self) {
        for list in self.lists.take() {
            let value = Value::Table(list.table);
            let now = list.at.shape.take(&value, &list.at.shown);
            if now.as_ref() != Ok(&list.was) {
                self.set(&list.at, &value, list.place);
            }
        }
    }

    /// Sets what's at `at` to a value from the line `end`, which is the last
    /// one of a table.
    fn set(&self, at: &At, value: &Value, end: Place) {
        let from = match value {
            Value::Table(_) => self.start(&end, at),
            _ => end.clone(),
        };
        let mut leaves = Vec::new();
        self.read(at, value, &from, end.line, &mut leaves);
        self.keep(leaves);
    }

    /// Adds what's in `value` to `leaves`.
    fn read(&self, at: &At, value: &Value, place: &Place, end: usize, leaves: &mut Vec<Leaf>) {
        match value {
            Value::Nil => {
                self.layer.borrow_mut().remove(&at.path);
            }
            Value::Table(table) if at.shape.has_names() => {
                let Some(pairs) = pairs(table) else {
                    let takes = at.shape.describe();
                    let problem = format!("{place}: {} takes {takes}, not a list", at.shown);
                    return self.problem(problem);
                };
                for (name, value) in pairs {
                    let line = self.line(&name, place.line..=end);
                    let place = Place {
                        line: line.unwrap_or(place.line),
                        ..place.clone()
                    };
                    match at.inside(&name) {
                        Ok(at) => self.read(&at, &value, &place, end, leaves),
                        Err(problem) => self.problem(format!("{place}: {problem}")),
                    }
                }
            }
            value => match at.shape.take(value, &at.shown) {
                Ok(value) => leaves.push(Leaf {
                    at: at.clone(),
                    value,
                    place: place.clone(),
                }),
                Err(problem) => self.problem(format!("{place}: {problem}")),
            },
        }
    }

    /// Sets these, which are in one part, except for those that don't fit.
    fn keep(&self, mut leaves: Vec<Leaf>) {
        if self.try_to_keep(&leaves).is_ok() {
            return;
        }
        // One can need another one, and a table has no order.
        loop {
            let mut wrong = Vec::new();
            let count = leaves.len();
            for leaf in leaves {
                if let Err(problem) = self.try_to_keep(std::slice::from_ref(&leaf)) {
                    wrong.push((leaf, problem));
                }
            }
            if wrong.len() == count {
                for (Leaf { at, place, .. }, problem) in wrong {
                    let problem = problem.lines().next().unwrap_or_default();
                    self.problem(format!("{place}: {}: {problem}", at.shown));
                }
                return;
            }
            leaves = wrong.into_iter().map(|(leaf, _)| leaf).collect();
        }
    }

    fn try_to_keep(&self, leaves: &[Leaf]) -> Result<(), String> {
        let name = leaves.first().and_then(|leaf| leaf.at.path.first());
        let Some(known) = name.and_then(|name| self.known(name)) else {
            return Ok(());
        };
        let mut layer = self.layer.borrow_mut();
        let mut before = known.stored().clone();
        if let Some(set) = layer.part(known.part.name()) {
            merge(&mut before, set);
        }
        let mut only = Layer::default();
        for leaf in leaves {
            only.set(&leaf.at.path, leaf.value.clone(), String::new());
        }
        let mut after = before.clone();
        if let Some(set) = only.part(known.part.name()) {
            merge(&mut after, set);
        }
        if let Err(problem) = known.part.fits(after)
            && known.part.fits(before).as_ref() != Err(&problem)
        {
            return Err(problem);
        }
        for leaf in leaves {
            layer.set(&leaf.at.path, leaf.value.clone(), leaf.place.to_string());
        }
        Ok(())
    }

    /// Adds a hotkey to those there are, instead of what its key did before.
    pub fn add_hotkey(&self, hotkey: Hotkey, place: &Place) {
        let usual = usual_hotkeys(self.known(HOTKEYS).map(|known| &known.part));
        let same = usual.iter().find(|usual| is_same(&hotkey, usual));
        let hotkey = same.cloned().unwrap_or(hotkey);
        self.hotkeys.borrow_mut().push(hotkey.clone());
        self.edit_hotkeys(place, |all| {
            let here = self.hotkeys.borrow();
            // The app opens the panel with a key of its own, unless it has one.
            let is_usual = |old: &Hotkey| hotkey.opens_panel() && usual.contains(old);
            let is_gone = |old: &Hotkey| is_instead(&hotkey, old) || is_usual(old);
            all.retain(|old| *old != hotkey && (here.contains(old) || !is_gone(old)));
            all.push(hotkey);
        });
    }

    pub fn remove_hotkey(&self, combo: &str, place: &Place) {
        let is_other = |hotkey: &Hotkey| {
            let key = combination(&hotkey.combo).ok().flatten();
            key.as_deref() != Some(combo)
        };
        self.edit_hotkeys(place, |all| all.retain(is_other));
    }

    fn edit_hotkeys(&self, place: &Place, edit: impl FnOnce(&mut Vec<Hotkey>)) {
        let Some(known) = self.known(HOTKEYS) else {
            return;
        };
        let folder = At {
            path: vec![HOTKEYS.to_owned()],
            shown: known.lua.clone(),
            shape: known.shape(),
        };
        let Ok(at) = folder.inside("entries") else {
            return;
        };
        let all = self.all(&folder).remove("entries");
        let mut all = all.map_or_else(Vec::new, |all| all.try_into().unwrap_or_default());
        edit(&mut all);
        match Setting::try_from(all) {
            Ok(value) => self.keep(vec![Leaf {
                at,
                value,
                place: place.clone(),
            }]),
            Err(problem) => self.problem(format!("{place}: {problem}")),
        }
    }

    /// The line where a table begins that ends at `end`.
    fn start(&self, end: &Place, at: &At) -> Place {
        let name = at.path.last().map(String::as_str).unwrap_or_default();
        let line = (1..=end.line).rev();
        let mut line = line.filter(|line| self.line(name, *line..=*line).is_some());
        Place {
            line: line.next().unwrap_or(end.line),
            ..end.clone()
        }
    }

    /// The first of `lines` that gives `name` a value.
    fn line(&self, name: &str, lines: std::ops::RangeInclusive<usize>) -> Option<usize> {
        let sources = self.sources.borrow();
        let mut lines = lines;
        lines.find(|line| {
            let mut sources = sources.values().filter_map(|lines| lines.get(line - 1));
            sources.any(|text| gives(text, name) || gives(text, &lua_name(name)))
        })
    }
}

/// Whether a line has something like `name =` or `["name"] =`.
fn gives(line: &str, name: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    !name.is_empty()
        && line.match_indices(name).any(|(at, _)| {
            let after = line[at + name.len()..].trim_start_matches(['"', '\'', ']']);
            let after = after.trim_start();
            !line[..at].ends_with(is_word) && after.starts_with('=') && !after.starts_with("==")
        })
}

fn text(name: &Value) -> String {
    match name {
        Value::String(name) => name.to_string_lossy(),
        Value::Integer(number) => number.to_string(),
        other => other.type_name().to_owned(),
    }
}

/// Stands in for what isn't there, so that the rest of the file counts.
pub(crate) fn nothing(lua: &Lua) -> mlua::Result<Table> {
    let meta = lua.create_table()?;
    let table = lua.create_table()?;
    let itself = table.clone();
    meta.raw_set(
        "__index",
        lua.create_function(move |_, ()| Ok(itself.clone()))?,
    )?;
    meta.raw_set("__newindex", lua.create_function(|_, ()| Ok(()))?)?;
    meta.raw_set("__call", lua.create_function(|_, ()| Ok(()))?)?;
    table.set_metatable(Some(meta))?;
    Ok(table)
}

/// The problem with a name that isn't there.
pub(crate) fn unknown<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> String {
    let close = close(name, names).map_or(String::new(), |name| format!(" Did you mean {name}?"));
    format!("There's no veyveytool.{name}.{close}")
}
