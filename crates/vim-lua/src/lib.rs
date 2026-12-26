#![doc = include_str!("../README.md")]
mod api;

use api::{Bound, Shared};
use mlua::{
    Function, HookTriggers, IntoLuaMulti as _, Lua, LuaOptions, MultiValue, StdLib, Table, Value,
    VmState,
};
use std::{
    rc::Rc,
    time::{Duration, Instant},
};
use veyveytool_vim::{Clipboard, Keymap, Options, Outcome, View, Vim};

/// A file to start from, with everything in it switched off.
pub const EXAMPLE: &str = include_str!("notes.lua");

/// Functions that take longer are ended, so that the editor never hangs.
const LONGEST: Duration = Duration::from_millis(500);
const MOST_MEMORY: usize = 64 << 20;

/// What a file of settings came to.
pub struct Config {
    pub options: Options,
    pub keymap: Keymap,
    /// How long to wait for the rest of a mapping.
    pub timeout: Duration,
    /// What the file said that means nothing here.
    pub problems: Vec<String>,
    /// Where it stopped. What came before that counts.
    pub error: Option<String>,
    shared: Rc<Shared>,
    // Its functions are in it.
    _lua: Lua,
}

impl Config {
    /// Runs a file. Without it there are the options and mappings of `vim`.
    /// It fails only if nothing of the file could be run.
    pub fn read(name: &str, source: &str, vim: Vim) -> Result<Self, String> {
        let shared = Rc::new(Shared::new(vim));
        let run = || {
            let lua = sandbox(&shared)?;
            api::add(&lua, &shared)?;
            shared.end.set(Instant::now() + LONGEST);
            let file = lua.load(source).set_name(format!("={name}"));
            let result = file.into_function()?.call::<()>(());
            Ok((lua, result.err()))
        };
        let (lua, error) = run().map_err(|error| describe(&error, name))?;
        let (options, keymap) = {
            let vim = shared.vim.borrow();
            (vim.options, vim.keymap.clone())
        };
        Ok(Self {
            options,
            keymap,
            timeout: shared.timeout.get(),
            problems: shared.problems.take(),
            error: error.map(|error| describe(&error, name)),
            shared,
            _lua: lua,
        })
    }

    /// Runs the function of a mapping ([`veyveytool_vim::Ask::Call`]).
    pub fn call(
        &self,
        function: usize,
        vim: &mut Vim,
        view: &View,
        clipboard: &mut dyn Clipboard,
    ) -> Outcome {
        *self.shared.copied.borrow_mut() = api::Copied::new(clipboard.get());
        let outcome = vim.at_once(view, |vim| {
            self.shared
                .vim
                .swap(&std::cell::RefCell::new(std::mem::take(vim)));
            let result = self.run(function);
            *vim = self.shared.vim.take();
            if let Err(error) = result {
                vim.say(describe(&error, ""));
            }
        });
        if let Some(text) = self.shared.copied.take().written {
            clipboard.set(&text);
        }
        outcome
    }

    fn run(&self, function: usize) -> mlua::Result<()> {
        let bound = self.shared.functions.borrow().get(function).cloned();
        self.shared.end.set(Instant::now() + LONGEST);
        match bound {
            None => Ok(()),
            Some(Bound::Line(line)) => {
                self.shared.run_line(&line);
                Ok(())
            }
            Some(Bound::Function(function)) => function.call(()),
            Some(Bound::Keys { function, is_remap }) => {
                let keys: Option<String> = function.call(())?;
                self.shared.press(&keys.unwrap_or_default(), is_remap);
                Ok(())
            }
        }
    }
}

/// Lua without files, programs and endless loops.
fn sandbox(shared: &Rc<Shared>) -> mlua::Result<Lua> {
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
    let over = shared.clone();
    // Lua's own would catch the end of an endless loop, and go on.
    let pcall =
        lua.create_function(
            move |lua, (function, values): (Function, MultiValue)| match function
                .call::<MultiValue>(values)
            {
                Ok(mut values) => {
                    values.push_front(Value::Boolean(true));
                    Ok(values)
                }
                Err(error) if Instant::now() > over.end.get() => Err(error),
                Err(error) => (false, describe(&error, "")).into_lua_multi(lua),
            },
        )?;
    globals.set("pcall", pcall)?;
    let shared = shared.clone();
    let triggers = HookTriggers::new().every_nth_instruction(10_000);
    lua.set_hook(triggers, move |_, place| {
        if Instant::now() > shared.end.get() {
            let line = place.current_line().unwrap_or(0);
            let file = place.source().short_src.unwrap_or_default().into_owned();
            let why = format!("{file}:{line}: It took too long");
            return Err(mlua::Error::runtime(why));
        }
        Ok(VmState::Continue)
    })?;
    Ok(lua)
}

/// The error in a line, with the place in the file.
fn describe(error: &mlua::Error, name: &str) -> String {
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
