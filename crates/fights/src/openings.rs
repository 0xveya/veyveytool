//! The time in which the player can attack without being hit.
use crate::{
    Ticks,
    attacks::{Came, Threat, Tried},
    attempt::Mark,
    contact::PLAYER,
    gaps::Near,
    player::{Doing, History},
    punishes::{Place, Punish},
    record::{Event, Timed},
    side::Side,
    track::Track,
    uses::{Next, Use, is_helpless},
};

/// What gives the player the time to attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind<Part = usize> {
    /// The attack is over.
    After,
    /// Between these two parts, which follow each other.
    Between(Part, Part),
    /// While these parts could hit, from the first to the last that came. An attack of
    /// the player's own goes through them.
    Through(Part, Part),
    /// The player stands on this side of the boss, where its attacks miss them.
    BlindSpot(Side),
    /// The boss can't do anything.
    StanceBreak,
}

impl<Part> Kind<Part> {
    /// The same with other names for the parts.
    pub fn map<Other>(self, name: impl Fn(Part) -> Other) -> Kind<Other> {
        match self {
            Self::After => Kind::After,
            Self::Between(before, after) => Kind::Between(name(before), name(after)),
            Self::Through(first, last) => Kind::Through(name(first), name(last)),
            Self::BlindSpot(side) => Kind::BlindSpot(side),
            Self::StanceBreak => Kind::StanceBreak,
        }
    }
}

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
    /// Its place among the threats of the use.
    part: usize,
}

/// When any boss can hit, by when that begins.
fn dangers(uses: &[Use], tried: &[Tried]) -> Vec<Danger> {
    let mut dangers: Vec<Danger> = uses
        .iter()
        .zip(tried)
        .enumerate()
        .flat_map(|(of, (one, tried))| {
            let threats = tried.threats.iter().enumerate();
            threats.map(move |(part, threat)| {
                let (from, until) = span(one, threat);
                let far = !threat.could_hit();
                Danger {
                    from,
                    until,
                    of,
                    far,
                    part,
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

/// The openings between two parts of each use, with the places of both among its
/// threats.
pub fn between(
    uses: &[Use],
    tried: &[Tried],
    player: &History,
) -> Vec<Vec<(usize, usize, Opening)>> {
    let dangers = dangers(uses, tried);
    let openings = |(place, (one, tried)): (usize, (&Use, &Tried))| {
        let mut found = Vec::new();
        if !is_known(tried) {
            return found;
        }
        let mut parts: Vec<_> = tried.threats.iter().enumerate().collect();
        // Something that was shot can land after the parts that came out later.
        parts.sort_by_key(|(_, threat)| threat.span());
        let mut parts = parts.into_iter();
        let Some((mut last, first)) = parts.next() else {
            return found;
        };
        let mut over = span(one, first).1;
        for (next, threat) in parts {
            let (comes, until) = span(one, threat);
            let mut opening = Opening {
                from: over,
                until: comes,
                cut: false,
                down: false,
                far: !threat.could_hit(),
            };
            for danger in dangers.iter().filter(|danger| danger.of != place) {
                if danger.from > opening.from {
                    if danger.from < opening.until {
                        (opening.until, opening.far) = (danger.from, danger.far);
                    }
                    break;
                }
                opening.from = opening.from.max(danger.until);
            }
            if opening.from < opening.until {
                found.push((last, next, opening.once_up(player)));
            }
            if until >= over {
                (last, over) = (next, until);
            }
        }
        found
    };
    let uses = uses.iter().zip(tried).enumerate();
    uses.map(openings).collect()
}

/// What makes an attack miss a player who doesn't dodge.
#[derive(Clone, Copy, Debug)]
pub struct BlindSpot {
    /// How far from the boss the player can still hit it, in metres.
    pub close: f32,
    /// How much room there has to be between them and the attack, in metres.
    pub gap: f32,
}

/// The openings in which the player stood close to the boss while its attacks missed them, for
/// the first use of each act that did, with the side they were on. One begins
/// with that use, or later when they had to do something about another attack until then or
/// weren't close yet. It goes on through all attacks that miss them, until one doesn't or they
/// go away.
pub fn blind_spots(
    uses: &[Use],
    tried: &[Tried],
    player: &History,
    distances: &Track,
    spot: BlindSpot,
) -> Vec<Vec<(Side, Opening)>> {
    /// One that goes on.
    struct Open {
        side: Side,
        /// Since when nothing else kept them from attacking.
        from: Ticks,
        /// When they go away from the boss.
        leaves: Ticks,
        /// The first use of each act that missed, by their places, and the last of all.
        of: Vec<usize>,
        last: usize,
    }
    const BUSY: [Doing; 4] = [
        Doing::Rolling,
        Doing::Backstepping,
        Doing::Jumping,
        Doing::Reeling,
    ];
    let mut found = vec![Vec::new(); uses.len()];
    // When they go away or the boss stops attacking.
    let ends = |open: &Open| {
        let stops = stops(uses, open.last);
        open.leaves.min(stops)
    };
    let mut close = |open: Open, next: Option<&Danger>| {
        let end = ends(&open);
        let until = next.map_or(end, |next| next.from.min(end));
        let cut = next.is_none_or(|next| next.from > end);
        for place in open.of {
            let from = open.from.max(uses[place].at);
            if from < until && until < Ticks::MAX {
                let opening = Opening {
                    from,
                    until,
                    cut,
                    down: false,
                    far: !cut && next.is_some_and(|next| next.far),
                };
                found[place].push((open.side, opening.once_up(player)));
            }
        }
    };
    let dangers = dangers(uses, tried);
    // On which side of the boss it missed them, with the time of the last look that they were
    // too far away before it, and the first one after it.
    let missed = |danger: &Danger| {
        let passing = tried[danger.of].threats[danger.part].passing?;
        let room = match passing.near {
            Near::Missed(metres) => metres,
            Near::WentThrough | Near::Unclear => return None,
        };
        let during = danger.until.max(danger.from + 1);
        let busy = |doing| player.did(doing, danger.from, during);
        if room < spot.gap || BUSY.into_iter().any(busy) {
            return None;
        }
        let (before, after) = distances.over(uses[danger.of].thing, spot.close, danger.from);
        let is_close = distances.at(uses[danger.of].thing, danger.from)? <= spot.close;
        is_close.then_some((passing.side, before, after))
    };
    let mut open: Option<Open> = None;
    // When the last attack that they had to do something about was over.
    let mut over = 0;
    for danger in &dangers {
        let Some((side, before, after)) = missed(danger) else {
            if let Some(open) = open.take() {
                close(open, Some(danger));
            }
            over = over.max(danger.until);
            continue;
        };
        if let Some(gone) = open.take_if(|open| ends(open) <= danger.from) {
            over = over.max(ends(&gone));
            close(gone, None);
        }
        // Until then there was something else to avoid.
        if danger.from < over {
            continue;
        }
        let leaves = after.unwrap_or(Ticks::MAX);
        let open = open.get_or_insert_with(|| Open {
            side,
            from: over.max(before.unwrap_or(0)),
            leaves,
            of: Vec::new(),
            last: danger.of,
        });
        (open.leaves, open.last) = (leaves, danger.of);
        let act = |place: usize| (uses[place].thing, uses[place].act());
        if open.of.iter().all(|place| act(*place) != act(danger.of)) {
            open.of.push(danger.of);
        }
    }
    if let Some(open) = open {
        close(open, None);
    }
    found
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

/// The opening that a punish of a use went through parts of it in, from when it began
/// until what comes after those parts. `after` is the one after the use.
pub fn through(
    punish: &Punish,
    tried: &Tried,
    after: Option<Opening>,
) -> Option<(usize, usize, Opening)> {
    let Place::During(first, last) = punish.place else {
        return None;
    };
    let from = punish.chain.at;
    let later = tried.threats.iter();
    let later = later.filter(|threat| threat.span().0 >= punish.chain.until);
    let opening = match later.min_by_key(|threat| threat.span().0) {
        Some(next) => Opening {
            from,
            until: next.span().0,
            cut: false,
            down: false,
            far: !next.could_hit(),
        },
        None => Opening {
            from,
            until: after?.until.max(from),
            down: false,
            ..after?
        },
    };
    Some((first, last, opening))
}
