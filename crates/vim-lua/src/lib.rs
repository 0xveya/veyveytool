#![doc = include_str!("../README.md")]
mod api;

use api::{Bound, Shared};
use std::{rc::Rc, time::Duration};
use veyveytool_lua::{Runtime, describe, mlua};
use veyveytool_vim::{Clipboard, Keymap, Options, Outcome, View, Vim};

/// A file to start from, with everything in it switched off.
pub const EXAMPLE: &str = include_str!("notes.lua");

/// What files of settings came to.
pub struct Config {
    pub options: Options,
    pub keymap: Keymap,
    /// How long to wait for the rest of a mapping.
    pub timeout: Duration,
    /// What a file said that means nothing here.
    pub problems: Vec<String>,
    /// Where it stopped. What came before that counts.
    pub error: Option<String>,
    shared: Rc<Shared>,
    // Its functions are in it.
    lua: Rc<Runtime>,
}

impl Config {
    /// Adds `vim` for files that are run after this. Until then there are the
    /// options and mappings of the given one.
    pub fn new(lua: Rc<Runtime>, vim: Vim) -> mlua::Result<Self> {
        let shared = Rc::new(Shared::new(vim));
        api::add(lua.lua(), &shared)?;
        let mut config = Self {
            options: Options::default(),
            keymap: Keymap::default(),
            timeout: Duration::default(),
            problems: Vec::new(),
            error: None,
            shared,
            lua,
        };
        config.take();
        Ok(config)
    }

    /// Runs a file. Without it there are the options and mappings of `vim`.
    /// It fails only if nothing of the file could be run.
    pub fn read(name: &str, source: &str, vim: Vim) -> Result<Self, String> {
        let run = || {
            let lua = Rc::new(Runtime::new()?);
            let mut config = Self::new(lua.clone(), vim)?;
            let error = lua.call::<()>(&lua.load(name, source)?, ()).err();
            config.error = error.map(|error| describe(&error, name));
            config.take();
            Ok(config)
        };
        run().map_err(|error| describe(&error, name))
    }

    /// Takes over what a file set that was run.
    pub fn take(&mut self) {
        {
            let vim = self.shared.vim.borrow();
            self.options = vim.options;
            self.keymap = vim.keymap.clone();
        }
        self.timeout = self.shared.timeout.get();
        self.problems = self.shared.problems.take();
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
