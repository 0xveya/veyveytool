//! Hits on the player, new games and event flags of the attached game, for the
//! hit counter.
use crate::events::Events;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant},
};
use veyveytool_games::{Counts, Game, HitCounter, lifecycle};
use veyveytool_hits::{Look, Rules, Tally};

pub const COMMAND: &str = "hits";
/// Argument forms accepted by [`COMMAND`], for `command list`.
pub const ARGUMENT: &str = "add|remove|add-on-the-way|remove-on-the-way|next|previous|undo|reset|save-best|pause|timer|start-timer|pause-timer|next-run|previous-run|run NAME";

/// What is counted on its own, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct Preferences {
    /// Count hits the player takes.
    pub hits: bool,
    /// Go to the next split when the game sets a split's event flag.
    pub splits: bool,
    /// Start another attempt on a new game.
    pub new_game: bool,
    /// Hits this many milliseconds apart or less are one.
    pub apart_ms: u64,
    /// Nothing of the game counts for now, not its time either.
    pub paused: bool,
    /// Show what a hotkey did over the game.
    pub on_screen: bool,
    /// Show the split and its hits in the corner of the game.
    pub in_game: bool,
    /// Show the run of the game that is attached, not the one chosen last.
    pub follow_game: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        let rules = Rules::default();
        Self {
            hits: rules.hits,
            splits: rules.splits,
            new_game: rules.new_game,
            apart_ms: rules.apart_ms,
            paused: false,
            on_screen: false,
            in_game: false,
            follow_game: true,
        }
    }
}

impl Preferences {
    pub const FILE: &str = "hits.toml";

    pub fn load() -> Result<Self> {
        crate::config::load(Self::FILE)
    }

    pub fn save(&self) -> Result<()> {
        crate::config::save(Self::FILE, self)
    }

    pub fn rules(&self) -> Rules {
        Rules {
            hits: self.hits,
            splits: self.splits,
            new_game: self.new_game,
            apart_ms: self.apart_ms,
        }
    }
}

/// The page for streaming software.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, rename_all = "kebab-case")]
pub struct Overlay {
    pub local: bool,
    pub on: bool,
    /// The id of the chosen design, empty for the first one.
    pub design: String,
    /// Another port than the usual one, if that was taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

impl Overlay {
    pub const FILE: &str = "overlay.toml";

    pub fn load() -> Result<Self> {
        crate::config::load(Self::FILE)
    }

    pub fn save(&self) -> Result<()> {
        crate::config::save(Self::FILE, self)
    }
}

/// Where each hit is sent as it's counted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Sending {
    /// Nothing is sent without one.
    pub address: String,
    /// Who plays, as they call themselves there.
    pub user: String,
}

impl Sending {
    const FILE: &str = "hits-sending.toml";

    pub fn load() -> Result<Self> {
        crate::config::load(Self::FILE)
    }

    pub fn save(&self) -> Result<()> {
        crate::config::save(Self::FILE, self)
    }
}

/// How the Hits tab was left, kept for the next start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    /// The run whose hits are counted, by the game's id.
    pub runs: BTreeMap<String, String>,
    /// The runs that were open, the last one first.
    pub recent: Vec<String>,
    pub starred: BTreeSet<String>,
    /// Areas folded away, by the key of their first split.
    pub folded: BTreeSet<String>,
    /// The runs that came from other hit counters, by what they are there.
    pub imported: BTreeMap<String, String>,
}

pub const LOOK: &str = "hits-look.toml";

pub fn load_look() -> Result<Look> {
    Ok(crate::config::load::<Look>(LOOK)?.checked())
}

pub fn save_look(look: &Look) -> Result<()> {
    crate::config::save(LOOK, look)
}

#[derive(Serialize, Deserialize)]
struct Tallies {
    #[serde(default)]
    entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// The run's.
    key: String,
    #[serde(flatten)]
    tally: Tally,
}

/// What was counted, by the runs' keys.
pub fn load_tallies() -> Result<BTreeMap<String, Tally>> {
    let list: Tallies = veyveytool_storage::global()?.load_list(&veyveytool_storage::TALLIES)?;
    Ok((list.entries.into_iter())
        .map(|entry| (entry.key, entry.tally))
        .collect())
}

/// The time now in UTC, like `2026-12-25T13:00:00Z`.
pub fn timestamp() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Blocks on the database; call it off the UI thread.
pub fn save_tallies(tallies: BTreeMap<String, Tally>) -> Result<()> {
    let entries = (tallies.into_iter())
        .map(|(key, tally)| Entry { key, tally })
        .collect();
    let list = Tallies { entries };
    veyveytool_storage::global()?.save_list(&veyveytool_storage::TALLIES, &list)
}

/// How many flags a [`Feed`] holds: twice what a game's own list has, so that
/// whoever reads it misses none of one look.
const FLAGS: usize = 1024;
/// Some games put their own code back, which takes a jump out.
const KEEP: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(5);
/// An effect that drains health all the time is one hit per this long.
const DRAIN: Duration = Duration::from_secs(20);

/// How often to try to take the counter out of a game before it's let go of.
const STOP_TRIES: u32 = 10;
const STOP_WAIT: Duration = Duration::from_millis(30);

/// Whether hits are counted on their own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Counting {
    /// Nobody asked, or no game is attached.
    #[default]
    Off,
    On,
    /// It can't be done in this game or version, or the reason it didn't work.
    Failed(String),
}

/// What the game has counted. The counts go up only, and start anywhere.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Feed {
    /// Another one when a game was let go of. Nobody has asked for the next
    /// one yet.
    pub attachment: u64,
    /// Another one when the counts have started over.
    pub session: u64,
    pub counting: Counting,
    pub hits: u32,
    /// New games started.
    pub runs: u32,
    /// The character's play time in milliseconds, while one is loaded.
    pub play_time: Option<u32>,
    /// Event flags that were set, each with its number, newest last.
    pub flags: VecDeque<(u64, u32)>,
    /// Why flags can't be read, which splitting on its own needs.
    pub flags_failed: Option<String>,
}

#[derive(Default)]
pub(crate) struct Watch {
    /// For the game that's attached now, and no other.
    pub wanted: bool,
    pub feed: Feed,
    flags: u64,
    was_loaded: bool,
    kept: Option<Instant>,
    hits: Try,
    events: Try,
    drains: Drains,
}

/// Something that isn't tried again at once after it failed.
#[derive(Default)]
struct Try(Option<Instant>);

impl Try {
    /// `None` while it's too early.
    fn run<T>(&mut self, run: impl FnOnce() -> Result<T>) -> Option<Result<T, String>> {
        if self.0.is_some_and(|at| Instant::now() < at) {
            return None;
        }
        let result = run();
        self.0 = result.is_err().then(|| Instant::now() + RETRY);
        Some(result.map_err(|error| format!("{error:#}")))
    }
}

/// Turns the ticks of a draining effect into hits.
#[derive(Default)]
struct Drains {
    seen: Option<u32>,
    last: Option<Instant>,
    hits: u32,
}

impl Drains {
    fn hits(&mut self, ticks: u32, now: Instant) -> u32 {
        let before = self.seen.replace(ticks);
        let is_draining = before.is_some_and(|before| before != ticks);
        let is_over = self.last.is_none_or(|last| now - last >= DRAIN);
        if is_draining && is_over {
            self.last = Some(now);
            self.hits = self.hits.wrapping_add(1);
        }
        self.hits
    }
}

impl Watch {
    /// Looks at the attached game. Something that fails is in the feed and
    /// tried again later.
    pub fn poll(&mut self, game: Game, is_loaded: bool, events: Option<&mut Events>) {
        let lifecycle = lifecycle(game);
        self.feed.play_time = lifecycle
            .play_time
            .filter(|_| is_loaded)
            .and_then(|play_time| play_time().ok());
        if !self.wanted {
            // Tried again when something failed.
            let mut tried = std::mem::take(&mut self.hits);
            if let Some(Err(error)) = tried.run(|| self.stop(game, events)) {
                self.feed.counting = Counting::Failed(error);
            }
            self.hits = tried;
            return;
        }
        // Splits work without hits and the other way around.
        let mut tried = std::mem::take(&mut self.events);
        let flags = tried.run(|| {
            events.map_or(Ok(Vec::new()), |events| {
                events.watch(true).and_then(|()| events.flags())
            })
        });
        self.events = tried;
        match flags {
            Some(Ok(flags)) => {
                self.feed.flags_failed = None;
                self.add_flags(flags);
            }
            Some(Err(error)) => self.feed.flags_failed = Some(error),
            None => {}
        }
        let mut tried = std::mem::take(&mut self.hits);
        let hits = tried.run(|| self.count(lifecycle.hits, is_loaded));
        self.hits = tried;
        match hits {
            Some(Ok(())) => self.feed.counting = Counting::On,
            Some(Err(error)) => self.feed.counting = Counting::Failed(error),
            None => {}
        }
    }

    fn add_flags(&mut self, flags: Vec<u32>) {
        for flag in flags {
            self.flags += 1;
            self.feed.flags.push_back((self.flags, flag));
        }
        let old = self.feed.flags.len().saturating_sub(FLAGS);
        self.feed.flags.drain(..old);
    }

    fn count(&mut self, counter: Option<&HitCounter>, is_loaded: bool) -> Result<()> {
        let counter = counter
            .ok_or_else(|| anyhow::anyhow!("Hits can't be counted automatically in this game"))?;
        if !counter.is_installed() {
            counter.install()?;
            self.feed.session += 1;
            self.drains = Drains::default();
        }
        let now = Instant::now();
        if self.kept.is_none_or(|kept| now - kept >= KEEP) {
            counter.keep()?;
            self.kept = Some(now);
        }
        if self.was_loaded && !is_loaded {
            counter.left_world()?;
        }
        self.was_loaded = is_loaded;
        if let Some(Counts { hits, runs, drains }) = counter.read()? {
            self.feed.hits = hits.wrapping_add(self.drains.hits(drains, now));
            self.feed.runs = runs;
        }
        Ok(())
    }

    /// Takes everything out before the game is let go of, and tries hard to, as
    /// nobody does it later.
    pub fn let_go(&mut self, game: Game, mut events: Option<&mut Events>) -> Result<()> {
        let mut tries = 1;
        let out = loop {
            let out = self.stop(game, events.as_deref_mut());
            if out.is_ok() || tries == STOP_TRIES {
                break out;
            }
            tries += 1;
            std::thread::sleep(STOP_WAIT);
        };
        self.reset();
        out
    }

    /// Takes everything out of the game again. The error is also in the feed.
    pub fn stop(&mut self, game: Game, events: Option<&mut Events>) -> Result<()> {
        if self.feed.counting == Counting::Off {
            return Ok(());
        }
        let hits = lifecycle(game).hits.map_or(Ok(()), HitCounter::remove);
        let flags = events.map_or(Ok(()), |events| events.watch(false));
        let out = hits.and(flags);
        self.clear();
        if let Err(error) = &out {
            self.feed.counting = Counting::Failed(format!("{error:#}"));
        }
        out
    }

    /// The game is gone, or let go of.
    pub fn reset(&mut self) {
        self.wanted = false;
        self.feed.attachment += 1;
        self.clear();
    }

    fn clear(&mut self) {
        self.feed.counting = Counting::Off;
        self.feed.play_time = None;
        self.feed.flags_failed = None;
        self.kept = None;
        self.hits = Try::default();
        self.events = Try::default();
        self.was_loaded = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_game_is_only_counted_when_asked() {
        let mut watch = Watch {
            wanted: true,
            ..Watch::default()
        };
        let before = watch.feed.attachment;
        watch.let_go(Game::DarkSouls3, None).unwrap();
        assert!(!watch.wanted);
        assert_ne!(watch.feed.attachment, before);
    }

    #[test]
    fn no_flag_of_two_full_looks_is_lost() {
        let mut watch = Watch::default();
        watch.add_flags((0..512).collect());
        watch.add_flags((512..1024).collect());
        let flags = watch.feed.flags.iter().map(|(_, flag)| *flag);
        assert!(flags.eq(0..1024));
    }

    #[test]
    fn a_drain_is_one_hit_until_it_has_gone_on_for_long() {
        let mut drains = Drains::default();
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        // Ticks from before we looked aren't ours.
        assert_eq!(drains.hits(40, at(0)), 0);
        assert_eq!(drains.hits(41, at(1)), 1);
        assert_eq!(drains.hits(90, at(20)), 1);
        assert_eq!(drains.hits(91, at(21)), 2);
        assert_eq!(drains.hits(91, at(60)), 2);
        assert_eq!(drains.hits(92, at(61)), 3);
    }
}
