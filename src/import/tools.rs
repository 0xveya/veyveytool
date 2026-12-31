//! Hotkeys, options, values over the game, loadouts, sets of graces and positions of other practice
//! tools.
use super::{Folders, Imported, Offer, counted};
use anyhow::{Context as _, Result};
use std::collections::BTreeMap;
use veyveytool_core::game::{Command, Game};
use veyveytool_core::{
    action::{prepare, template_value},
    catalog::attach_options,
    connection::read_value,
    custom::GAMES,
    desktop_hotkeys::{Hotkey, Hotkeys, combination, display_name},
    ds1_practice,
    game_hud::{Huds, Value},
    hotkey::SHORTCUTS,
    library::presets::{self, Presets, Shelf},
    own,
    route::game_id,
};
pub use veyveytool_practice_tools::Found;
use veyveytool_practice_tools::{self as practice_tools, Binding, Key, Kind, Places, Start};

/// What an import changes.
#[derive(Clone, Default)]
pub struct Here {
    pub hotkeys: Hotkeys,
    /// The keys of Dark Souls Remastered's own shortcuts, by name.
    pub shortcuts: BTreeMap<String, String>,
    /// What stays over each game.
    pub huds: Huds,
    /// The attach options with their values, by game and name.
    options: BTreeMap<(&'static str, String), String>,
    /// The presets of each game that got some.
    presets: BTreeMap<&'static str, Presets>,
}

/// An attach option that isn't set.
const OFF: &str = "Off";

fn options() -> impl Iterator<Item = ((&'static str, String), &'static Command)> {
    GAMES.into_iter().flat_map(|game| {
        let options = attach_options(game).iter();
        options.map(move |option| ((game_id(game), option.to_string()), option))
    })
}

impl Here {
    pub fn load() -> Result<Self> {
        let shortcuts = ds1_practice::Settings::load()?.hotkeys;
        Ok(Self::with(Hotkeys::load()?, shortcuts, Huds::load()?))
    }

    /// With the attach options, which are the same in the open app.
    pub fn with(hotkeys: Hotkeys, shortcuts: BTreeMap<String, String>, huds: Huds) -> Self {
        let value = |option| read_value(option).unwrap_or_else(|| OFF.into());
        Self {
            hotkeys,
            shortcuts,
            huds,
            options: options().map(|(name, at)| (name, value(at))).collect(),
            presets: BTreeMap::new(),
        }
    }

    fn save(&self) -> Result<()> {
        self.hotkeys.save()?;
        let mut practice = ds1_practice::Settings::load()?;
        if practice.hotkeys != self.shortcuts {
            practice.hotkeys.clone_from(&self.shortcuts);
            practice.save()?;
        }
        self.save_huds()?;
        self.save_presets()?;
        self.save_options()
    }

    /// Whether there was something to save.
    pub fn save_huds(&self) -> Result<bool> {
        let is_new = self.huds != Huds::load()?;
        if is_new {
            self.huds.save()?;
        }
        Ok(is_new)
    }

    /// The open app notices by itself.
    pub fn save_presets(&self) -> Result<()> {
        (self.presets.iter())
            .filter_map(|(id, presets)| Some((game(id)?, presets)))
            .try_for_each(|(game, presets)| presets::save(game, presets))
    }

    /// Sets what is another than it was.
    pub fn save_options(&self) -> Result<()> {
        for (name, option) in options() {
            let Some(value) = self.options.get(&name) else {
                continue;
            };
            if read_value(option).is_none_or(|now| now != *value) {
                prepare(option, Some(value.to_lowercase()))?()?;
            }
        }
        Ok(())
    }
}

/// Everything other practice tools left on this computer.
pub fn find(folders: &Folders) -> Vec<Found> {
    practice_tools::find(&Places {
        roaming: folders.settings.clone(),
        local: folders.local.clone(),
        likely: folders.likely.clone(),
    })
}

fn game(id: &str) -> Option<Game> {
    GAMES.into_iter().find(|game| game_id(*game) == id)
}

/// Something a hotkey can do here.
struct Deed {
    game: &'static str,
    command: &'static str,
    value: Option<&'static str>,
    /// Only a shortcut of Dark Souls Remastered can do it.
    is_shortcut: bool,
}

impl Deed {
    /// `None` if this version has no hotkeys for it.
    fn new(game_id: &'static str, binding: &Binding) -> Option<Self> {
        let game = game(game_id)?;
        let command = veyveytool_core::game::commands(game).get_command(binding.command);
        let is_own = own::get(binding.command).is_some_and(|own| own.is_for(game));
        let is_shortcut = command.is_none() && !is_own;
        let is_known = SHORTCUTS.iter().any(|(name, _)| *name == binding.command);
        if is_shortcut && !(game == Game::DarkSouls1 && is_known) {
            return None;
        }
        Some(Self {
            game: game_id,
            command: binding.command,
            value: (binding.value).or_else(|| template_value(command?)),
            is_shortcut,
        })
    }

    fn label(&self) -> String {
        if self.is_shortcut {
            return shortcut_label(self.command);
        }
        let name = display_name(self.command);
        match self.value {
            None | Some("toggle") => name,
            Some(value) => format!("{name} {value}"),
        }
    }

    fn is_done_by(&self, hotkey: &Hotkey) -> bool {
        let own = hotkey.argument();
        let own = own
            .as_deref()
            .or((self.value == Some("toggle")).then_some("toggle"));
        let number = |value: Option<&str>| value?.parse::<f32>().ok();
        let is_same =
            own == self.value || number(own).is_some_and(|own| number(self.value) == Some(own));
        hotkey.command == self.command && is_same
    }
}

fn shortcut_label(name: &str) -> String {
    let known = SHORTCUTS.iter().find(|(known, _)| *known == name);
    known.map_or(name, |(_, label)| *label).into()
}

/// The keys to try, the tool's own first. Those that type something need a
/// modifier here, because hotkeys work everywhere.
fn candidates(key: &Key) -> Vec<String> {
    let own = combination(&key.to_string()).ok().flatten();
    if let Some(own) = own {
        return vec![own];
    }
    let alt = Key {
        alt: true,
        ..key.clone()
    };
    let ctrl_alt = Key {
        ctrl: true,
        ..alt.clone()
    };
    ([alt, ctrl_alt].iter())
        .filter_map(|key| combination(&key.to_string()).ok().flatten())
        .filter(|combo| !is_reserved(combo))
        .collect()
}

/// The app's own keys, and the systems'.
fn is_reserved(combo: &str) -> bool {
    let Some(key) = combo.strip_prefix("Alt+") else {
        return combo == "Ctrl+Alt+Delete";
    };
    let key = key.strip_prefix("Shift+").unwrap_or(key);
    key == "Space" || key == "C" || key.parse::<u8>().is_ok()
}

/// What taking something over did, in words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub brings: Vec<String>,
    /// What stayed as it is, because something else is set.
    pub replaces: Vec<String>,
    pub left: Vec<String>,
    hotkeys: usize,
    options: usize,
    shown: usize,
    /// How many presets came along, by what they are called.
    presets: BTreeMap<&'static str, usize>,
    /// How many there are, with those that were here already.
    found_presets: BTreeMap<&'static str, usize>,
}

impl Taken {
    fn counts(&self) -> impl Iterator<Item = (usize, &'static str)> {
        let presets = self.presets.iter().map(|(name, count)| (*count, *name));
        let own = [
            (self.hotkeys, "hotkey"),
            (self.options, "option"),
            (self.shown, "value"),
        ];
        own.into_iter().chain(presets)
    }
}

/// `3 hotkeys, 1 option`, without what there is none of.
fn counts(counts: impl Iterator<Item = (usize, &'static str)>) -> Vec<String> {
    counts
        .filter(|(count, _)| *count > 0)
        .map(|(count, name)| counted(count, name))
        .collect()
}

impl Here {
    /// Takes over what isn't set here yet, and the rest if it may be replaced.
    pub fn take(&mut self, found: &Found, may_replace: bool) -> Taken {
        let mut taken = Taken {
            left: found.left.clone(),
            ..Taken::default()
        };
        // What the keys of this tool do, each only one thing.
        let mut claimed = BTreeMap::new();
        for binding in &found.bindings {
            self.take_key(found, binding, may_replace, &mut claimed, &mut taken);
        }
        for start in &found.starts {
            self.take_option(found.tool.game(), start, may_replace, &mut taken);
        }
        for name in &found.shown {
            self.take_shown(found.tool.game(), name, &mut taken);
        }
        for presets in &found.presets {
            if let Err(error) = self.take_presets(found.tool.game(), presets, &mut taken) {
                taken.left.push(format!("{error:#}"));
            }
        }
        taken
    }

    /// Shown beside those that are there already.
    fn take_shown(&mut self, id: &'static str, name: &str, taken: &mut Taken) {
        let (Some(game), Some(value)) = (game(id), Value::of_name(name)) else {
            return taken.left.push(format!("\"{name}\" over the game"));
        };
        if self.huds.of(game).values.contains(&value) {
            return;
        }
        self.huds.change(game, |hud| _ = hud.values.insert(value));
        taken.shown += 1;
        (taken.brings).push(format!("\"{}\" over the game", value.label()));
    }

    /// They never replace any here.
    fn take_presets(
        &mut self,
        id: &'static str,
        found: &practice_tools::Presets,
        taken: &mut Taken,
    ) -> Result<()> {
        let game = game(id).context("no such game")?;
        let kind = match found.kind {
            Kind::Loadouts => presets::Kind::Loadout,
            Kind::Graces => presets::Kind::Graces,
            Kind::Positions => presets::Kind::Positions,
        };
        let shelf = Shelf { game, kind };
        let mut here = match self.presets.get(id) {
            Some(here) => here.clone(),
            None => Presets::load(game)?,
        };
        let merged = here.merge(shelf, &found.text)?;
        let noun = shelf.noun();
        for (name, count) in &merged.added {
            let entries = match shelf.kind {
                presets::Kind::Positions => String::new(),
                _ => format!(", {}", counted(*count, shelf.entry())),
            };
            (taken.brings).push(format!("The {noun} \"{name}\"{entries}"));
        }
        taken.left.extend(merged.skipped);
        *taken.presets.entry(noun).or_default() += merged.added.len();
        *taken.found_presets.entry(noun).or_default() += merged.added.len() + merged.same;
        if !merged.added.is_empty() {
            self.presets.insert(id, here);
        }
        Ok(())
    }

    fn take_key(
        &mut self,
        found: &Found,
        binding: &Binding,
        may_replace: bool,
        claimed: &mut BTreeMap<String, String>,
        taken: &mut Taken,
    ) {
        let typed = binding.key.to_string();
        let Some(deed) = Deed::new(found.tool.game(), binding) else {
            let name = shortcut_label(binding.command);
            return taken.left.push(format!("{typed} for \"{name}\""));
        };
        let label = deed.label();
        let line = format!("{typed} for \"{label}\"");
        let candidates = candidates(&binding.key);
        let place = self.place(&deed);
        let shortcut = self.shortcuts.get(deed.command);
        let shortcut = shortcut.filter(|_| deed.game == game_id(Game::DarkSouls1));
        let own = match place {
            Some(at) => &self.hotkeys.entries[at].combo,
            None if deed.is_shortcut => shortcut.map_or("", String::as_str),
            None => "",
        };
        let is_set = |combo: &&String| *combo == own || Some(*combo) == shortcut;
        if let Some(own) = candidates.iter().find(is_set) {
            claimed.entry(own.clone()).or_insert(label);
            return;
        }
        if claimed.contains_key(own) {
            return taken.left.push(format!("{line}, which has {own}"));
        }
        let is_free = |combo: &&String| {
            !claimed.contains_key(*combo)
                && self.holders(combo, &deed).is_empty()
                && self.shortcut(combo).is_none()
        };
        // One that had to change shouldn't push away anything.
        let is_typed = combination(&typed).is_ok();
        let combo = match candidates.iter().find(is_free) {
            Some(combo) => combo.clone(),
            None if is_typed => candidates[0].clone(),
            None => return taken.left.push(line),
        };
        let other = claimed.get(&combo).map(String::as_str);
        if let Some(other) = other.or_else(|| self.shortcut(&combo)) {
            let line = format!("{line}, it's for \"{other}\" already");
            return taken.left.push(line);
        }

        let holders = self.holders(&combo, &deed);
        let own = (!own.is_empty()).then(|| format!("{own} for \"{label}\""));
        let held = holders.iter().map(|at| {
            let label = self.hotkeys.entries[*at].label();
            format!("{combo} for \"{label}\"")
        });
        let replaces: Vec<_> = own.into_iter().chain(held).collect();
        if !replaces.is_empty() && !may_replace {
            return taken.replaces.extend(replaces);
        }
        for at in holders {
            self.hotkeys.entries[at].combo.clear();
        }
        let was = match is_typed {
            true => String::new(),
            false => format!(", was {typed}"),
        };
        taken.brings.push(format!("{combo} for \"{label}\"{was}"));
        taken.hotkeys += 1;
        claimed.insert(combo.clone(), label);
        if deed.is_shortcut {
            self.shortcuts.insert(deed.command.into(), combo);
            return;
        }
        let at = place.unwrap_or_else(|| self.add(&deed, &combo));
        self.hotkeys.entries[at].combo = combo;
    }

    /// The hotkey that does this in its game.
    fn place(&self, deed: &Deed) -> Option<usize> {
        let is_for = |hotkey: &Hotkey| hotkey.targets().iter().any(|game| game == deed.game);
        let mut entries = self.hotkeys.entries.iter();
        entries.position(|hotkey| deed.is_done_by(hotkey) && is_for(hotkey))
    }

    /// What else has this key. The same in another game is nothing else: both
    /// can have it.
    fn holders(&self, combo: &str, deed: &Deed) -> Vec<usize> {
        let entries = self.hotkeys.entries.iter().enumerate();
        entries
            .filter(|(_, hotkey)| hotkey.combo == combo && !deed.is_done_by(hotkey))
            .map(|(at, _)| at)
            .collect()
    }

    /// What the shortcut with this key does.
    fn shortcut(&self, combo: &str) -> Option<&'static str> {
        let mut known = SHORTCUTS.iter();
        let (_, label) =
            known.find(|(name, _)| self.shortcuts.get(*name).is_some_and(|own| own == combo))?;
        Some(label)
    }

    /// Makes a hotkey for this game, or has the one other games have for it
    /// run here too.
    fn add(&mut self, deed: &Deed, combo: &str) -> usize {
        let mut entries = self.hotkeys.entries.iter();
        let same = entries.position(|hotkey| hotkey.combo == combo && deed.is_done_by(hotkey));
        if let Some(at) = same {
            let hotkey = &mut self.hotkeys.entries[at];
            hotkey.games = hotkey.targets();
            hotkey.games.push(deed.game.into());
            return at;
        }
        self.hotkeys.entries.push(Hotkey {
            game: deed.game.into(),
            games: vec![deed.game.into()],
            command: deed.command.into(),
            value: deed.value.map(ToOwned::to_owned),
            combo: String::new(),
            pad: String::new(),
        });
        self.hotkeys.entries.len() - 1
    }

    fn take_option(
        &mut self,
        game: &'static str,
        start: &Start,
        may_replace: bool,
        taken: &mut Taken,
    ) {
        let is_switch = start.value == "on";
        let (value, with) = match is_switch {
            true => ("On".to_owned(), String::new()),
            false => (start.value.clone(), format!(" {}", start.value)),
        };
        let line = |with: &str| format!("\"{}\"{with} when attaching", start.option);
        let name = (game, start.option.to_owned());
        let Some(own) = self.options.get_mut(&name) else {
            return taken.left.push(line(&with));
        };
        if *own == value {
            return;
        }
        if own != OFF && !may_replace {
            return taken.replaces.push(line(&format!(" {own}")));
        }
        *own = value;
        taken.options += 1;
        taken.brings.push(line(&with));
    }
}

/// `here` is as it is before.
pub fn offer(found: &Found, mut here: Here) -> Offer {
    let taken = here.take(found, false);
    let game = game(found.tool.game()).map(|game| game.to_string());
    let mut detail = vec![game.unwrap_or_default().to_owned()];
    let own = [
        (found.bindings.len(), "hotkey"),
        (found.starts.len(), "option"),
        (found.shown.len(), "value"),
    ];
    let presets = taken
        .found_presets
        .iter()
        .map(|(name, count)| (*count, *name));
    detail.extend(counts(own.into_iter().chain(presets)));
    if taken.brings.is_empty() && taken.replaces.is_empty() {
        detail.push("all here already".into());
    }
    Offer {
        id: format!("{}:{}", found.tool.id(), found.at.display()),
        title: found.tool.name().into(),
        detail: detail.join(", "),
        brings: taken.brings,
        replaces: taken.replaces,
        left: taken.left,
        is_guess: false,
    }
}

/// Takes all of it over, and says so. It still has to be saved.
pub fn take(here: &mut Here, found: &Found, may_replace: bool, imported: &mut Imported) {
    let taken = here.take(found, may_replace);
    let parts = counts(taken.counts());
    let name = found.tool.name();
    let mut message = match parts.is_empty() {
        true if taken.replaces.is_empty() => format!("{name}: everything was here already"),
        true => format!("{name}: imported nothing"),
        false => format!("{name}: imported {}", parts.join(", ")),
    };
    if !taken.replaces.is_empty() {
        message.push_str(&format!(", kept {} set already", taken.replaces.len()));
    }
    imported.messages.push(message);
}

/// Takes all of it over while the app isn't open.
pub fn import(found: &[(Found, bool)], imported: &mut Imported) -> Result<()> {
    let mut here = Here::load()?;
    for (found, may_replace) in found {
        take(&mut here, found, *may_replace, imported);
    }
    here.save()
}

#[cfg(test)]
mod tests;
