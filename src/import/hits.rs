//! Runs, hits, hotkeys and overlays from other hit counters.
use super::{Folders, Imported, Offer, counted};
use anyhow::Result;
use std::collections::BTreeMap;
use veyveytool_core::{
    custom::GAMES,
    desktop_hotkeys::{Hotkey, Hotkeys, games_with},
    hits as core,
    route::game_id,
};
use veyveytool_hits::{
    Attempt, Best, Mark, Tally,
    import::{self, Action, Feed, Found, Key, Places, Set, Tool},
};
use veyveytool_hotkeys::matcher::{ALT, CTRL, SHIFT, combo_from_vk};
use veyveytool_runs::{Run, Runs};
use veyveytool_stream::Library;

/// What an import changes.
pub struct Here {
    pub runs: Runs,
    pub tallies: BTreeMap<String, Tally>,
    pub kept: core::Kept,
    pub hotkeys: Hotkeys,
    pub preferences: core::Preferences,
    pub overlay: core::Overlay,
    pub sending: core::Sending,
    pub library: Library,
}

impl Here {
    pub fn load() -> Result<Self> {
        Ok(Self {
            runs: veyveytool_core::saves::load_runs()?,
            tallies: core::load_tallies()?,
            kept: veyveytool_storage::session()?
                .load("hits")?
                .unwrap_or_default(),
            hotkeys: Hotkeys::load()?,
            preferences: core::Preferences::load()?,
            overlay: core::Overlay::load()?,
            sending: core::Sending::load()?,
            library: library()?,
        })
    }

    fn save(self) -> Result<()> {
        veyveytool_core::saves::save_runs(&self.runs)?;
        core::save_tallies(self.tallies)?;
        veyveytool_storage::session()?.set("hits", &self.kept)?;
        self.hotkeys.save()?;
        self.preferences.save()?;
        self.sending.save()?;
        self.overlay.save()
    }
}

/// The overlay's designs.
pub fn library() -> Result<Library> {
    Ok(Library::new(
        veyveytool_storage::data_dir()?.join("overlay"),
    ))
}

/// Everything other hit counters left on this computer.
pub fn find(folders: &Folders) -> Vec<Found> {
    let places = Places {
        settings: folders.settings.clone(),
        likely: folders.likely.clone(),
    };
    // One that can't be read is no reason to hide the others.
    (import::find(&places).into_iter())
        .filter_map(Result::ok)
        .collect()
}

fn is_ours(id: &str) -> bool {
    GAMES.into_iter().any(|game| game_id(game) == id)
}

/// The runs worth bringing: HitCounterManager and AutoHitCounter come with
/// many that someone may never have played.
pub fn wanted(found: &Found) -> Vec<usize> {
    let is = |is_wanted: fn(&Set) -> bool| -> Vec<_> {
        let sets = found.sets.iter().enumerate();
        sets.filter(|(_, set)| is_wanted(set))
            .map(|(at, _)| at)
            .collect()
    };
    match is(|set| !set.is_shipped) {
        none if none.is_empty() => is(|set| is_ours(&set.run.game)),
        mut own => {
            if let Some(at) = found.current
                && !own.contains(&at)
            {
                own.push(at);
            }
            own
        }
    }
}

/// What a tool has, in a few words.
pub fn detail(found: &Found) -> String {
    let mut parts = vec![counted(wanted(found).len(), "run")];
    let keys = found.keys.iter().filter_map(combo).count();
    if keys > 0 {
        parts.push(counted(keys, "hotkey"));
    }
    if !found.designs.is_empty() {
        parts.push(counted(found.designs.len(), "overlay"));
    }
    if found.options != import::Options::default() || sending(found).is_some() {
        parts.push("settings".into());
    }
    parts.join(", ")
}

pub fn offer(found: &Found) -> Offer {
    let wanted = wanted(found);
    let mut left = left(found);
    let unused = found.sets.len() - wanted.len();
    if unused > 0 {
        left.push(format!(
            "{} it came with that {} never played",
            counted(unused, "run"),
            if unused == 1 { "was" } else { "were" }
        ));
    }
    for key in found.keys.iter().filter(|key| combo(key).is_none()) {
        left.push(format!("Unsupported shortcut for {}", form(key.action).1));
    }
    let runs = wanted.iter().map(|at| {
        let Set { run, tally, .. } = &found.sets[*at];
        let mut line = format!("{}, {}", run.name, counted(run.splits.len(), "split"));
        if tally.attempts > 0 {
            line.push_str(&format!(
                ", {}",
                counted(tally.attempts as usize, "attempt")
            ));
        }
        line
    });
    let keys = (found.keys.iter())
        .filter_map(|key| Some(format!("{} for \"{}\"", combo(key)?, form(key.action).1)));
    let designs = (found.designs.iter()).map(|design| format!("The overlay {}", design.name));
    let options =
        options(found).map(|(name, on)| format!("{name} {}", if on { "on" } else { "off" }));
    let sending = sending(found);
    let sending = sending.map(|to| format!("Sending each hit to {}", to.address));
    let place = found.at.display().to_string();
    Offer {
        id: format!("{}:{place}", found.tool.id()),
        title: found.tool.name().into(),
        detail: detail(found),
        brings: (runs.chain(keys).chain(designs))
            .chain(options)
            .chain(sending)
            .collect(),
        replaces: Vec::new(),
        left,
        is_guess: false,
    }
}

/// What of an offer is here already, set in another way.
pub fn replaces(found: &Found, here: &Here) -> Vec<String> {
    let runs = wanted(found).into_iter().filter_map(|at| {
        let set = &found.sets[at];
        let run = here.same(found.tool, &set.run)?;
        let tally = here.tallies.get(&run.key)?;
        (!tally.is_unused(run) && *tally != moved(set, run))
            .then(|| format!("The hits of {}", run.name))
    });
    let keys = found.keys.iter().filter_map(|key| {
        let (value, name) = form(key.action);
        let set = here.key(value).map(|at| &here.hotkeys.entries[at])?;
        (!set.combo.is_empty() && Some(&set.combo) != combo(key).as_ref())
            .then(|| format!("{} for \"{name}\"", set.combo))
    });
    let settings = here.settings(found, true) != here.settings(found, false);
    let to = here.sending(found, true);
    let sent = match &here.sending {
        _ if to == here.sending(found, false) => None,
        own if own.address != to.address && !own.address.is_empty() => {
            Some(format!("Sending each hit to {}", own.address))
        }
        own => Some(format!("Sending hits as {}", own.user)),
    };
    runs.chain(keys)
        .chain(settings.then(|| "Hit counter settings".into()))
        .chain(sent)
        .collect()
}

/// Where the hits went, if they can go there from here.
fn sending(found: &Found) -> Option<&import::Sending> {
    let address = |to: &&import::Sending| veyveytool_hit_post::check(&to.address).is_ok();
    found.sending.as_ref().filter(address)
}

/// Elsewhere the desktop runs the hotkeys, wherever the focus is, and keeps
/// their keys.
const HAS_KEY_RULES: bool = cfg!(windows);

fn options(found: &Found) -> impl Iterator<Item = (&'static str, bool)> {
    let options = &found.options;
    let rules = [
        ("Hotkeys only in the game", options.keys_only_in_game),
        ("Hotkeys reach the game", options.shares_keys),
    ];
    let rules = rules.into_iter().filter(|_| HAS_KEY_RULES);
    [
        ("Practice mode", options.practice),
        ("Reset on new game", options.new_game),
    ]
    .into_iter()
    .chain(rules)
    .filter_map(|(name, on)| Some((name, on?)))
}

/// What stays behind.
pub fn left(found: &Found) -> Vec<String> {
    let mut left = found.left.clone();
    if !HAS_KEY_RULES && found.options.keys_only_in_game == Some(true) {
        left.push("Hotkeys only in the game, as they belong to the desktop here".into());
    }
    if let Some(to) = &found.sending
        && sending(found).is_none()
    {
        left.push(format!(
            "Sending each hit to {}, which isn't a web address",
            to.address
        ));
    }
    left
}

fn combo(key: &Key) -> Option<String> {
    let held = [(key.ctrl, CTRL), (key.alt, ALT), (key.shift, SHIFT)];
    let mods = (held.into_iter())
        .filter(|(is_held, _)| *is_held)
        .fold(0, |mods, (_, key)| mods | key);
    veyveytool_hotkeys::combination(&combo_from_vk(key.vk, mods)?)
        .ok()
        .flatten()
}

/// Our own hotkey for something, with its name.
fn form(action: Action) -> (&'static str, &'static str) {
    let value = match action {
        Action::AddHit => "add",
        Action::RemoveHit => "remove",
        Action::AddWayHit => "add-on-the-way",
        Action::RemoveWayHit => "remove-on-the-way",
        Action::Next => "next",
        Action::Previous => "previous",
        Action::Reset => "reset",
        Action::SaveBest => "save-best",
        Action::Practice => "pause",
        Action::StartTimer => "start-timer",
        Action::PauseTimer => "pause-timer",
    };
    let known = veyveytool_hits::Quick::ALL.iter();
    known
        .copied()
        .find(|(form, _)| *form == value)
        .unwrap_or((value, value))
}

/// The counts of a run for one with the same splits.
fn moved(set: &Set, to: &Run) -> Tally {
    let keys: BTreeMap<&str, &str> = (set.run.splits.iter())
        .zip(&to.splits)
        .map(|(from, to)| (from.key.as_str(), to.key.as_str()))
        .collect();
    let key = |key: &String| {
        let key = keys.get(key.as_str());
        key.map_or_else(String::new, |key| (*key).to_owned())
    };
    let marks = |marks: &BTreeMap<String, Mark>| {
        (marks.iter())
            .map(|(split, mark)| (key(split), *mark))
            .collect()
    };
    let tally = &set.tally;
    Tally {
        attempts: tally.attempts,
        now: Attempt {
            marks: marks(&tally.now.marks),
            at: key(&tally.now.at),
            ahead: tally.now.ahead.iter().map(key).collect(),
            ..tally.now.clone()
        },
        best: tally.best.as_ref().map(|best| Best {
            marks: marks(&best.marks),
            time_ms: best.time_ms,
        }),
        gold: (tally.gold.iter())
            .map(|(split, ms)| (key(split), *ms))
            .collect(),
        farthest: key(&tally.farthest),
        past: Vec::new(),
    }
}

/// Names a run of a tool, so that it's the same one the next time.
fn source(tool: Tool, run: &Run) -> String {
    format!("{}|{}|{}", tool.id(), run.game, run.name)
}

fn names(run: &Run) -> impl PartialEq + use<'_> {
    (run.splits.iter())
        .map(|split| split.name.as_str())
        .collect::<Vec<_>>()
}

impl Here {
    /// The run that this one is here already.
    fn same(&self, tool: Tool, run: &Run) -> Option<&Run> {
        let imported = self.kept.imported.get(&source(tool, run));
        let by_key = imported.and_then(|key| self.runs.get(key));
        // A tool can have several with one name.
        let is_same = |own: &&Run| own.game == run.game && own.name == run.name;
        by_key
            .into_iter()
            .chain(self.runs.entries.iter().filter(is_same))
            .find(|own| names(own) == names(run))
    }

    /// The key of a run that was taken over.
    pub fn imported(&self, found: &Found, at: usize) -> Option<&str> {
        let source = source(found.tool, &found.sets[at].run);
        self.kept.imported.get(&source).map(String::as_str)
    }

    /// Where hits go after an import. Another address stays unless it may be
    /// replaced, and so does another name.
    fn sending(&self, found: &Found, replace: bool) -> core::Sending {
        let own = &self.sending;
        let Some(to) = sending(found) else {
            return own.clone();
        };
        let is_other = !own.address.is_empty() && own.address != to.address;
        if is_other && !replace {
            return own.clone();
        }
        let is_kept = !is_other && (to.user.is_empty() || (!replace && !own.user.is_empty()));
        core::Sending {
            address: to.address.clone(),
            user: if is_kept { &own.user } else { &to.user }.clone(),
        }
    }

    /// Whether hits go somewhere else now, or from someone else.
    fn take_sending(&mut self, found: &Found, replace: bool) -> bool {
        let to = self.sending(found, replace);
        let is_new = to != self.sending;
        self.sending = to;
        is_new
    }

    fn key(&self, form: &str) -> Option<usize> {
        (self.hotkeys.entries.iter())
            .position(|key| key.command == core::COMMAND && key.value.as_deref() == Some(form))
    }

    fn settings(&self, found: &Found, replace: bool) -> core::Preferences {
        let mut own = self.preferences;
        let defaults = core::Preferences::default();
        if let Some(on) = found.options.practice
            && (replace || own.paused == defaults.paused)
        {
            own.paused = on;
        }
        if let Some(on) = found.options.new_game
            && (replace || own.new_game == defaults.new_game)
        {
            own.new_game = on;
        }
        own
    }

    /// Takes over the runs with these indices and everything else. What is
    /// set here stays, unless it may be replaced.
    pub fn take(&mut self, found: &Found, runs: &[usize], replace: bool, imported: &mut Imported) {
        let tool = found.tool;
        let (mut added, mut kept) = (0, 0);
        let mut first = None;
        for &at in runs {
            let set = &found.sets[at];
            let own = self.same(tool, &set.run).cloned();
            let key = match own {
                Some(own) => {
                    let tally = moved(set, &own);
                    let has = self.tallies.get(&own.key);
                    let is_free = has.is_none_or(|has| has.is_unused(&own));
                    if replace || is_free {
                        added += usize::from(has != Some(&tally));
                        self.tallies.insert(own.key.clone(), tally);
                    } else {
                        kept += usize::from(has != Some(&tally));
                    }
                    own.key
                }
                None => {
                    let key = set.run.key.clone();
                    self.runs.entries.push(set.run.clone());
                    self.tallies.insert(key.clone(), set.tally.clone());
                    added += 1;
                    key
                }
            };
            self.kept
                .imported
                .insert(source(tool, &set.run), key.clone());
            // The one it was showing goes first.
            if first.is_none() || found.current == Some(at) {
                first = Some(key);
            }
        }
        if let Some(run) = first.as_ref().and_then(|key| self.runs.get(key)) {
            let games = match run.games() {
                games if games.is_empty() => GAMES.map(game_id).to_vec(),
                games => games,
            };
            let games: Vec<_> = games.into_iter().map(ToOwned::to_owned).collect();
            for game in games {
                let run = run.key.clone();
                self.kept.runs.entry(game).or_insert(run);
            }
        }
        let mut parts = Vec::new();
        if added > 0 {
            parts.push(counted(added, "run"));
        }
        let settings = self.settings(found, replace);
        if settings != self.preferences {
            self.preferences = settings;
            parts.push("settings".into());
        }
        if self.take_sending(found, replace) {
            parts.push(format!("sending to {}", self.sending.address));
        }
        if HAS_KEY_RULES {
            self.take_key_rules(found, replace);
        }
        let keys = self.take_keys(found, replace, &mut imported.messages);
        if keys > 0 {
            parts.push(counted(keys, "hotkey"));
        }
        let designs = self.take_designs(found, replace, &mut imported.errors);
        if designs > 0 {
            parts.push(counted(designs, "overlay"));
        }
        let name = tool.name();
        let mut message = match parts.is_empty() {
            true => format!("{name}: everything was here already"),
            false => format!("{name}: imported {}", parts.join(", ")),
        };
        if kept > 0 {
            message.push_str(&format!(", kept your own hits in {}", counted(kept, "run")));
        }
        imported.messages.push(message);
    }

    /// Before its keys, as the rules are for all and so only change for none.
    fn take_key_rules(&mut self, found: &Found, replace: bool) {
        let own = &mut self.hotkeys;
        if !replace && own.entries.iter().any(|key| !key.combo.is_empty()) {
            return;
        }
        let options = &found.options;
        own.only_in_game = options.keys_only_in_game.unwrap_or(own.only_in_game);
        own.share_keys = options.shares_keys.unwrap_or(own.share_keys);
    }

    fn take_keys(&mut self, found: &Found, replace: bool, messages: &mut Vec<String>) -> usize {
        let mut taken = 0;
        for key in &found.keys {
            let (value, name) = form(key.action);
            let Some(combo) = combo(key) else {
                messages.push(format!("Unsupported shortcut for {name}"));
                continue;
            };
            // Each key does one thing.
            let is_used = (self.hotkeys.entries.iter()).any(|own| own.combo == combo);
            if is_used {
                if self
                    .key(value)
                    .is_none_or(|at| self.hotkeys.entries[at].combo != combo)
                {
                    messages.push(format!("Skipped {name}, {combo} is in use"));
                }
                continue;
            }
            match self.key(value) {
                Some(at) => {
                    let own = &mut self.hotkeys.entries[at];
                    if own.combo.is_empty() || replace {
                        own.combo = combo;
                        taken += 1;
                    }
                }
                None => {
                    self.hotkeys.entries.push(Hotkey {
                        game: game_id(GAMES[0]).into(),
                        games: games_with(core::COMMAND),
                        command: core::COMMAND.into(),
                        value: Some(value.into()),
                        combo,
                        pad: String::new(),
                    });
                    taken += 1;
                }
            }
        }
        taken
    }

    fn take_designs(&mut self, found: &Found, replace: bool, errors: &mut Vec<String>) -> usize {
        let mut taken = 0;
        let here = self.library.list();
        for design in &found.designs {
            if design.feed == Feed::PeepoRun || design.page.as_os_str().is_empty() {
                match self.take_look(design, replace) {
                    Ok(is_new) => taken += usize::from(is_new),
                    Err(error) => errors.push(format!("{}: {error:#}", design.name)),
                }
                continue;
            }
            let feed = match design.feed {
                Feed::AutoHitCounter => veyveytool_stream::Feed::AutoHitCounter,
                Feed::HitCounterManager => veyveytool_stream::Feed::HitCounterManager,
                Feed::PeepoRun => continue,
            };
            let own = (here.iter()).find(|own| own.name == design.name.trim() && own.feed == feed);
            if let Some(own) = own
                && self.library.is_same(own, &design.folder, &design.page)
            {
                if replace && own.style != design.style {
                    let mut updated = own.clone();
                    updated.style.clone_from(&design.style);
                    match self.library.save(&updated) {
                        Ok(()) => taken += 1,
                        Err(error) => errors.push(format!("{}: {error:#}", design.name)),
                    }
                }
                continue;
            }
            let style = own
                .filter(|_| !replace)
                .map_or_else(|| design.style.clone(), |own| own.style.clone());
            let added = (self.library).add(&design.name, feed, &design.folder, &design.page, style);
            match added {
                Ok(design) => {
                    taken += 1;
                    if self.overlay.design.is_empty() {
                        self.overlay.design = design.id;
                    }
                }
                Err(error) => errors.push(format!("The overlay {}: {error:#}", design.name)),
            }
        }
        taken
    }

    /// Whether our own page didn't look like this yet.
    fn take_look(&mut self, source: &import::Design, replace: bool) -> Result<bool> {
        let theme = &source.style;
        let (id, style) = if source.feed == Feed::AutoHitCounter {
            ("autohitcounter", basic_style(theme))
        } else {
            let mut style = serde_json::json!({});
            for (from, to) in [("accent_color", "accent"), ("show_pb", "best")] {
                if !theme[from].is_null() {
                    style[to] = theme[from].clone();
                }
            }
            ("peeporun", style)
        };
        let mut design = self.library.get(id)?;
        let is_new = !design.style.is_object() || (replace && style != design.style);
        if is_new {
            design.style = style;
            self.library.save(&design)?;
        }
        if self.overlay.design.is_empty() {
            self.overlay.design = design.id;
        }
        Ok(is_new)
    }
}

/// Only the built-in page's options, never CSS from a third-party page.
fn basic_style(theme: &serde_json::Value) -> serde_json::Value {
    let mut style = serde_json::json!({});
    for (from, to) in [
        ("showAttempts", "attempts"),
        ("showDiff", "ahead"),
        ("showPb", "best"),
        ("showIgt", "time"),
        ("showTitle", "title"),
        ("showProgressBar", "bar"),
        ("showRunComplete", "finished"),
        ("fontFamily", "font"),
        ("fontSize", "size"),
        ("currentSplitBorderColor", "clean"),
        ("currentSplitHitBorderColor", "hit"),
        ("igtColor", "accent"),
    ] {
        if !theme[from].is_null() {
            style[to] = theme[from].clone();
        }
    }
    if let Some(alpha) = theme["backgroundOpacity"].as_f64() {
        style["plate"] = ((alpha.clamp(0., 1.) * 100.).round() as u32).into();
    }
    if let (Some(before), Some(after)) =
        (theme["prevSplits"].as_u64(), theme["nextSplits"].as_u64())
    {
        style["rows"] = before.saturating_add(after).saturating_add(1).into();
    }
    if let Some(mode) = theme["groupCollapseMode"].as_u64() {
        style["areas"] = if mode == 2 { "headings" } else { "fold" }.into();
    }
    style
}

/// Takes all of it over while the app isn't open.
pub fn import(found: &[(Found, bool)], imported: &mut Imported) -> Result<()> {
    let mut here = Here::load()?;
    for (found, may_replace) in found {
        here.take(found, &wanted(found), *may_replace, imported);
    }
    here.save()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn here(folder: &std::path::Path) -> Here {
        Here {
            runs: Runs::default(),
            tallies: BTreeMap::new(),
            kept: core::Kept::default(),
            hotkeys: Hotkeys::default(),
            preferences: core::Preferences::default(),
            overlay: core::Overlay::default(),
            sending: core::Sending::default(),
            library: Library::new(folder),
        }
    }

    fn found(folder: &std::path::Path) -> Found {
        let row = |title: &str, hits: u32| {
            format!("<ProfileRow><Title>{title}</Title><Hits>{hits}</Hits><PB>1</PB></ProfileRow>")
        };
        let profile = |name: &str, attempts: u32, rows: &str| {
            format!(
                "<Profile><Name>{name}</Name><Attempts>{attempts}</Attempts>\
                 <ActiveSplit>{}</ActiveSplit><Rows>{rows}</Rows></Profile>",
                attempts.min(1)
            )
        };
        let rows = [row("Gundyr", 2), row("Vordt", 0)].concat();
        let text = format!(
            "<SettingsRoot><ProfileSelected>Dark Souls 3 Any%</ProfileSelected>\
             <ShortcutHitEnable>true</ShortcutHitEnable>\
             <ShortcutHitKeyCode>{}</ShortcutHitKeyCode><Profiles><ProfileList>{}{}{}\
             </ProfileList></Profiles></SettingsRoot>",
            0x70 | 0x2_0000,
            profile("Dark Souls 3 Any%", 7, &rows),
            profile(
                "Crash Bandicoot 1 [EN]",
                0,
                &rows.replace("1</PB>", "0</PB>").replace('2', "0")
            ),
            profile(
                "Dark Souls 3 The Ringed City (All Bosses) [EN] EXAMPLE",
                42,
                &rows
            ),
        );
        let path = folder.join("HitCounterManagerSave.xml");
        std::fs::write(&path, text).unwrap();
        import::read(&path).unwrap()
    }

    #[test]
    fn played_runs_come_with_their_hits_once() {
        let folder = tempfile::tempdir().unwrap();
        let found = found(folder.path());
        let offer = offer(&found);
        assert_eq!(offer.detail, "1 run, 1 hotkey");
        assert_eq!(offer.brings.len(), 2, "{:?}", offer.brings);
        assert_eq!(offer.left, ["2 runs it came with that were never played"]);

        let mut here = here(folder.path());
        let mut done = Imported::default();
        here.take(&found, &wanted(&found), false, &mut done);
        assert_eq!(
            done.messages,
            ["HitCounterManager: imported 1 run, 1 hotkey"]
        );
        let run = here.runs.entries[0].clone();
        assert_eq!(here.kept.runs["dark-souls-3"], run.key);
        let tally = here.tallies[&run.key].clone();
        assert_eq!((tally.attempts, tally.position(&run)), (7, 1));
        assert_eq!((tally.hits(&run), tally.best_hits(&run)), (2, Some(2)));
        assert_eq!(here.hotkeys.entries[0].combo, "Ctrl+F1");

        // Read anew its splits have other keys.
        let again = import::read(folder.path()).unwrap();
        here.take(&again, &wanted(&again), false, &mut done);
        assert_eq!(here.runs.entries.len(), 1);
        assert!(done.messages[1].ends_with("everything was here already"));

        // Hits counted here since then stay, unless they may be replaced.
        here.tallies.get_mut(&run.key).unwrap().attempts = 9;
        assert_eq!(replaces(&again, &here), ["The hits of Dark Souls 3 Any%"]);
        here.take(&again, &wanted(&again), false, &mut done);
        assert_eq!(here.tallies[&run.key].attempts, 9);
        here.take(&again, &wanted(&again), true, &mut done);
        assert_eq!(here.tallies[&run.key], tally);
        assert!(done.errors.is_empty());
    }

    #[test]
    fn importing_again_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let mut found = found(folder.path());
        // The same name, but another run.
        let mut other = found.sets[0].clone();
        other.run = Run::with(
            other.run.name.clone(),
            vec![veyveytool_runs::Split::new("Dancer")],
        );
        other.run.game.clone_from(&found.sets[0].run.game);
        other.tally = Tally::default();
        found.sets.push(other);
        let page = |text: &str| std::fs::write(folder.path().join("mine.html"), text).unwrap();
        page("one");
        let design = |name: &str, feed, style| import::Design {
            name: name.into(),
            feed,
            folder: folder.path().into(),
            page: "mine.html".into(),
            style,
        };
        found.designs = vec![
            design("Mine", Feed::HitCounterManager, serde_json::json!({})),
            design(
                "peepoRun",
                Feed::PeepoRun,
                serde_json::json!({"accent_color": "#123456"}),
            ),
        ];

        let mut here = here(&folder.path().join("library"));
        let mut done = Imported::default();
        let runs = [0, 3];
        for _ in 0..3 {
            here.take(&found, &runs, false, &mut done);
        }
        let all = "HitCounterManager: imported 2 runs, 1 hotkey, 2 overlays";
        let none = "HitCounterManager: everything was here already";
        assert_eq!(done.messages, [all, none, none]);
        assert_eq!(here.runs.entries.len(), 2);

        // What was set for a page here outlives its next version.
        let mut own = here.library.get(&here.overlay.design).unwrap();
        own.style = serde_json::json!({"mine": 1});
        here.library.save(&own).unwrap();
        page("two");
        here.take(&found, &runs, false, &mut done);
        let new = here.library.get(&own.id).unwrap();
        assert_eq!((&new.style, new.version), (&own.style, own.version + 1));
        assert!(done.messages[3].ends_with("imported 1 overlay"));
        assert!(done.errors.is_empty(), "{:?}", done.errors);
    }

    #[test]
    fn counter_settings_and_shortcuts_without_the_original_page() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("AutoHitCounter");
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("settings.txt");
        std::fs::write(&path, "PracticeMode=True\nAutoResetOnNewGameStart=False\nOverlayWidth=300\nBackgroundOpacity=0.45\nShowPb=False\nHotkeyActionIds=TogglePracticeMode=F9;StartTimer=F5;PauseTimer=F6;Reset=A").unwrap();
        let found = import::read(&path).unwrap();
        let mut here = here(&folder);
        let mut done = Imported::default();
        here.take(&found, &[], false, &mut done);
        assert!(here.preferences.paused);
        assert!(!here.preferences.new_game);
        let design = here.library.get(&here.overlay.design).unwrap();
        assert_eq!(design.style, serde_json::json!({"best":false,"plate":45}));
        assert_eq!(here.hotkeys.entries.len(), 3);
        for (action, combo) in [
            ("pause", "F9"),
            ("start-timer", "F5"),
            ("pause-timer", "F6"),
        ] {
            assert_eq!(here.hotkeys.entries[here.key(action).unwrap()].combo, combo);
        }
        assert!(
            done.messages
                .iter()
                .any(|message| message.contains("Unsupported shortcut"))
        );
    }

    #[test]
    fn hits_go_where_they_went_unless_they_go_elsewhere() {
        let folder = tempfile::tempdir().unwrap();
        let mut found = found(folder.path());
        let mut here = here(folder.path());
        let to = |address: &str, user: &str| {
            Some(import::Sending {
                address: address.into(),
                user: user.into(),
            })
        };
        let (known, is_left) = (detail(&found), left(&found).len());
        found.sending = to("localhost:3000/hits", "me");
        assert!(!here.take_sending(&found, true));
        assert_eq!(detail(&found), known);
        assert_eq!(left(&found).len(), is_left + 1);
        assert!(left(&found)[is_left].contains("localhost:3000/hits"));
        found.sending = to("https://a.example/hits", "me");
        assert!(replaces(&found, &here).is_empty());
        assert_eq!(left(&found).len(), is_left);
        assert!(here.take_sending(&found, false));
        assert_eq!(here.sending.user, "me");
        assert!(!here.take_sending(&found, true));

        // The same address from someone else.
        found.sending = to("https://a.example/hits", "you");
        assert!(!here.take_sending(&found, false));
        assert_eq!(replaces(&found, &here), ["Sending hits as me"]);
        assert!(here.take_sending(&found, true));
        assert_eq!(here.sending.user, "you");
        found.sending = to("https://a.example/hits", "");
        assert!(replaces(&found, &here).is_empty());
        assert!(!here.take_sending(&found, true));
        here.sending.user.clear();
        found.sending = to("https://a.example/hits", "me");
        assert!(replaces(&found, &here).is_empty());
        assert!(here.take_sending(&found, false));

        found.sending = to("https://b.example", "me");
        assert!(!here.take_sending(&found, false));
        let replaced = "Sending each hit to https://a.example/hits";
        assert_eq!(replaces(&found, &here), [replaced]);
        assert!(here.take_sending(&found, true));
    }

    #[test]
    fn rules_for_hotkeys_only_come_when_there_are_none() {
        let folder = tempfile::tempdir().unwrap();
        let mut found = found(folder.path());
        found.options.keys_only_in_game = Some(true);
        found.options.shares_keys = Some(true);
        let mut here = here(folder.path());
        here.take_key_rules(&found, false);
        assert!(here.hotkeys.only_in_game && here.hotkeys.share_keys);

        here.hotkeys.only_in_game = false;
        here.take_keys(&found, false, &mut Vec::new());
        here.take_key_rules(&found, false);
        assert!(!here.hotkeys.only_in_game);
        here.take_key_rules(&found, true);
        assert!(here.hotkeys.only_in_game);
        assert_eq!(left(&found).is_empty(), HAS_KEY_RULES);
    }

    #[test]
    fn hotkeys_never_do_two_things() {
        let folder = tempfile::tempdir().unwrap();
        let found = found(folder.path());
        let mut here = here(folder.path());
        here.hotkeys.entries.push(Hotkey {
            game: game_id(GAMES[0]).into(),
            games: Vec::new(),
            command: "no-death".into(),
            value: None,
            combo: "Ctrl+F1".into(),
            pad: String::new(),
        });
        here.take(&found, &[0], true, &mut Imported::default());
        assert_eq!(here.hotkeys.entries.len(), 1);
    }
}
