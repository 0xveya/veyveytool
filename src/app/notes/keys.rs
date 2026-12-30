//! Keys of one's own for Vim's: from `init.lua` and `notes.lua`, if the build
//! has Lua.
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
    /// The functions of mappings.
    #[cfg(feature = "lua")]
    config: Option<veyveytool_vim_lua::Config>,
}

impl Default for NoteKeys {
    fn default() -> Self {
        let given = Self::given();
        Self {
            options: given.options,
            keymap: given.keymap,
            timeout: Duration::from_secs(1),
            #[cfg(feature = "lua")]
            config: None,
        }
    }
}

impl NoteKeys {
    /// What a file starts from.
    pub(in crate::app) fn given() -> Vim {
        let mut vim = Vim::new(Options::default());
        let keymap = &mut vim.keymap;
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
        vim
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
    use crate::app::lua::NOTES as NAME;
    use veyveytool_core::config;
    use veyveytool_vim_lua::{Config, EXAMPLE};

    impl From<Config> for NoteKeys {
        fn from(config: Config) -> Self {
            Self {
                options: config.options,
                keymap: config.keymap.clone(),
                timeout: config.timeout,
                config: Some(config),
            }
        }
    }

    impl Desktop {
        /// Takes over the keys of a file that was changed.
        pub(in crate::app) fn take_note_keys(&mut self, config: Option<Config>) {
            self.notes.keys = config.map_or_else(NoteKeys::default, NoteKeys::from);
            let NoteEditors { keys, editors, .. } = &mut self.notes;
            for editor in editors.values_mut() {
                editor.vim.options = keys.options;
                editor.vim.keymap = keys.keymap.clone();
            }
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
            let config = keys.config.as_ref()?;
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
