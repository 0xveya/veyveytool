//! `init.lua`: settings that are on top of those in the files, and Vim's keys,
//! which can also be in a `notes.lua`.
mod acts;

use super::*;
use crate::settings::parts;
use std::{
    rc::Rc,
    time::{Duration, SystemTime},
};
use veyveytool_core::{appearance, config::Layer, custom, hits as core_hits};
use veyveytool_lua_config::{Ask, Runtime, Script};
use veyveytool_vim_lua::Config as VimConfig;

pub(crate) const NAME: &str = "init.lua";
pub(super) const NOTES: &str = "notes.lua";

/// In the order they're run.
const FILES: [&str; 2] = [NAME, NOTES];

/// How often to look whether a file was saved.
const LOOK: Duration = Duration::from_secs(1);

/// When the files were changed last.
type Times = [Option<SystemTime>; FILES.len()];

fn times() -> Times {
    FILES.map(config::modified)
}

/// The files, and what's wrong with them.
#[derive(Default)]
pub(super) struct Scripts {
    script: Option<Script>,
    read: Times,
    pub(super) problems: Vec<String>,
    /// The first one, until the notes take it.
    keys: Option<VimConfig>,
    seen: Option<acts::Seen>,
    /// Functions are told about something right now.
    is_telling: bool,
    /// The key is one that another one stands for.
    is_other_key: bool,
}

/// What the files came to. Without any, Lua isn't started.
#[derive(Default)]
struct Read {
    script: Option<Script>,
    keys: Option<VimConfig>,
    problems: Vec<String>,
    said: Vec<String>,
    /// One of them couldn't be run at all.
    failed: bool,
}

fn read() -> Read {
    let mut read = Read::default();
    let mut sources = Vec::new();
    for name in FILES {
        let source = config::dir().and_then(|dir| match std::fs::read_to_string(dir.join(name)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            source => Ok(Some(source?)),
        });
        match source {
            Ok(source) => sources.extend(source.map(|source| (name, source))),
            Err(error) => read.fail(format!("{name}: {error:#}")),
        }
    }
    if sources.is_empty() {
        return read;
    }
    let start = || {
        let lua = Rc::new(Runtime::new()?);
        let script = Script::new(lua.clone(), parts())?;
        let keys = VimConfig::new(lua, notes::keys::NoteKeys::given())?;
        Ok::<_, veyveytool_lua_config::Error>((script, keys))
    };
    let (script, mut keys) = match start() {
        Ok(started) => started,
        Err(error) => {
            read.fail(format!("Start Lua: {error}"));
            return read;
        }
    };
    for (name, source) in sources {
        match script.run(name, &source) {
            Ok(done) => {
                read.problems.extend(done.problems);
                read.said
                    .extend(done.asks.into_iter().filter_map(|ask| match ask {
                        Ask::Say(text) => Some(text),
                        Ask::Command(_) => None,
                    }));
            }
            Err(problem) => read.fail(problem),
        }
        keys.take();
        read.problems.append(&mut keys.problems);
    }
    read.script = Some(script);
    read.keys = Some(keys);
    read
}

impl Read {
    fn fail(&mut self, problem: String) {
        self.failed = true;
        self.problems.push(problem);
    }

    fn layer(&self) -> Layer {
        (self.script.as_ref()).map_or_else(Layer::default, Script::layer)
    }
}

/// What the files set, for commands that run without the app.
pub(crate) fn layer() -> Layer {
    let read = read();
    for problem in &read.problems {
        eprintln!("{problem}");
    }
    read.layer()
}

/// Reads the files and says what's wrong with them, for `config check`.
pub(crate) fn check() -> anyhow::Result<()> {
    let dir = config::dir()?;
    let Read {
        script,
        problems,
        said,
        ..
    } = read();
    said.iter().for_each(|text| println!("{text}"));
    anyhow::ensure!(problems.is_empty(), "{}", problems.join("\n"));
    anyhow::ensure!(script.is_some(), "There's no {}", dir.join(NAME).display());
    for path in FILES.map(|name| dir.join(name)) {
        if path.exists() {
            println!("{} is fine", path.display());
        }
    }
    Ok(())
}

/// The settings there are now as an `init.lua`.
pub(crate) fn export() -> anyhow::Result<String> {
    veyveytool_lua_config::export(&crate::settings::to_export(), false)
}

/// What lua-language-server needs to know.
pub(crate) fn types() -> String {
    veyveytool_lua_config::types(&parts())
}

/// The file, or a new one with everything in it switched off. An editor with
/// lua-language-server finds what it needs next to it.
fn file_to_edit() -> anyhow::Result<std::path::PathBuf> {
    const TYPES: &str = "types/veyveytool.lua";
    const EDITOR: &str = r#"{ "runtime.version": "Lua 5.4", "workspace.library": ["types"] }"#;
    let dir = config::dir()?;
    let path = dir.join(NAME);
    let types_path = dir.join(TYPES);
    std::fs::create_dir_all(types_path.parent().unwrap_or(&dir))?;
    std::fs::write(types_path, types())?;
    for (path, text) in [
        (dir.join(".luarc.json"), format!("{EDITOR}\n")),
        (
            path.clone(),
            veyveytool_lua_config::export(&crate::settings::to_export(), true)?,
        ),
    ] {
        if !path.exists() {
            std::fs::write(path, text)?;
        }
    }
    Ok(path)
}

impl Scripts {
    /// Before anything else reads settings.
    pub(super) fn start() -> Self {
        let times = times();
        let files = read();
        config::set_layer(files.layer());
        Self {
            script: files.script,
            read: times,
            problems: files.problems,
            keys: files.keys,
            ..Self::default()
        }
    }

    pub(super) fn take_keys(&mut self) -> Option<VimConfig> {
        self.keys.take()
    }

    /// What's wrong with one of the files.
    pub(super) fn problems_in(&self, name: &str) -> impl Iterator<Item = &String> {
        (self.problems.iter()).filter(move |problem| problem.starts_with(name))
    }
}

/// Takes over settings that are different in another layer than the one that's
/// given.
type Take = fn(&mut Desktop, &Layer, &mut Context<Desktop>) -> anyhow::Result<()>;

/// For every part of the settings, by its name.
const TAKES: &[(&str, Take)] = &[
    // Before one of them is chosen.
    ("themes", |this, _, cx| {
        this.ui.look.themes.read_written();
        colors::apply(this.ui.look.themes.current(), cx);
        Ok(())
    }),
    ("workspaces", |this, before, cx| {
        this.take_workspaces(before, cx);
        Ok(())
    }),
    ("appearance", |this, before, cx| {
        let theme = this.ui.look.themes.current().name.clone();
        let (theme, scale) = appearance::load_again(&theme, this.ui.scale, before)?;
        this.ui.look.themes.choose(&theme);
        colors::apply(this.ui.look.themes.current(), cx);
        this.ui.scale = scale;
        scale::apply(scale, cx);
        Ok(())
    }),
    ("sidebar", |this, before, _| {
        this.ui.pins = this.ui.pins.load_again(before)?;
        Ok(())
    }),
    ("home", |this, before, _| {
        let file = veyveytool_core::home::FILE;
        this.home.settings = config::load_again(file, &this.home.settings, before)?;
        Ok(())
    }),
    ("pages", |this, before, _| {
        let file = veyveytool_core::arrangement::FILE;
        this.panes.pages = config::load_again(file, &this.panes.pages, before)?;
        Ok(())
    }),
    ("looks", |this, before, _| {
        let file = veyveytool_core::looks::FILE;
        this.panes.looks = config::load_again(file, &this.panes.looks, before)?;
        this.ui.measure += 1;
        Ok(())
    }),
    ("keybinds", |this, _, _| {
        this.ui.bindings = Bindings::load()?;
        Ok(())
    }),
    ("global-hotkeys", |this, before, cx| {
        let file = veyveytool_core::desktop_hotkeys::FILE;
        let hotkeys = config::load_again(file, &this.hotkeys.config, before)?;
        let is_same = hotkeys.entries == this.hotkeys.config.entries;
        this.hotkeys.config = hotkeys;
        this.set_capture(None, cx);
        this.restart_hotkey_listener(cx);
        if !is_same {
            this.update_handed_over_hotkeys(cx);
        }
        Ok(())
    }),
    ("notes", |this, before, cx| {
        let file = veyveytool_core::note_settings::FILE;
        this.notes.settings = config::load_again(file, &this.notes.settings, before)?;
        this.vim_changed(cx);
        Ok(())
    }),
    ("saves", |this, before, _| {
        let file = veyveytool_core::saves::Preferences::FILE;
        this.saves.preferences = config::load_again(file, &this.saves.preferences, before)?;
        Ok(())
    }),
    ("hits", |this, before, _| {
        let file = core_hits::Preferences::FILE;
        this.hits.preferences = config::load_again(file, &this.hits.preferences, before)?;
        Ok(())
    }),
    ("hits-look", |this, before, _| {
        let look = config::load_again(core_hits::LOOK, &this.hits.look, before)?;
        this.hits.look = look.checked();
        Ok(())
    }),
    ("overlay", |this, before, _| {
        let file = core_hits::Overlay::FILE;
        let settings = config::load_again(file, &this.hits.overlay.settings, before)?;
        this.hits.overlay.settings = settings;
        this.open_overlay();
        Ok(())
    }),
    #[cfg(feature = "overlay")]
    ("game-panel", |this, before, _| {
        this.game_panel.load_again(before)
    }),
    #[cfg(feature = "overlay")]
    ("panel", |this, before, cx| {
        let file = veyveytool_core::game_panel::FILE;
        this.game_panel.motion = config::load_again(file, &this.game_panel.motion, before)?;
        this.fill_panel(cx);
        Ok(())
    }),
    // Kept for builds that draw in games.
    #[cfg(not(feature = "overlay"))]
    ("game-panel", |_, _, _| Ok(())),
    // The service has these.
    ("startup-spawn", |_, _, _| Ok(())),
    ("darksouls1-practice", |_, _, _| Ok(())),
    #[cfg(feature = "launch")]
    ("launch", |_, _, _| Ok(())),
    // For the next start.
    ("unpack", |_, _, _| Ok(())),
    ("darksouls1-window", |_, _, _| Ok(())),
    #[cfg(feature = "inspector")]
    ("bosses", |this, before, _| {
        let kept = this.fights_kept(before);
        this.show_fights(config::layer().over("bosses", kept));
        Ok(())
    }),
    #[cfg(feature = "inspector")]
    ("installations", |this, before, cx| {
        this.read_installations_again(before, cx)
    }),
    #[cfg(feature = "viewer3d")]
    ("map3d", |this, before, _| {
        this.read_map3d_navigation_again(before)
    }),
    #[cfg(feature = "viewer3d")]
    ("viewer", |this, before, _| {
        this.read_viewer_settings_again(before)
    }),
];

impl Desktop {
    pub(super) fn edit_lua(&mut self, cx: &mut Context<Self>) {
        match file_to_edit() {
            Ok(path) => cx.open_with_system(&path),
            Err(error) => self.set_status(format!("{NAME}: {error:#}"), true),
        }
    }

    pub(super) fn copy_as_lua(&mut self, cx: &mut Context<Self>) {
        match export() {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.set_status(format!("Copied your settings as {NAME}"), false);
            }
            Err(error) => self.set_status(format!("{NAME}: {error:#}"), true),
        }
    }

    /// Looks after the files as long as the app is open.
    pub(super) fn follow_lua(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut read = None;
            loop {
                let look = cx.background_executor().spawn(async { times() });
                let times = look.await;
                if read.is_some_and(|read| read != times)
                    && this.update(cx, |this, cx| this.read_lua(cx)).is_err()
                {
                    break;
                }
                read = Some(times);
                if let Some(place) = config::take_changed() {
                    let said = format!("Until the next start, as {place} sets this");
                    let say = |this: &mut Self, cx: &mut Context<Self>| {
                        this.set_status(said, false);
                        cx.notify();
                    };
                    if this.update(cx, say).is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    /// Takes over what was changed in the files. If one can't be run at all,
    /// everything stays as it was.
    pub(super) fn read_lua(&mut self, cx: &mut Context<Self>) {
        let times = times();
        if self.lua.read == times {
            return;
        }
        let changed = FILES.iter().zip(times.iter().zip(&self.lua.read));
        let changed = changed.filter(|(_, (now, before))| now != before);
        let changed: Vec<_> = changed.map(|(name, _)| *name).collect();
        self.lua.read = times;
        let files = read();
        let layer = files.layer();
        self.lua.problems = files.problems;
        let said = files.said.join("; ");
        if !files.failed {
            self.lua.script = files.script;
            self.take_note_keys(files.keys);
            self.take_layer(layer, cx);
        }
        self.lua.problems.extend(self.unknown_theme());
        match self.lua.problems.as_slice() {
            [] if said.is_empty() => {
                self.set_status(format!("Read {}", changed.join(" and ")), false);
            }
            [] => self.set_status(said, false),
            problems => self.set_status(problems.join("; "), true),
        }
        self.tell_lua(cx);
        cx.notify();
    }

    fn take_layer(&mut self, layer: Layer, cx: &mut Context<Self>) {
        let before = config::layer();
        let changed = layer.changed(&before);
        config::set_layer(layer);
        for (name, take) in TAKES {
            if changed.iter().any(|part| part == name)
                && let Err(error) = take(self, &before, cx)
            {
                self.set_status(format!("{name}: {error:#}"), true);
            }
        }
    }

    fn take_workspaces(&mut self, before: &Layer, cx: &mut Context<Self>) {
        // They come with the stored ones otherwise.
        if !self.persistence.stores_loaded {
            return;
        }
        let store = &mut self.workspaces.store;
        custom::written::add(store, before);
        self.workspaces.notes.retain(|id, entry| {
            let text = store.get(*id).map(|workspace| workspace.notes.as_str());
            text == Some(entry.state.read(cx).value().as_ref())
        });
        self.save_now(saver::SaveTarget::Workspaces, cx);
    }

    /// That there's no theme with the name that was set, if that's so.
    pub(super) fn unknown_theme(&self) -> Option<String> {
        let layer = config::layer();
        let name = layer.part("appearance")?.get("appearance")?.as_str()?;
        if self.ui.look.themes.get(name).is_some() {
            return None;
        }
        let place = layer.place("appearance.appearance").unwrap_or(NAME);
        Some(format!("{place}: There's no theme {name:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{TAKES, parts};

    #[test]
    fn a_change_of_every_setting_is_taken_over() {
        for part in parts() {
            let is_taken = TAKES.iter().any(|(name, _)| *name == part.name());
            assert!(is_taken, "{} has no entry in TAKES", part.name());
        }
    }
}
