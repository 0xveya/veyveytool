//! When an attempt begins and ends, and how it went.
//!
//! [`Watcher`] notes what happened while the game runs. [`judge`] works out the
//! result from those notes, so another rule gives another result for the same
//! attempt, however old it is.
use crate::{Ticks, contact::Contact};

const SECOND: Ticks = 10_000_000;
/// The game marks a boss as defeated a moment after the fight ends: 0.14 s for
/// Morgott. Until this has passed, the attempt isn't over.
const MARKED_WITHIN: Ticks = 3 * SECOND;
/// When the player goes away, the game stops the fight right before: 0.12 s when they
/// quit against Maliketh. After a kill nobody is that quick.
const LEAVING: Ticks = SECOND;

/// Someone who has or had a boss health bar on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bar {
    pub thing: u32,
    /// The text ID of the name on it, which can change between phases. `None`
    /// once the bar is gone.
    pub name: Option<i32>,
    pub hp: i32,
}

/// What one frame of the game says about the fight.
#[derive(Clone, Debug, Default)]
pub struct Moment {
    pub at: Ticks,
    /// The game says a boss fight is going on.
    pub fighting: bool,
    /// It was already going on when recording started.
    pub joined_late: bool,
    pub bars: Vec<Bar>,
    /// The player's health, `None` while there is no player.
    pub player_hp: Option<i32>,
    /// Says nothing when it is true from the first moment on, see [`played`].
    pub cutscene: bool,
    /// Whether the game has marked the boss as defeated, `None` while it isn't
    /// known who the boss is, or where to look.
    pub defeated: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The game says that a fight goes on. It does so again when that wasn't over after
    /// [`Mark::Ended`], because only a phase was.
    Began,
    /// The fight was going on already when recording started, so how long it
    /// took and what came before isn't known.
    JoinedLate,
    /// The game hasn't marked the boss as defeated before, so it will when it
    /// is.
    CanBeMarked,
    /// A bar appeared, or its name changed.
    Bar {
        thing: u32,
        name: i32,
    },
    /// A bar that had appeared went away or came back, whatever health it had left.
    BarShown {
        thing: u32,
        shown: bool,
    },
    /// The boss's health reached 0, or came back from it.
    Down {
        thing: u32,
        down: bool,
    },
    Cutscene {
        on: bool,
    },
    PlayerDied,
    /// The game says the fight is over, whoever won.
    Ended,
    /// The game marked the boss as defeated.
    Defeated,
    /// The player went away: quit, warped or died and is loading.
    PlayerLeft,
    /// Recording stopped before the fight was over.
    Interrupted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Noted {
    pub at: Ticks,
    pub mark: Mark,
}

/// Finds attempts in the frames of the game.
#[derive(Debug, Default)]
pub struct Watcher {
    attempt: Option<Ongoing>,
}

#[derive(Debug)]
struct Ongoing {
    can_be_marked: bool,
    /// Each boss seen so far.
    bosses: Vec<Seen>,
    cutscene: bool,
    /// Whether there was a moment without a cutscene.
    cutscene_seen_off: bool,
    player_died: bool,
    defeated: bool,
    ended: Option<Ticks>,
    /// From when on it is waited for the game to mark the boss, once it ended.
    waits_from: Ticks,
}

#[derive(Debug)]
struct Seen {
    thing: u32,
    /// The last name on its bar.
    name: i32,
    shown: bool,
    down: bool,
}

impl Watcher {
    /// Whether an attempt is going on, including the moment after the fight in
    /// which the game may still mark the boss as defeated.
    pub fn ongoing(&self) -> bool {
        self.attempt.is_some()
    }

    /// What this frame adds. An attempt starts with [`Mark::Began`] and is over
    /// once [`ongoing`](Self::ongoing) is false again.
    pub fn see(&mut self, moment: &Moment) -> Vec<Noted> {
        let mut marks = Vec::new();
        let mut note = |mark| {
            marks.push(Noted {
                at: moment.at,
                mark,
            });
        };
        if self.attempt.is_none() {
            if !moment.fighting || moment.player_hp.is_none() {
                return marks;
            }
            note(Mark::Began);
            if moment.joined_late {
                note(Mark::JoinedLate);
            }
            self.attempt = Some(Ongoing {
                can_be_marked: false,
                bosses: Vec::new(),
                cutscene: false,
                cutscene_seen_off: false,
                player_died: false,
                defeated: false,
                ended: None,
                waits_from: 0,
            });
        }
        let Some(now) = &mut self.attempt else {
            return marks;
        };
        let can_go_on = moment.player_hp.is_some() && !now.player_died;
        if now.ended.is_some() && moment.fighting && can_go_on {
            now.ended = None;
            note(Mark::Began);
        }
        if moment.defeated == Some(false) && !now.can_be_marked {
            now.can_be_marked = true;
            note(Mark::CanBeMarked);
        }
        if moment.cutscene != now.cutscene {
            now.cutscene = moment.cutscene;
            note(Mark::Cutscene {
                on: moment.cutscene,
            });
        }
        now.cutscene_seen_off |= !moment.cutscene;
        for bar in &moment.bars {
            let down = bar.hp <= 0;
            let Bar { thing, name, .. } = *bar;
            match now.bosses.iter_mut().find(|boss| boss.thing == thing) {
                Some(boss) => {
                    if let Some(name) = name.filter(|name| *name != boss.name) {
                        boss.name = name;
                        note(Mark::Bar { thing, name });
                    }
                    if boss.down != down {
                        boss.down = down;
                        note(Mark::Down { thing, down });
                    }
                }
                None => {
                    let Some(name) = name else { continue };
                    now.bosses.push(Seen {
                        thing,
                        name,
                        shown: true,
                        down,
                    });
                    note(Mark::Bar { thing, name });
                    if down {
                        note(Mark::Down { thing, down });
                    }
                }
            }
        }
        for boss in &mut now.bosses {
            let thing = boss.thing;
            let mut bars = moment.bars.iter();
            let shown = bars.any(|bar| bar.thing == thing && bar.name.is_some());
            if boss.shown != shown {
                boss.shown = shown;
                note(Mark::BarShown { thing, shown });
            }
        }
        if !now.player_died && moment.player_hp.is_some_and(|hp| hp <= 0) {
            now.player_died = true;
            note(Mark::PlayerDied);
        }
        if now.ended.is_none() && !moment.fighting {
            now.ended = Some(moment.at);
            now.waits_from = moment.at;
            note(Mark::Ended);
        }
        if now.can_be_marked && moment.defeated == Some(true) && !now.defeated {
            now.defeated = true;
            note(Mark::Defeated);
        }
        let left = moment.player_hp.is_none();
        if left && !now.defeated {
            note(Mark::PlayerLeft);
        }
        // The game can mark the boss while it still says that they fight.
        let marked = now.defeated && now.ended.is_some();
        if moment.cutscene && now.cutscene_seen_off {
            // Another phase can follow it.
            now.waits_from = moment.at;
        }
        let waited =
            now.ended.is_some() && moment.at.saturating_sub(now.waits_from) >= MARKED_WITHIN;
        if marked || left || waited {
            self.attempt = None;
        }
        marks
    }

    /// Ends an attempt that is going on, because recording stops.
    pub fn interrupt(&mut self, at: Ticks) -> Option<Noted> {
        self.attempt.take().map(|_| Noted {
            at,
            mark: Mark::Interrupted,
        })
    }
}

/// What fails an attempt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailsOn {
    Death,
    /// The first hit, or any death.
    Hit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// The contact with this place in the attempt's list.
    Contact(usize),
    /// A death that no contact explains, such as a fall.
    Death,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Killed,
    KilledAfterFailing,
    Failed,
    Abandoned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phase {
    /// Its place among all phases of the boss, of which a fight can leave some out.
    pub place: usize,
    pub began: Ticks,
    /// Without cutscenes.
    pub length: Ticks,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub killed: bool,
    /// When and why it failed. Practice never fails.
    pub failed: Option<(Ticks, Cause)>,
    /// From the boss's bar appearing to the last health reaching 0, without
    /// cutscenes. `None` without a kill, or when its start wasn't seen.
    pub kill_time: Option<Ticks>,
    /// When the last boss fell or the player died, else when it ended.
    pub over: Ticks,
}

impl Verdict {
    pub fn outcome(&self) -> Outcome {
        match (self.killed, self.failed.is_some()) {
            (true, false) => Outcome::Killed,
            (true, true) => Outcome::KilledAfterFailing,
            (false, true) => Outcome::Failed,
            (false, false) => Outcome::Abandoned,
        }
    }
}

/// Works out how an attempt went. `marks` and `contacts` are in order.
///
/// `fails_on` is `None` for practice.
pub fn judge(marks: &[Noted], contacts: &[(Ticks, Contact)], fails_on: Option<FailsOn>) -> Verdict {
    let has = |wanted: Mark| marks.iter().any(|noted| noted.mark == wanted);
    let last = |wanted: Mark| {
        let last = marks.iter().rfind(|noted| noted.mark == wanted);
        last.map(|noted| noted.at)
    };
    let end = marks.last().map_or(0, |noted| noted.at);
    let last_down = marks
        .iter()
        .rfind(|noted| matches!(noted.mark, Mark::Down { down: true, .. }))
        .map(|noted| noted.at);
    let died = marks.iter().find(|noted| noted.mark == Mark::PlayerDied);
    // Dying once the boss is down doesn't change who won.
    let died_before_it = died.filter(|death| last_down.is_none_or(|down| death.at <= down));
    let killed = if has(Mark::CanBeMarked) {
        has(Mark::Defeated)
    } else {
        let ended = last(Mark::Ended).filter(|ended| Some(*ended) >= last(Mark::Began));
        let went_away = |ended: Ticks| {
            let left = last(Mark::PlayerLeft);
            left.is_some_and(|left| left - ended < LEAVING)
        };
        ended.is_some_and(|ended| !went_away(ended))
            && died_before_it.is_none()
            && last_down.is_some_and(|down| all_down(marks, down))
    };
    let over = if killed {
        last_down.unwrap_or(end)
    } else {
        died.map_or(end, |death| death.at)
    };
    let died = if killed { died_before_it } else { died };
    let failed = fails_on.and_then(|rule| {
        let contact = contacts
            .iter()
            .enumerate()
            .find(|(_, (at, contact))| {
                *at <= over
                    && (contact.kills_player() || rule == FailsOn::Hit && contact.hits_player())
            })
            .map(|(place, (at, _))| (*at, Cause::Contact(place)));
        let death = died.map(|noted| (noted.at, Cause::Death));
        match (contact, death) {
            // A deadly contact is seen before or together with the death.
            (Some(contact), Some(death)) if contact.0 <= death.0 => Some(contact),
            (contact, None) => contact,
            (_, death) => death,
        }
    });
    let start = first_bar(marks).filter(|_| !has(Mark::JoinedLate));
    let timed = start.filter(|_| killed && last_down.is_some());
    Verdict {
        killed,
        failed,
        kill_time: timed.map(|start| played(marks, start, over.max(start))),
        over,
    }
}

/// When the first health bar appeared.
pub fn first_bar(marks: &[Noted]) -> Option<Ticks> {
    let mut marks = marks.iter();
    let first = marks.find(|noted| matches!(noted.mark, Mark::Bar { .. }));
    first.map(|noted| noted.at)
}

/// The phases of an attempt that was `over` at some moment. `begins` has when each of
/// them was first noticed, by its place. The first one goes on from the first health
/// bar, and is all there is when nothing is known about phases.
pub fn phases(marks: &[Noted], begins: &[(usize, Ticks)], over: Ticks) -> Vec<Phase> {
    let Some(start) = first_bar(marks) else {
        return Vec::new();
    };
    let first = begins.first().map_or(0, |(place, _)| *place);
    let later = begins.iter().skip(1).copied();
    let later = later.filter(|(_, at)| *at <= over);
    let begins: Vec<(usize, Ticks)> = [(first, start)].into_iter().chain(later).collect();
    let ends = begins.iter().skip(1).map(|(_, at)| *at).chain([over]);
    begins
        .iter()
        .zip(ends)
        .map(|(&(place, began), ends)| Phase {
            place,
            began,
            length: played(marks, began, ends.max(began)),
        })
        .collect()
}

/// Whether nobody that the player fought still stands at the end, when the last one fell
/// at `last`.
fn all_down(marks: &[Noted], last: Ticks) -> bool {
    struct Boss {
        thing: u32,
        down: bool,
        gone: bool,
    }
    let mut bosses: Vec<Boss> = Vec::new();
    for noted in marks {
        match noted.mark {
            Mark::Bar { thing, .. } if bosses.iter().all(|boss| boss.thing != thing) => {
                bosses.push(Boss {
                    thing,
                    down: false,
                    gone: false,
                });
            }
            Mark::Down { thing, down } => {
                for boss in bosses.iter_mut().filter(|boss| boss.thing == thing) {
                    boss.down = down;
                }
            }
            // An earlier form goes away with health left when the next one comes. All
            // bars go away once the fight is over, also that of a boss that won.
            Mark::BarShown { thing, shown } if shown || noted.at <= last => {
                for boss in bosses.iter_mut().filter(|boss| boss.thing == thing) {
                    boss.gone = !shown;
                }
            }
            _ => {}
        }
    }
    bosses.iter().all(|boss| boss.down || boss.gone)
}

/// How long a stretch of an attempt was, without cutscenes.
///
/// Elden Ring only tells that the time of day stands still. For some characters it
/// always does, so what goes on from the first moment to the last is no cutscene.
pub fn played(marks: &[Noted], from: Ticks, to: Ticks) -> Ticks {
    to.saturating_sub(from) - cutscenes(marks, from, to)
}

fn cutscenes(marks: &[Noted], from: Ticks, to: Ticks) -> Ticks {
    let mut total = 0;
    let mut since = None;
    let mut add = |began: Ticks, ended: Ticks| {
        total += ended.min(to).saturating_sub(began.max(from));
    };
    for noted in marks {
        match noted.mark {
            Mark::Cutscene { on: true } => since = Some(noted.at),
            Mark::Cutscene { on: false } => {
                if let Some(began) = since.take() {
                    add(began, noted.at);
                }
            }
            _ => {}
        }
    }
    let first = marks.first().map_or(0, |noted| noted.at);
    if let Some(began) = since.filter(|began| *began > first) {
        add(began, to);
    }
    total
}

#[cfg(test)]
mod tests;
