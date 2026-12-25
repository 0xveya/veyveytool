//! What the player did about the openings of an attack.
use super::attacks::{Attack, Form, PartId, Which};
use super::book::Book;
use std::{collections::HashMap, sync::Arc};
use veyveytool_fights::{
    Ticks,
    attacks::Moves,
    lengths::Lengths,
    player::{Chain, Doing, End},
    punishes::{Place, Punish},
    share::Share,
};

/// The items in the right and the left hand, 0 for none.
pub type Hands = [i64; 2];

/// Attacks of the player in a row, with what they held.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Move {
    pub names: Vec<&'static str>,
    pub hands: Hands,
}

impl Move {
    /// "R1 × 2" or "Jumping R2, R1".
    pub fn name(&self) -> String {
        let mut names: Vec<(&str, usize)> = Vec::new();
        for name in &self.names {
            match names.last_mut() {
                Some((last, count)) if last == name => *count += 1,
                _ => names.push((name, 1)),
            }
        }
        let names = names.into_iter().map(|(name, count)| match count {
            1 => name.to_owned(),
            count => format!("{name} × {count}"),
        });
        names.collect::<Vec<_>>().join(", ")
    }
}

/// Every time a move hit a boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Samples {
    /// How long it took from its beginning until the player dodged, and until they
    /// did anything else.
    dodge: Vec<Ticks>,
    free: Vec<Ticks>,
    /// How far away the boss was when it began, in metres.
    reach: Vec<f32>,
}

impl Samples {
    /// `last_hit` is when it hit last, and `distance` was between them when it
    /// began.
    pub fn add(&mut self, chain: &Chain, last_hit: Ticks, distance: Option<f32>) {
        // The last attack may have been given up for a dodge before it hit, which
        // takes less time than all of it.
        if last_hit >= chain.last {
            let length = chain.until.saturating_sub(chain.at);
            match chain.end {
                End::Dodge => self.dodge.push(length),
                End::Free => self.free.push(length),
                End::Cut => {}
            }
        }
        self.reach.extend(distance);
    }

    pub fn join(&mut self, other: &Self) {
        self.dodge.extend(&other.dodge);
        self.free.extend(&other.free);
        self.reach.extend(&other.reach);
    }

    pub fn measured(mut self) -> Measured {
        self.dodge.sort_unstable();
        self.free.sort_unstable();
        self.reach.sort_unstable_by(f32::total_cmp);
        Measured {
            dodge: quarter(&self.dodge),
            free: quarter(&self.free),
            reach: {
                self.reach.reverse();
                quarter(&self.reach)
            },
        }
    }
}

/// What a move was measured to be like.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    /// How long it takes from its beginning until the player can dodge, and until
    /// they can do anything else. They often wait longer, so this is what a quarter
    /// of the times were at most.
    pub dodge: Option<Ticks>,
    pub free: Option<Ticks>,
    /// From how far away it hits, in metres. A boss can also jump into it, so this
    /// is what a quarter of the times were at least.
    pub reach: Option<f32>,
}

impl Measured {
    /// How long it takes until the player can avoid something again.
    pub fn until_dodge(self) -> Option<Ticks> {
        self.dodge.or(self.free)
    }

    /// How long it takes until they can do anything again.
    pub fn until_free(self) -> Option<Ticks> {
        self.free.or(self.dodge)
    }
}

/// The value that a quarter of all are at most as far as, in their order.
fn quarter<T: Copy>(ordered: &[T]) -> Option<T> {
    ordered.get(ordered.len().checked_sub(1)? / 4).copied()
}

/// What every move was measured to be like in all fights of the book.
pub fn measured(book: &Book) -> HashMap<Move, Measured> {
    let mut all: HashMap<&Move, Samples> = HashMap::new();
    for (one, samples) in book.entries.iter().flat_map(|entry| &entry.story.samples) {
        all.entry(one).or_default().join(samples);
    }
    let measured = |(one, samples): (&Move, Samples)| (one.clone(), samples.measured());
    all.into_iter().map(measured).collect()
}

/// A punish against one use, with what the player held.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub hands: Hands,
    pub punish: Punish,
}

impl Done {
    fn is(&self) -> Move {
        Move {
            names: self.punish.chain.moves.clone(),
            hands: self.hands,
        }
    }
}

/// What tells punishes of an attack apart.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key {
    pub moves: Move,
    pub place: Place<PartId>,
    /// How many parts the attack had, for those after all of them.
    pub parts: usize,
}

/// Every time the player did the same to an attack.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: Key,
    /// How often it hit the boss.
    pub landed: Share,
    /// How often the player was hit meanwhile.
    pub hit: Share,
    /// What it did on average. Misses count as nothing.
    pub damage: f32,
    pub stance: f32,
    /// When it began, after the attack did, as it usually was.
    pub start: Ticks,
    pub measured: Measured,
}

impl Row {
    /// Damage a second, from the beginning of the attack until the player is free.
    pub fn rate(&self) -> Option<f32> {
        let seconds = (self.start + self.measured.until_free()?) as f32 / 1e7;
        Some(self.damage / seconds)
    }

    /// When the player can avoid something again, after the attack began.
    pub fn end(&self) -> Option<Ticks> {
        Some(self.start + self.measured.until_dodge()?)
    }
}

impl Attack {
    /// What the player did to the boss in the uses in question, in no order.
    pub fn punishes(&self, which: Which, measured: &HashMap<Move, Measured>) -> Vec<Row> {
        type Found<'a> = Vec<(Ticks, &'a Punish)>;
        let mut found: HashMap<Key, Found> = HashMap::new();
        for one in self.uses.iter().filter(|one| which.has(one)) {
            for done in &one.punishes {
                let key = Key {
                    moves: done.is(),
                    place: done.punish.place.map(|place| one.part(place)),
                    parts: match done.punish.place {
                        Place::After => one.tried.threats.len(),
                        _ => 0,
                    },
                };
                let start = done.punish.chain.at.saturating_sub(one.at);
                found.entry(key).or_default().push((start, &done.punish));
            }
        }
        let rows = found.into_iter().map(|(key, mut done)| {
            let mut row = Row {
                landed: Share::default(),
                hit: Share::default(),
                damage: 0.,
                stance: 0.,
                start: 0,
                measured: measured.get(&key.moves).copied().unwrap_or_default(),
                key,
            };
            let all = done.len() as f32;
            for (_, punish) in &done {
                row.landed.add(punish.hits > 0);
                row.hit.add(punish.was_hit);
                row.damage += punish.damage as f32 / all;
                row.stance += punish.stance / all;
            }
            let middle = done.len() / 2;
            row.start = done
                .select_nth_unstable_by_key(middle, |(start, _)| *start)
                .1
                .0;
            row
        });
        rows.collect()
    }

    /// The openings after the uses in question: those in which the player attacked,
    /// those in which they waited, or all.
    pub fn openings(&self, which: Which, attacked: Option<bool>) -> Lengths {
        let mut lengths = Lengths::default();
        for one in self.uses.iter().filter(|one| which.has(one)) {
            if let Some(opening) = one.opening
                && attacked.is_none_or(|attacked| attacked == one.attacked)
            {
                lengths.add(opening.length(), opening.cut);
            }
        }
        lengths
    }

    /// The uses after which the player waited although something they did before
    /// would have fit, by their place.
    pub fn missed(&self, which: Which) -> Vec<usize> {
        let uses = self.uses.iter().enumerate();
        uses.filter(|(_, one)| one.missed && which.has(one))
            .map(|(place, _)| place)
            .collect()
    }

    /// The shortest opening that the boss can leave, from the game's files: from its
    /// last part until the quickest attack that can follow.
    pub fn shortest_possible(&self, which: Which, form: &Form) -> Option<Ticks> {
        let moves = form.moves.as_ref()?;
        let last: Vec<i32> = match which {
            Which::Version(place) => self
                .versions
                .get(place)?
                .attacks
                .last()
                .copied()
                .into_iter()
                .collect(),
            _ if self.versions.is_empty() => self.known.clone(),
            _ => self
                .versions
                .iter()
                .filter_map(|version| version.attacks.last().copied())
                .collect(),
        };
        let rest = last.into_iter().filter_map(|attack| moves.rest(attack));
        let first = form
            .acts
            .values()
            .filter_map(|attacks| quickest(moves, *attacks.first()?));
        let seconds = rest.min_by(f32::total_cmp)? + first.min_by(f32::total_cmp)?;
        Some((seconds * 1e7) as Ticks)
    }
}

/// How long an attack takes until it can hit, in seconds.
fn quickest(moves: &Moves, attack: i32) -> Option<f32> {
    Some(moves.parts(attack)?.first()?.from)
}

/// Marks the openings of an attack in which the player waited although something
/// that they did after it before would have fit: it was over in time, the boss was
/// near enough, they had stamina and weren't busy healing.
pub(super) fn find_missed(attack: &mut Attack, book: &Book, measured: &HashMap<Move, Measured>) {
    let mut known: Vec<(Hands, Measured)> = Vec::new();
    for done in attack.uses.iter().flat_map(|one| &one.punishes) {
        let after = done.punish.place == Place::After && done.punish.hits > 0;
        if let Some(measured) = measured.get(&done.is()).filter(|_| after)
            && !known.contains(&(done.hands, *measured))
        {
            known.push((done.hands, *measured));
        }
    }
    for one in &mut attack.uses {
        let Some(opening) = one.opening.filter(|_| !one.attacked) else {
            continue;
        };
        let story: &Arc<_> = &book.entries[one.entry].story;
        let thing = story.uses[one.place].thing;
        let busy = story
            .player
            .did(Doing::UsingItem, opening.from, opening.until)
            || story
                .player
                .did(Doing::Reeling, opening.from, opening.from + 1);
        let tired = story
            .stamina
            .at(veyveytool_fights::contact::PLAYER, opening.from)
            .is_some_and(|left| left <= 0.);
        let away = story.distances.at(thing, opening.from);
        let hands = story.held(opening.from);
        one.missed = !busy
            && !tired
            && known.iter().any(|(with, move_)| {
                *with == hands
                    && move_
                        .until_dodge()
                        .is_some_and(|length| length <= opening.length())
                    && move_
                        .reach
                        .zip(away)
                        .is_none_or(|(reach, away)| away <= reach)
            });
    }
}
