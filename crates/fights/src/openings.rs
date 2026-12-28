//! The time in which the player can attack without being hit.
use crate::{
    Ticks,
    attacks::{Came, Threat, Tried},
    attempt::Mark,
    contact::PLAYER,
    player::{Doing, History},
    punishes::{Place, Punish},
    record::{Event, Timed},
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
        let mut later = uses[place..].iter().filter(|use_| use_.thing == one.thing);
        let end = later.find(|use_| use_.next != Next::Attack);
        let end = end.map_or(Ticks::MAX, |last| last.until);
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
