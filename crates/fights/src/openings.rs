//! The time in which the player can attack without being hit.
use crate::{
    Ticks,
    attacks::{Came, Threat, Tried},
    attempt::Mark,
    contact::PLAYER,
    player::{Doing, History},
    record::{Event, Timed},
    uses::{Next, Use, is_helpless},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening {
    /// When the boss leaves room and the player can use it.
    pub from: Ticks,
    /// When the next attack could hit, or when it was cut short.
    pub until: Ticks,
    /// Whether a stagger, a cutscene or the end of the fight ended it before the
    /// boss did.
    pub cut: bool,
    /// Whether the player was still hit, grabbed or on the ground when the boss left
    /// room, so that it only began once they weren't.
    pub down: bool,
    /// Whether the attack that ended it was too far away to hit the player.
    pub far: bool,
}

impl Opening {
    pub fn length(self) -> Ticks {
        self.until - self.from
    }

    /// Lets it begin once the player can do something.
    fn once_up(mut self, player: &History) -> Self {
        let done = player.all();
        let begun = done.partition_point(|did| did.at <= self.from);
        let is_down = begun
            .checked_sub(1)
            .is_some_and(|now| done[now].doing == Doing::Reeling);
        if is_down {
            let up = done[begun..].iter().find(|did| did.doing != Doing::Reeling);
            self.from = up.map_or(self.until, |up| up.at.min(self.until));
            self.down = true;
        }
        self
    }
}

/// When a part of an attack can hit the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Danger {
    from: Ticks,
    until: Ticks,
    /// The place of its use.
    of: usize,
    /// Whether it was out of reach.
    far: bool,
}

/// When any boss can hit, by when that begins.
fn dangers(uses: &[Use], tried: &[Tried]) -> Vec<Danger> {
    let mut dangers: Vec<Danger> = uses
        .iter()
        .zip(tried)
        .enumerate()
        .flat_map(|(of, (one, tried))| {
            tried.threats.iter().map(move |threat| {
                let (from, until) = span(one, threat);
                let far = !threat.could_hit();
                Danger {
                    from,
                    until,
                    of,
                    far,
                }
            })
        })
        .collect();
    dangers.sort_unstable();
    dangers
}

/// From when until when a part can hit the player.
fn span(one: &Use, threat: &Threat) -> (Ticks, Ticks) {
    let (from, until) = threat.span();
    // What it shot can still land while the boss does something else.
    let lands = from > threat.until;
    let until = if lands { until } else { until.min(one.until) };
    (from, until)
}

/// When something other than an attack followed the use at a place or a later one of the same
/// boss.
fn stops(uses: &[Use], place: usize) -> Ticks {
    let mut later = uses[place..].iter();
    let last = later.find(|one| one.thing == uses[place].thing && one.next != Next::Attack);
    last.map_or(Ticks::MAX, |last| last.until)
}

/// Whether it is known when all parts of an attack can hit.
fn is_known(tried: &Tried) -> bool {
    let mut threats = tried.threats.iter();
    !tried.threats.is_empty() && threats.all(|threat| threat.came != Came::Unknown)
}

/// The opening after each use, which is empty when another boss attacked until the next
/// attack of its own. `None` when more of the attack could have followed, and when it
/// isn't known when it can hit.
pub fn after(uses: &[Use], tried: &[Tried], player: &History) -> Vec<Option<Opening>> {
    let dangers = dangers(uses, tried);
    let opening = |(place, (one, tried)): (usize, (&Use, &Tried))| {
        if tried.cut || !is_known(tried) {
            return None;
        }
        let own = dangers.iter().filter(|danger| danger.of == place);
        let over = own.map(|danger| danger.until).max()?;
        let mut from = over;
        let mut next = None;
        for danger in dangers.iter().filter(|danger| danger.of != place) {
            if danger.from > from {
                next = Some(danger);
                break;
            }
            if uses[danger.of].thing == one.thing && danger.of > place {
                // Its next attack can hit before what it shot in this one landed,
                // unless it is the others who left no time until then.
                return (danger.from > over).then_some(Opening {
                    from: danger.from,
                    until: danger.from,
                    cut: false,
                    down: false,
                    far: danger.far,
                });
            }
            // Another boss is still attacking.
            from = from.max(danger.until);
        }
        let end = stops(uses, place);
        let until = next.map_or(end, |next| next.from.min(end));
        let cut = next.is_none_or(|next| next.from > end);
        (from < until && until < Ticks::MAX).then_some(Opening {
            from,
            until,
            cut,
            down: false,
            far: !cut && next.is_some_and(|next| next.far),
        })
    };
    let uses = uses.iter().zip(tried).enumerate();
    uses.map(|one| opening(one).map(|opening| opening.once_up(player)))
        .collect()
}

/// The openings during which the boss of each use couldn't do anything after it, until
/// it could do something again.
pub fn stance_breaks(uses: &[Use], events: &[Timed], player: &History) -> Vec<Vec<Opening>> {
    let mut found = vec![Vec::new(); uses.len()];
    // Who can't do anything, and since when.
    let mut helpless: Vec<(u32, Ticks)> = Vec::new();
    let mut add = |(thing, from): (u32, Ticks), until: Ticks, cut: bool| {
        let begun = uses.partition_point(|one| one.at < from);
        let last = uses[..begun].iter().rposition(|one| one.thing == thing);
        if let Some(last) = last.filter(|_| from < until) {
            let opening = Opening {
                from,
                until,
                cut,
                down: false,
                far: false,
            };
            found[last].push(opening.once_up(player));
        }
    };
    for Timed { at, event } in events {
        match *event {
            Event::Animation {
                thing,
                id,
                over: false,
                ..
            } if thing != PLAYER => {
                let since = helpless.iter().position(|(other, _)| *other == thing);
                match (since, is_helpless(id)) {
                    (None, true) => helpless.push((thing, *at)),
                    (Some(since), false) => add(helpless.swap_remove(since), *at, false),
                    _ => {}
                }
            }
            Event::Mark(Mark::Down { thing, down: true }) => {
                let since = helpless.iter().position(|(other, _)| *other == thing);
                if let Some(since) = since {
                    add(helpless.swap_remove(since), *at, true);
                }
            }
            Event::Mark(
                Mark::Cutscene { on: true }
                | Mark::PlayerDied
                | Mark::PlayerLeft
                | Mark::Interrupted
                | Mark::Ended,
            ) => {
                for one in helpless.drain(..) {
                    add(one, *at, true);
                }
            }
            _ => {}
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        attacks::{self, Moves, Window},
        contact::contact,
        player::Motion,
        track::Track,
    };

    const TENTH: Ticks = 1_000_000;
    const BOSS: u32 = 1;
    const OTHER: u32 = 2;

    fn motion(id: i32) -> Option<Motion> {
        let doing = match id {
            1 => Doing::Walking,
            5 => Doing::Reeling,
            _ => return None,
        };
        Some(Motion {
            doing,
            name: None,
            goes_on: false,
        })
    }

    /// What happens in a fight, in tenths of a second.
    enum Does {
        Plays(u32, i32),
        /// What this boss shot hits the player.
        Lands(u32),
    }
    use Does::{Lands, Plays};

    /// The openings after each use, and those of its stance breaks. Attack 3000 of a boss can
    /// hit after 1 and after 2 seconds, for 0.2 s. Attack 3001 shoots something after 0.5 s
    /// and can hit after 1 second. Attack 3002 can hit from 1 to 3 seconds.
    fn found(list: &[(Ticks, Does)]) -> (Vec<Option<Opening>>, Vec<Vec<Opening>>) {
        let mut events = Vec::new();
        let mut add = |at: Ticks, event| {
            events.push(Timed {
                at: at * TENTH,
                event,
            });
        };
        for (at, does) in list {
            match *does {
                Plays(thing, id) => {
                    if matches!(id, 3000..=3002) {
                        let act = Event::Act {
                            thing,
                            act: 1,
                            distance: 0.,
                            angle: 0.,
                            memory: Vec::new(),
                        };
                        add(*at, act);
                    }
                    let plays = Event::Animation {
                        thing,
                        id,
                        from: 0.,
                        length: 4.,
                        over: false,
                    };
                    add(*at, plays);
                }
                Lands(from) => {
                    let mut hit = contact(Some(from), PLAYER, 100);
                    hit.attack = 2;
                    add(*at, Event::Contact(hit));
                }
            }
        }
        add(200, Event::Mark(Mark::Ended));
        let window = |from: f32, attack| Window {
            from,
            until: from + 0.2,
            attacks: vec![attack],
            reach: Vec::new(),
            is_melee: true,
        };
        let shot = Window {
            is_melee: false,
            ..window(0.5, 2)
        };
        let flames = Window {
            until: 3.,
            ..window(1., 3)
        };
        let moves = Moves::new([
            (3000, vec![window(1., 1), window(2., 1)]),
            (3001, vec![shot, window(1., 1)]),
            (3002, vec![flames]),
        ]);
        let uses = crate::uses::uses(&events);
        let player = History::new(&events, motion);
        let fight = attacks::Fight {
            events: &events,
            uses: &uses,
            player: &player,
            distances: &Track::default(),
            strokes: &[],
        };
        let tried = attacks::tried(fight, |_| Some(&moves));
        (
            after(&uses, &tried, &player),
            stance_breaks(&uses, &events, &player),
        )
    }

    fn spans(openings: &[Option<Opening>]) -> Vec<Option<(Ticks, Ticks, bool)>> {
        let span = |one: Opening| (one.from / TENTH, one.until / TENTH, one.cut);
        openings.iter().map(|one| one.map(span)).collect()
    }

    #[test]
    fn an_opening_lasts_until_anyone_can_hit_again() {
        let (openings, _) = found(&[
            (0, Plays(BOSS, 3000)),
            (40, Plays(BOSS, 3000)),
            // Another boss is 0.1 s behind, so it can still hit after this one.
            (41, Plays(OTHER, 3000)),
            // Staggered before the second part of this one came out.
            (100, Plays(BOSS, 3000)),
            (115, Plays(BOSS, 8000)),
            // And here in the opening.
            (140, Plays(BOSS, 3000)),
            (170, Plays(BOSS, 8000)),
        ]);
        assert_eq!(
            spans(&openings),
            [
                Some((22, 50, false)),
                Some((63, 110, false)),
                Some((63, 110, false)),
                None,
                Some((162, 170, true)),
            ]
        );
    }

    #[test]
    fn what_a_boss_shot_is_dangerous_when_it_lands() {
        let shot = |lands| {
            let (openings, _) = found(&[
                (0, Plays(BOSS, 3001)),
                (20, Plays(BOSS, 3000)),
                (lands, Lands(BOSS)),
            ]);
            spans(&openings)[0]
        };
        assert_eq!(shot(25), Some((26, 30, false)));
        // The next attack hits before it lands.
        assert_eq!(shot(35), None);
    }

    #[test]
    fn another_boss_can_leave_nothing_of_an_opening() {
        let (openings, _) = found(&[
            (0, Plays(BOSS, 3000)),
            // It can hit until after the first one can again.
            (10, Plays(OTHER, 3002)),
            (21, Plays(BOSS, 3000)),
        ]);
        assert_eq!(spans(&openings)[0], Some((31, 31, false)));
    }

    #[test]
    fn an_opening_begins_once_the_player_can_act() {
        let (openings, _) = found(&[
            (0, Plays(BOSS, 3000)),
            // On the ground, hit once more and getting up.
            (21, Plays(PLAYER, 5)),
            (23, Plays(PLAYER, 5)),
            (28, Plays(PLAYER, 1)),
            (40, Plays(BOSS, 3000)),
            // Hit by the first part, and up again before the second.
            (51, Plays(PLAYER, 5)),
            (57, Plays(PLAYER, 1)),
            (80, Plays(BOSS, 3000)),
            // Until the end.
            (101, Plays(PLAYER, 5)),
        ]);
        let down: Vec<_> = openings.iter().flatten().map(|one| one.down).collect();
        assert_eq!(
            spans(&openings),
            [
                Some((28, 50, false)),
                Some((62, 90, false)),
                Some((200, 200, true)),
            ]
        );
        assert_eq!(down, [true, false, true]);
    }

    #[test]
    fn a_stance_break_lasts_until_the_boss_does_something_else() {
        let (_, breaks) = found(&[
            (0, Plays(BOSS, 3000)),
            (15, Plays(BOSS, 8000)),
            // A critical hit, and getting up.
            (40, Plays(BOSS, 11_000)),
            (70, Plays(BOSS, 0)),
            (90, Plays(BOSS, 3000)),
            // Until the end of the fight.
            (130, Plays(BOSS, 8000)),
        ]);
        let breaks: Vec<_> = (breaks.iter())
            .map(|breaks| {
                let breaks = breaks.iter().map(|one| Some(*one));
                spans(&breaks.collect::<Vec<_>>())
            })
            .collect();
        assert_eq!(
            breaks,
            [vec![Some((15, 70, false))], vec![Some((130, 200, true))],]
        );
    }
}
