//! `init.lua`: settings that are on top of those in the files.
use super::*;
use crate::settings::parts;
use std::time::{Duration, SystemTime};
use veyveytool_core::{appearance, config::Layer, custom, hits as core_hits};
use veyveytool_lua_config::Script;

pub(crate) const NAME: &str = "init.lua";

/// How often to look whether the file was saved.
const LOOK: Duration = Duration::from_secs(1);

/// The file, and what's wrong with it.
#[derive(Default)]
pub(super) struct Scripts {
    script: Option<Script>,
    /// When it was changed last.
    read: Option<SystemTime>,
    pub(super) problems: Vec<String>,
}

/// The file as it is now, without starting Lua if there's none.
fn read() -> Result<Option<Script>, String> {
    let source = config::dir().and_then(|dir| match std::fs::read_to_string(dir.join(NAME)) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        source => Ok(Some(source?)),
    });
    let source = source.map_err(|error| format!("{NAME}: {error:#}"))?;
    source
        .map(|source| Script::read(NAME, &source, parts()))
        .transpose()
}

/// What the file sets, for commands that run without the app.
pub(crate) fn layer() -> Layer {
    let script = read().unwrap_or_else(|problem| {
        eprintln!("{problem}");
        None
    });
    let Some(script) = script else {
        return Layer::default();
    };
    for problem in &script.problems {
        eprintln!("{problem}");
    }
    script.layer()
}

/// Reads the file and says what's wrong with it, for `config check`.
pub(crate) fn check() -> anyhow::Result<()> {
    let path = config::dir()?.join(NAME);
    let problems = match read() {
        Ok(None) => anyhow::bail!("There's no {}", path.display()),
        Ok(Some(script)) => script.problems,
        Err(problem) => vec![problem],
    };
    anyhow::ensure!(problems.is_empty(), "{}", problems.join("\n"));
    println!("{} is fine", path.display());
    Ok(())
}

impl Scripts {
    /// Before anything else reads settings.
    pub(super) fn start() -> Self {
        let mut scripts = Self {
            read: config::modified(NAME),
            ..Self::default()
        };
        match read() {
            Ok(script) => scripts.take(script),
            Err(problem) => scripts.problems = vec![problem],
        }
        config::set_layer(scripts.layer());
        scripts
    }

    fn take(&mut self, script: Option<Script>) {
        self.problems = (script.as_ref()).map_or_else(Vec::new, |script| script.problems.clone());
        self.script = script;
    }

    fn layer(&self) -> Layer {
        (self.script.as_ref()).map_or_else(Layer::default, Script::layer)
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
    ("keybinds", |this, _, _| {
        this.ui.bindings = Bindings::load()?;
        Ok(())
    }),
    ("global-hotkeys", |this, before, cx| {
        let file = veyveytool_core::desktop_hotkeys::FILE;
        this.hotkeys.config = config::load_again(file, &this.hotkeys.config, before)?;
        this.set_capture(None, cx);
        this.restart_hotkey_listener(cx);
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
    // Kept for builds that draw in games.
    #[cfg(not(feature = "overlay"))]
    ("game-panel", |_, _, _| Ok(())),
    // The service has these.
    ("startup-spawn", |_, _, _| Ok(())),
    ("darksouls1-practice", |_, _, _| Ok(())),
    // For the next start.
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
    /// Looks after the file as long as the app is open.
    pub(super) fn follow_lua(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut read = None;
            loop {
                let look = cx
                    .background_executor()
                    .spawn(async { config::modified(NAME) });
                let modified = look.await;
                if read.is_some_and(|read| read != modified)
                    && this.update(cx, |this, cx| this.read_lua(cx)).is_err()
                {
                    break;
                }
                read = Some(modified);
                cx.background_executor().timer(LOOK).await;
            }
        })
        .detach();
    }

    /// Takes over what was changed in the file. One that can't be run at all
    /// leaves everything as it was.
    pub(super) fn read_lua(&mut self, cx: &mut Context<Self>) {
        let modified = config::modified(NAME);
        if self.lua.read == modified {
            return;
        }
        self.lua.read = modified;
        match read() {
            Ok(script) => {
                self.lua.take(script);
                self.take_layer(self.lua.layer(), cx);
            }
            Err(problem) => self.lua.problems = vec![problem],
        }
        self.lua.problems.extend(self.unknown_theme());
        match self.lua.problems.as_slice() {
            [] => self.set_status(format!("Read {NAME}"), false),
            problems => self.set_status(problems.join("; "), true),
        }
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
