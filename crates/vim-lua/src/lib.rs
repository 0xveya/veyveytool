#![doc = include_str!("../README.md")]
mod api;

use api::{Bound, Shared};
use std::{rc::Rc, time::Duration};
use veyveytool_lua::{Runtime, describe, mlua};
use veyveytool_vim::{Clipboard, Keymap, Options, Outcome, View, Vim};

/// A file to start from, with everything in it switched off.
pub const EXAMPLE: &str = include_str!("notes.lua");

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
    lua: Runtime,
}

impl Config {
    /// Runs a file. Without it there are the options and mappings of `vim`.
    /// It fails only if nothing of the file could be run.
    pub fn read(name: &str, source: &str, vim: Vim) -> Result<Self, String> {
        let shared = Rc::new(Shared::new(vim));
        let run = || {
            let lua = Runtime::new()?;
            api::add(lua.lua(), &shared)?;
            let file = lua.load(name, source)?;
            let result = lua.call::<()>(&file, ());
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
            lua,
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
        match bound {
            None => Ok(()),
            Some(Bound::Line(line)) => {
                self.shared.run_line(&line);
                Ok(())
            }
            Some(Bound::Function(function)) => self.lua.call(&function, ()),
            Some(Bound::Keys { function, is_remap }) => {
                let keys: Option<String> = self.lua.call(&function, ())?;
                self.shared.press(&keys.unwrap_or_default(), is_remap);
                Ok(())
            }
        }
    }
}
