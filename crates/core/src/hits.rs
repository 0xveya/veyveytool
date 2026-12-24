//! Hits on the player, new games and event flags of the attached game, for the
//! hit counter.
use crate::events::Events;
use anyhow::Result;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use veyveytool_games::{Counts, Game, HitCounter, lifecycle};

/// How many flags a [`Feed`] holds. Whoever reads it is never this far behind.
const FLAGS: usize = 256;
/// Some games put their own code back, which takes a jump out.
const KEEP: Duration = Duration::from_secs(1);
const RETRY: Duration = Duration::from_secs(5);
/// An effect that drains health all the time is one hit per this long.
const DRAIN: Duration = Duration::from_secs(20);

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
                for flag in flags {
                    self.flags += 1;
                    self.feed.flags.push_back((self.flags, flag));
                }
                let old = self.feed.flags.len().saturating_sub(FLAGS);
                self.feed.flags.drain(..old);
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

    /// Takes everything out of the game again. The error is also in the feed.
    pub fn stop(&mut self, game: Game, events: Option<&mut Events>) -> Result<()> {
        if self.feed.counting == Counting::Off {
            return Ok(());
        }
        let hits = lifecycle(game).hits.map_or(Ok(()), HitCounter::remove);
        let flags = events.map_or(Ok(()), |events| events.watch(false));
        let out = hits.and(flags);
        self.reset();
        if let Err(error) = &out {
            self.feed.counting = Counting::Failed(format!("{error:#}"));
        }
        out
    }

    /// The game is gone.
    pub fn reset(&mut self) {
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
