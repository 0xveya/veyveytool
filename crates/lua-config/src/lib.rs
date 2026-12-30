#![doc = include_str!("../README.md")]
mod shape;
mod state;

use state::{Place, State, nothing, place, unknown};
use std::rc::Rc;
use veyveytool_core::{config::Layer, settings::Part};
use veyveytool_lua::{
    Runtime, describe,
    mlua::{self, Table, Value},
};

/// What `init.lua` says.
pub struct Script {
    state: Rc<State>,
    /// What's wrong in it. The rest counts.
    pub problems: Vec<String>,
}

impl Script {
    /// Runs a file that can set `parts`. What comes before a mistake counts, and
    /// it fails only if nothing of the file could be run.
    pub fn read(name: &str, source: &str, parts: Vec<Part>) -> Result<Self, String> {
        let state = Rc::new(State::new(parts));
        state.add_source(name, source);
        let run = || {
            let lua = Runtime::new()?;
            add(&lua, &state)?;
            let file = lua.load(name, source)?;
            let error = lua.call::<()>(&file, ()).err();
            // They're gone with the runtime.
            state.read_lists();
            Ok(error)
        };
        let error = run().map_err(|error: mlua::Error| describe(&error, name))?;
        let mut problems = state.take_problems();
        problems.extend(error.map(|error| describe(&error, name)));
        Ok(Self { state, problems })
    }

    /// The settings it sets.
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
