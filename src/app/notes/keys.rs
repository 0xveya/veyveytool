//! Keys of one's own for Vim's: from `notes.lua`, if the build has Lua.
use super::*;
use std::time::Duration;
use veyveytool_vim::{Does, Keymap, MapMode, Mapping, Options};

/// Mappings that are there without a file.
const GIVEN: [(&str, &str); 2] = [
    ("<leader>ff", ":FindNote<CR>"),
    ("<leader>fg", ":GrepNotes<CR>"),
];

pub(in crate::app) struct NoteKeys {
    options: Options,
    keymap: Keymap,
    timeout: Duration,
    /// What's wrong in the file, if anything.
    #[cfg(feature = "lua")]
    pub(in crate::app) problem: Option<String>,
    #[cfg(feature = "lua")]
    file: lua::File,
}

impl NoteKeys {
    #[cfg(feature = "lua")]
    pub(super) fn new() -> Self {
        let mut keys = Self::without_file();
        keys.read();
        keys
    }

    #[cfg(not(feature = "lua"))]
    pub(super) fn new() -> Self {
        Self::without_file()
    }

    fn without_file() -> Self {
        let mut keymap = Keymap::default();
        keymap.leader = vec![Key::Char(' ')];
        for (from, to) in GIVEN {
            let (from, keys) = (keymap.keys(from), keymap.keys(to));
            keymap.set(Mapping {
                mode: MapMode::Normal,
                from,
                does: Does::Keys {
                    keys,
                    is_remap: false,
                },
            });
        }
        Self {
            options: Options::default(),
            keymap,
            timeout: Duration::from_secs(1),
            #[cfg(feature = "lua")]
            problem: None,
            #[cfg(feature = "lua")]
            file: lua::File::default(),
        }
    }

    pub(super) fn vim(&self) -> Vim {
        let mut vim = Vim::new(self.options);
        vim.keymap = self.keymap.clone();
        vim
    }
}

#[cfg(feature = "lua")]
mod lua {
    use super::*;
    use std::time::SystemTime;
    use veyveytool_core::config;
    use veyveytool_vim_lua::{Config, EXAMPLE};

    const NAME: &str = "notes.lua";

    #[derive(Default)]
    pub(super) struct File {
        config: Option<Config>,
        read: Option<SystemTime>,
    }

    impl NoteKeys {
        /// Reads the file. What comes before a mistake counts, as in Neovim, and
        /// one that can't be run at all leaves everything as it was.
        pub(super) fn read(&mut self) {
            self.file.read = config::modified(NAME);
            let source =
                config::dir().and_then(|dir| match std::fs::read_to_string(dir.join(NAME)) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
                    source => Ok(source?),
                });
            // What an older version of the file set is gone.
            let given = Self::without_file();
            let config = source
                .map_err(|error| format!("{NAME}: {error:#}"))
                .and_then(|source| Config::read(NAME, &source, given.vim()));
            match config {
                Ok(config) => {
                    self.options = config.options;
                    self.keymap = config.keymap.clone();
                    self.timeout = config.timeout;
                    let problems: Vec<_> = (config.error.iter())
                        .chain(&config.problems)
                        .map(String::as_str)
                        .collect();
                    self.problem = (!problems.is_empty()).then(|| problems.join(", "));
                    self.file.config = Some(config);
                }
                Err(problem) => self.problem = Some(problem),
            }
        }

        fn is_old(&self) -> bool {
            self.file.read != config::modified(NAME)
        }
    }

    impl Desktop {
        /// Takes over what was changed in the file.
        pub(in crate::app) fn read_note_keys(&mut self, cx: &mut Context<Self>) {
            if !self.notes.keys.is_old() {
                return;
            }
            self.notes.keys.read();
            let NoteEditors { keys, editors, .. } = &mut self.notes;
            for editor in editors.values_mut() {
                editor.vim.options = keys.options;
                editor.vim.keymap = keys.keymap.clone();
            }
            match self.notes.keys.problem.clone() {
                Some(problem) => self.set_status(problem, true),
                None => self.set_status(format!("Read {NAME}"), false),
            }
            cx.notify();
        }

        /// Opens the file, or a new one with examples.
        pub(in crate::app) fn edit_note_keys(&mut self, cx: &mut Context<Self>) {
            let path = config::dir().and_then(|dir| {
                let path = dir.join(NAME);
                if !path.exists() {
                    std::fs::create_dir_all(&dir)?;
                    std::fs::write(&path, EXAMPLE)?;
                }
                Ok(path)
            });
            match path {
                Ok(path) => cx.open_with_system(&path),
                Err(error) => self.set_status(format!("{NAME}: {error:#}"), true),
            }
        }

        /// Runs the function of a mapping.
        pub(in crate::app::notes) fn call_note_key(
            &mut self,
            state: &Entity<TextareaState>,
            function: usize,
            cx: &mut Context<Self>,
        ) -> Option<Outcome> {
            let NoteEditors { keys, editors, .. } = &mut self.notes;
            let editor = editors.get_mut(&state.entity_id())?;
            let config = keys.file.config.as_ref()?;
            let (text, cursor, shown) = {
                let state = state.read(cx);
                let shown = state.visible_row_range().unwrap_or(0..1);
                (state.value(), editor.cursor(state), shown)
            };
            let view = View {
                text: &text,
                cursor,
                shown,
            };
            Some(config.call(function, &mut editor.vim, &view, &mut SystemClipboard(cx)))
        }
    }
}

impl Desktop {
    /// Runs the keys so far when nothing else is typed for a moment.
    pub(super) fn wait_for_keys(
        &mut self,
        state: &Entity<TextareaState>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let timeout = self.notes.keys.timeout;
        let id = state.entity_id();
        let state = state.downgrade();
        let wait = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(timeout).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(state) = state.upgrade() else {
                    return;
                };
                let Some(editor) = this.notes.editors.get_mut(&state.entity_id()) else {
                    return;
                };
                let (text, cursor, shown) = {
                    let state = state.read(cx);
                    let shown = state.visible_row_range().unwrap_or(0..1);
                    (state.value(), editor.cursor(state), shown)
                };
                let view = View {
                    text: &text,
                    cursor,
                    shown,
                };
                let outcome = editor.vim.timeout(&view, &mut SystemClipboard(cx));
                this.show_outcome(&state, outcome, window, cx);
            });
        });
        if let Some(editor) = self.notes.editors.get_mut(&id) {
            editor.wait = Some(wait);
        }
    }

    /// A line after `:` that is the app's.
    pub(super) fn note_command(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        match name {
            "FindNote" => self.find_note(false, window, cx),
            "GrepNotes" => self.find_note(true, window, cx),
            "Palette" => self.action(Action::Palette(rest.trim().to_owned()), window, cx),
            _ => self.set_status(format!("There's no command :{name}"), true),
        }
    }
}
