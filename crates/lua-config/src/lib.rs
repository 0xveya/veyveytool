#![doc = include_str!("../README.md")]
mod acts;
mod hotkeys;
mod shape;
mod state;
mod write;

use acts::Acts;
pub use acts::{Ask, Command, Does, Entry, Event, Key};
use state::{State, nothing, unknown};
use std::rc::Rc;
use veyveytool_core::{config::Layer, settings::Part};
use veyveytool_lua::{
    Place, describe,
    mlua::{self, Table, Value},
    place,
};
pub use veyveytool_lua::{Runtime, mlua::Error};
pub use write::{export, types};

/// What files like `init.lua` say.
pub struct Script {
    state: Rc<State>,
    acts: Rc<Acts>,
    lua: Rc<Runtime>,
}

/// What came of a function.
#[derive(Debug, Default)]
pub struct Done {
    pub asks: Vec<Ask>,
    pub problems: Vec<String>,
}

impl Script {
    /// For files that can set `parts`. What's in the runtime already stays, like
    /// a `vim` of the notes.
    pub fn new(lua: Rc<Runtime>, parts: Vec<Part>) -> mlua::Result<Self> {
        let (state, acts) = (Rc::new(State::new(parts)), Rc::default());
        add(&lua, &state, &acts)?;
        Ok(Self { state, acts, lua })
    }

    /// Runs a file. What's wrong in it is told and the rest counts, also what
    /// comes before a mistake that ends it. It fails if nothing was run.
    pub fn run(&self, name: &str, source: &str) -> Result<Done, String> {
        self.state.add_source(name, source);
        let file = self.lua.load(name, source);
        let file = file.map_err(|error| describe(&error, name))?;
        let result = self.acts.read(|| self.lua.call::<()>(&file, ()));
        Ok(self.done(result, name))
    }

    fn done(&self, result: mlua::Result<()>, name: &str) -> Done {
        self.state.read_lists();
        let mut problems = self.state.take_problems();
        problems.extend(result.err().map(|error| describe(&error, name)));
        Done {
            asks: self.acts.take_asks(),
            problems,
        }
    }

    /// Runs the function of a key or a row, which may set settings as well.
    pub fn call(&self, function: usize) -> Done {
        let result = self.acts.call(&self.lua, function, None);
        self.done(result, "")
    }

    /// Runs the functions that wait for this.
    pub fn tell(&self, event: &Event) -> Done {
        let mut all = Done::default();
        for function in self.acts.waiting_for(event) {
            let result = self.acts.call(&self.lua, function, Some(event));
            let done = self.done(result, "");
            all.asks.extend(done.asks);
            all.problems.extend(done.problems);
        }
        all
    }

    /// What a key does, if a file says so.
    pub fn key(&self, combo: &str) -> Option<Does> {
        let keys = self.acts.keys.borrow();
        let key = keys.iter().find(|key| key.combo == combo)?;
        Some(key.does.clone())
    }

    pub fn keys(&self) -> Vec<Key> {
        self.acts.keys.borrow().clone()
    }

    /// The rows for the palette.
    pub fn entries(&self) -> Vec<Entry> {
        self.acts.entries.borrow().clone()
    }

    /// The settings that were set.
    pub fn layer(&self) -> Layer {
        self.state.layer()
    }
}

/// Adds the table with everything of the app.
fn add(runtime: &Runtime, state: &Rc<State>, acts: &Rc<Acts>) -> mlua::Result<()> {
    let lua = runtime.lua();
    let meta = lua.create_table()?;
    let here = state.clone();
    meta.raw_set(
        "__index",
        lua.create_function(move |lua, (_, name): (Table, mlua::LuaString)| {
            let name = name.to_string_lossy();
            if let Some(part) = here.part(&name, lua)? {
                return Ok(part);
            }
            here.problem(format!("{}: {}", place(lua), unknown(&name, here.names())));
            nothing(lua)
        })?,
    )?;
    let here = state.clone();
    meta.raw_set(
        "__newindex",
        lua.create_function(
            move |lua, (_, name, value): (Table, mlua::LuaString, Value)| {
                let (name, place): (_, Place) = (name.to_string_lossy(), place(lua));
                if !here.set_part(&name, &value, place.clone()) {
                    here.problem(format!("{place}: {}", unknown(&name, here.names())));
                }
                Ok(())
            },
        )?,
    )?;
    meta.raw_set("__metatable", false)?;
    let table = lua.create_table()?;
    acts::add(lua, &table, state, acts)?;
    table.set_metatable(Some(meta))?;
    lua.globals().raw_set("veyveytool", &table)?;
    lua.globals().raw_set("vt", table)
}

#[cfg(test)]
mod tests;
