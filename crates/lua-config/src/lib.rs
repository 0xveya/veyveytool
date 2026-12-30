#![doc = include_str!("../README.md")]
mod shape;
mod state;

use state::{State, nothing, unknown};
use std::rc::Rc;
use veyveytool_core::{config::Layer, settings::Part};
use veyveytool_lua::{
    Place, describe,
    mlua::{self, Table, Value},
    place,
};
pub use veyveytool_lua::{Runtime, mlua::Error};

/// What files like `init.lua` say.
pub struct Script {
    state: Rc<State>,
    lua: Rc<Runtime>,
}

impl Script {
    /// For files that can set `parts`.
    pub fn new(lua: Rc<Runtime>, parts: Vec<Part>) -> mlua::Result<Self> {
        let state = Rc::new(State::new(parts));
        add(&lua, &state)?;
        Ok(Self { state, lua })
    }

    /// Runs a file and gives back what's wrong in it. The rest counts, and what
    /// comes before a mistake that ends it. It fails if nothing was run.
    pub fn run(&self, name: &str, source: &str) -> Result<Vec<String>, String> {
        self.state.add_source(name, source);
        let file = self.lua.load(name, source);
        let file = file.map_err(|error| describe(&error, name))?;
        let error = self.lua.call::<()>(&file, ()).err();
        self.state.read_lists();
        let mut problems = self.state.take_problems();
        problems.extend(error.map(|error| describe(&error, name)));
        Ok(problems)
    }

    /// The settings that were set.
    pub fn layer(&self) -> Layer {
        self.state.layer()
    }
}

/// Adds the table with everything of the app.
fn add(runtime: &Runtime, state: &Rc<State>) -> mlua::Result<()> {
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
    table.set_metatable(Some(meta))?;
    lua.globals().raw_set("veyveytool", &table)?;
    lua.globals().raw_set("vt", table)
}

#[cfg(test)]
mod tests;
