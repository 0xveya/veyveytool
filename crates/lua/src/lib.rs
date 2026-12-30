#![doc = include_str!("../README.md")]
pub use mlua;

use mlua::{
    FromLuaMulti, Function, HookTriggers, IntoLuaMulti, Lua, LuaOptions, MultiValue, StdLib, Table,
    Value, VmState,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

/// Functions that take longer are ended, so that the app never hangs.
const LONGEST: Duration = Duration::from_millis(500);
const MOST_MEMORY: usize = 64 << 20;

/// Lua without files, programs and endless loops.
pub struct Runtime {
    lua: Lua,
    /// When what runs has to be done.
    end: Rc<Cell<Instant>>,
}

impl Runtime {
    pub fn new() -> mlua::Result<Self> {
        let end = Rc::new(Cell::new(Instant::now() + LONGEST));
        let libraries = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::OS;
        let lua = Lua::new_with(libraries, LuaOptions::default())?;
        lua.set_memory_limit(MOST_MEMORY)?;
        let globals = lua.globals();
        for name in [
            "load",
            "loadfile",
            "dofile",
            "collectgarbage",
            "require",
            "xpcall",
        ] {
            globals.raw_remove(name)?;
        }
        let os: Table = globals.get("os")?;
        let kept = lua.create_table()?;
        for name in ["clock", "date", "difftime", "time"] {
            kept.set(name, os.get::<Function>(name)?)?;
        }
        globals.set("os", kept)?;
        globals.set("pcall", pcall(&lua, end.clone())?)?;
        let over = end.clone();
        let triggers = HookTriggers::new().every_nth_instruction(10_000);
        lua.set_hook(triggers, move |_, place| {
            if Instant::now() > over.get() {
                let line = place.current_line().unwrap_or(0);
                let file = place.source().short_src.unwrap_or_default().into_owned();
                let why = format!("{file}:{line}: It took too long");
                return Err(mlua::Error::runtime(why));
            }
            Ok(VmState::Continue)
        })?;
        Ok(Self { lua, end })
    }

    /// To add what a file can use.
    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    /// Reads a file without running it, which fails if it isn't Lua.
    pub fn load(&self, name: &str, source: &str) -> mlua::Result<Function> {
        let file = self.lua.load(source).set_name(format!("={name}"));
        file.into_function()
    }

    pub fn call<R: FromLuaMulti>(
        &self,
        function: &Function,
        values: impl IntoLuaMulti,
    ) -> mlua::Result<R> {
        self.end.set(Instant::now() + LONGEST);
        function.call(values)
    }
}

/// Lua's own would catch the end of an endless loop, and go on.
fn pcall(lua: &Lua, end: Rc<Cell<Instant>>) -> mlua::Result<Function> {
    lua.create_function(move |lua, (function, values): (Function, MultiValue)| {
        match function.call::<MultiValue>(values) {
            Ok(mut values) => {
                values.push_front(Value::Boolean(true));
                Ok(values)
            }
            Err(error) if Instant::now() > end.get() => Err(error),
            Err(error) => (false, describe(&error, "")).into_lua_multi(lua),
        }
    })
}

/// The error in a line, with the place in the file.
pub fn describe(error: &mlua::Error, name: &str) -> String {
    let (mut cause, mut place) = (error.clone(), None);
    while let mlua::Error::CallbackError {
        traceback,
        cause: inner,
    } = &cause
    {
        let mut places = traceback.lines().map(str::trim);
        let at = places.find_map(|line| {
            let (at, _) = line.split_once(": in ")?;
            at.contains(".lua:").then(|| at.to_owned())
        });
        place = place.or(at);
        cause = (**inner).clone();
    }
    let text = match &cause {
        mlua::Error::RuntimeError(text) => text.clone(),
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        other => other.to_string(),
    };
    let text = text.lines().next().unwrap_or_default().trim();
    match place {
        Some(place) if !text.contains(".lua:") => format!("{place}: {text}"),
        None if !text.contains(".lua:") && !name.is_empty() => format!("{name}: {text}"),
        _ => text.to_owned(),
    }
}
