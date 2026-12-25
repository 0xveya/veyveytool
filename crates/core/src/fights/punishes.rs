//! What the player did about the openings of an attack.
use super::attacks::{Attack, Form, Part, PartId, Which};
use super::book::Book;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attacks::Moves,
    contact::PLAYER,
    lengths::{Lengths, Usual},
    openings::Opening,
    player::{Chain, Doing, End},
    punishes::{Place, Punish},
    rules::Rule,
    share::{FEWEST, Share},
};

/// How long after a part the player usually begins to attack when too few punishes
/// tell: about what is left of a roll through it.
const ROLLED: Ticks = 4_000_000;

/// Attacks that only work after something else: on a boss that is down, and right
/// after a block.
const ANSWERS: [&str; 2] = ["Critical hit", "Guard counter"];

/// How far apart the moments are at which a punish could begin, and for how long
/// after a part to look at them.
const STEP: Ticks = 2_000_000;
const LONGEST: Ticks = 60_000_000;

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
    /// How long it took from its beginning until the player dodged and in which way,
    /// and until they did anything else.
    dodge: Vec<(Doing, Ticks)>,
    free: Vec<Ticks>,
    /// How far away the boss was when it began, in metres.
    reach: Vec<f32>,
    /// The stamina that all but its last attack took.
    stamina: Vec<f32>,
    hits: usize,
    /// What all of them did together.
    damage: f32,
    stance: f32,
}

/// What a move was like once.
#[derive(Clone, Copy, Debug)]
pub struct Once {
    /// When it hit last.
    pub last_hit: Ticks,
    /// Between the player and the boss when it began, in metres.
    pub distance: Option<f32>,
    pub stamina: f32,
    pub damage: f32,
    pub stance: f32,
}

impl Samples {
    pub fn add(&mut self, chain: &Chain, once: Once) {
        // The last one can be begun with any that is left.
        let before_last = 1. - 1. / chain.moves.len().max(1) as f32;
        self.stamina.push(once.stamina * before_last);
        self.reach.extend(once.distance);
        self.hits += 1;
        self.damage += once.damage;
        self.stance += once.stance;
        // The last attack may have been given up for a dodge before it hit, which
        // takes less time than all of it.
        if once.last_hit >= chain.last {
            let length = chain.until.saturating_sub(chain.at);
            match chain.end {
                End::Dodge(way) => self.dodge.push((way, length)),
                End::Free => self.free.push(length),
                End::Cut => {}
            }
        }
    }

    pub fn join(&mut self, other: &Self) {
        self.dodge.extend(&other.dodge);
        self.free.extend(&other.free);
        self.reach.extend(&other.reach);
        self.stamina.extend(&other.stamina);
        self.hits += other.hits;
        self.damage += other.damage;
        self.stance += other.stance;
    }

    /// What it is like for someone who may not dodge in the ways that `rules` forbid.
    pub fn measured(mut self, rules: &[Rule]) -> Measured {
        let allowed = |way: Doing| !rules.iter().any(|rule| rule.forbids(way, None));
        let dodge = self.dodge.iter().filter(|(way, _)| allowed(*way));
        let mut dodge: Vec<Ticks> = dodge.map(|(_, length)| *length).collect();
        let most = |values: &mut Vec<f32>| {
            values.sort_unstable_by(|a, b| b.total_cmp(a));
            quarter(values)
        };
        let hits = self.hits.max(1) as f32;
        dodge.sort_unstable();
        self.free.sort_unstable();
        Measured {
            dodge: quarter(&dodge),
            free: quarter(&self.free),
            reach: most(&mut self.reach),
            stamina: most(&mut self.stamina).unwrap_or(0.),
            damage: self.damage / hits,
            stance: self.stance / hits,
            elsewhere: false,
        }
    }
}

/// What a move was like against other bosses, with its samples against each of them.
fn elsewhere(bosses: &[Samples], rules: &[Rule]) -> Measured {
    let mut all = Samples::default();
    for samples in bosses {
        all.join(samples);
    }
    // A large boss is hit from farther away than this one may be.
    let reach = bosses
        .iter()
        .filter_map(|one| one.clone().measured(rules).reach);
    Measured {
        reach: reach.min_by(f32::total_cmp),
        elsewhere: true,
        ..all.measured(rules)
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
    /// The stamina that it needs, which is what a quarter of the times took at
    /// least.
    pub stamina: f32,
    /// What it does on average when it hits.
    pub damage: f32,
    pub stance: f32,
    /// Whether it was only seen against other bosses, who can take more or less
    /// damage.
    pub elsewhere: bool,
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

    /// The first of these moments at which it can begin: it is over `length` after
    /// the opening began, so that the player can avoid what comes next, the boss is
    /// near enough and there is enough stamina.
    fn fits(self, length: Ticks, moments: &[Moment]) -> Option<Ticks> {
        let takes = self.until_dodge()?;
        let fits = |one: &&Moment| {
            let near = self
                .reach
                .zip(one.away)
                .is_none_or(|(reach, away)| away <= reach);
            near && one.stamina.is_none_or(|left| left > self.stamina)
        };
        let in_time = moments.iter().take_while(|one| one.after + takes <= length);
        in_time.into_iter().find(fits).map(|one| one.after)
    }
}

/// How things are at a moment of an opening.
#[derive(Clone, Copy, Debug)]
struct Moment {
    /// How long after the opening began.
    after: Ticks,
    /// Between the player and the boss, in metres.
    away: Option<f32>,
    stamina: Option<f32>,
}

/// The moments of an opening from `delay` after it began until `length`.
fn moments(delay: Ticks, length: Ticks) -> impl Iterator<Item = Ticks> {
    (delay..=length.min(delay + LONGEST)).step_by(STEP as usize)
}

/// The value that a quarter of all are at most as far as, in their order.
fn quarter<T: Copy>(ordered: &[T]) -> Option<T> {
    ordered.get(ordered.len().checked_sub(1)? / 4).copied()
}

/// What every move was measured to be like in all fights of the book, in any
/// category, for someone who plays by `rules`. Those that were never seen to hit this
/// boss are as they were against others.
pub fn measured(book: &Book, rules: &[Rule]) -> HashMap<Move, Measured> {
    let mut all: HashMap<&Move, Samples> = HashMap::new();
    for (one, samples) in book.entries.iter().flat_map(|entry| &entry.story.samples) {
        all.entry(one).or_default().join(samples);
    }
    let measured = |(one, samples): (&Move, Samples)| (one.clone(), samples.measured(rules));
    let mut all: HashMap<Move, Measured> = all.into_iter().map(measured).collect();
    for (one, bosses) in book.others.iter() {
        all.entry(one.clone())
            .or_insert_with(|| elsewhere(bosses, rules));
    }
    all
}

/// Something that the player can do and never did against this attack.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// The place of the version in [`Attack::versions`], `None` for an attack that
    /// was never met.
    pub version: Option<usize>,
    pub key: Key,
    /// When it would begin, after the attack did.
    pub start: Ticks,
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
    /// How often it hit the boss. Of none when it was never tried.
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
    /// Every punish in the uses in question, with the place of the use.
    fn done(&self, which: Which) -> impl Iterator<Item = (usize, Key, &Punish)> {
        let uses = self.uses.iter().enumerate();
        let uses = uses.filter(move |(_, one)| which.has(one));
        uses.flat_map(|(place, one)| {
            let counts = |done: &&Done| one.counts(done.punish.chain.at);
            one.punishes.iter().filter(counts).map(move |done| {
                let key = Key {
                    moves: done.is(),
                    place: done.punish.place.map(|place| one.part(place)),
                    parts: match done.punish.place {
                        Place::After => one.tried.threats.len(),
                        _ => 0,
                    },
                };
                (place, key, &done.punish)
            })
        })
    }

    /// The time a punish went best, as the place of the use and when it began: it hit
    /// the boss most, if possible without the player being hit.
    pub fn best(&self, which: Which, key: &Key) -> Option<(usize, Ticks)> {
        let same = self.done(which).filter(|(_, one, _)| one == key);
        let landed = same.filter(|(.., punish)| punish.hits > 0);
        let best = landed.max_by_key(|(.., punish)| (!punish.was_hit, punish.damage));
        best.map(|(place, _, punish)| (place, punish.chain.at))
    }

    /// What the player did to the boss in the uses in question, in no order.
    pub fn punishes(&self, which: Which, measured: &HashMap<Move, Measured>) -> Vec<Row> {
        type Found<'a> = Vec<(Ticks, &'a Punish)>;
        let mut found: HashMap<Key, Found> = HashMap::new();
        for (place, key, punish) in self.done(which) {
            let start = punish.chain.at.saturating_sub(self.uses[place].at);
            found.entry(key).or_default().push((start, punish));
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

    /// What the player never tried in the uses in question although it should fit, in
    /// no order. The damage is what it does when it hits.
    pub fn should_fit(&self, which: Which, measured: &HashMap<Move, Measured>) -> Vec<Row> {
        let tried: HashSet<Key> = self
            .punishes(which, measured)
            .into_iter()
            .map(|row| row.key)
            .collect();
        let mut seen = HashSet::new();
        let fits = self.fits.iter().filter(|fit| match which {
            Which::All => true,
            Which::Version(place) => fit.version == Some(place),
            Which::Interrupted => false,
        });
        fits.filter(|fit| !tried.contains(&fit.key) && seen.insert(&fit.key))
            .filter_map(|fit| {
                let measured = *measured.get(&fit.key.moves)?;
                Some(Row {
                    key: fit.key.clone(),
                    landed: Share::default(),
                    hit: Share::default(),
                    damage: measured.damage,
                    stance: measured.stance,
                    start: fit.start,
                    measured,
                })
            })
            .collect()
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
        let counts = |opening: &Opening| !one.attacked && one.counts(opening.from);
        let Some(opening) = one.opening.filter(counts) else {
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
        let hands = story.held(opening.from);
        if busy {
            continue;
        }
        let moments = moments(0, opening.length()).map(|after| Moment {
            after,
            away: story.distances.at(thing, opening.from + after),
            stamina: story.stamina.at(PLAYER, opening.from + after),
        });
        let moments: Vec<Moment> = moments.collect();
        one.missed = known.iter().any(|(with, move_)| {
            *with == hands && move_.fits(opening.length(), &moments).is_some()
        });
    }
}

/// How long after the last part the player usually begins to attack.
pub(super) fn delay<'a>(attacks: impl IntoIterator<Item = &'a Attack>) -> Ticks {
    let mut delays = Vec::new();
    for one in attacks.into_iter().flat_map(|attack| &attack.uses) {
        let Some(opening) = one.opening else {
            continue;
        };
        let first = one
            .punishes
            .iter()
            .find(|done| done.punish.place == Place::After);
        delays.extend(first.map(|done| done.punish.chain.at.saturating_sub(opening.from)));
    }
    if delays.len() < FEWEST {
        return ROLLED;
    }
    let middle = delays.len() / 2;
    *delays.select_nth_unstable(middle).1
}

/// Finds out what else the player could do about each version of an attack: every
/// move that hit someone before and has the time, before a part or after the last
/// one, when it begins `delay` after the part before or later. The boss has to be
/// near enough and stamina left at that moment in at least half of the uses. Nothing
/// that `rules` forbid.
pub(super) fn find_fits(
    attack: &mut Attack,
    book: &Book,
    form: &Form,
    (measured, rules): (&HashMap<Move, Measured>, &[Rule]),
    delay: Ticks,
) {
    let middle = |mut values: Vec<f32>| {
        let middle = values.len() / 2;
        (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f32::total_cmp).1)
    };
    let mut fits = Vec::new();
    let mut find = |version: Option<usize>, parts: &[Part], opening: Option<Ticks>| {
        let mut gaps = Vec::new();
        let mut from = 0;
        for part in parts {
            gaps.push((
                Place::Before(part.id),
                0,
                from,
                part.at.saturating_sub(from),
            ));
            from = from.max(part.until);
        }
        if let Some(opening) = opening.filter(|_| !parts.is_empty()) {
            gaps.push((Place::After, parts.len(), from, opening));
        }
        for (place, count, from, length) in gaps {
            let uses = || {
                let uses = attack.uses.iter().filter(|_| version.is_some());
                uses.filter(|one| one.version == version)
                    .map(|one| (one, &book.entries[one.entry].story))
            };
            let moments = moments(delay, length).map(|after| {
                let away = uses().filter_map(|(one, story)| {
                    let thing = story.uses[one.place].thing;
                    story.distances.at(thing, one.at + from + after)
                });
                let stamina = uses()
                    .filter_map(|(one, story)| story.stamina.at(PLAYER, one.at + from + after));
                Moment {
                    after,
                    away: middle(away.collect()),
                    stamina: middle(stamina.collect()),
                }
            });
            let moments: Vec<Moment> = moments.collect();
            let forbidden = |name: &str| {
                let mut rules = rules.iter();
                rules.any(|rule| rule.forbids(Doing::Attacking, Some(name)))
            };
            let anytime = |moves: &&Move| {
                let mut names = moves.names.iter();
                !names.any(|name| ANSWERS.contains(name) || forbidden(name))
            };
            for (moves, measured) in measured.iter().filter(|(moves, _)| anytime(moves)) {
                if let Some(after) = measured.fits(length, &moments) {
                    fits.push(Fit {
                        version,
                        key: Key {
                            moves: moves.clone(),
                            place,
                            parts: count,
                        },
                        start: from + after,
                    });
                }
            }
        }
    };
    if attack.uses.is_empty() {
        // Which of several can follow another isn't known, and so not when there is
        // an opening.
        let alone = attack.known.len() == 1;
        for known in attack.known.iter().copied() {
            let one = Attack {
                known: vec![known],
                ..Attack::default()
            };
            let (parts, _) = one.shown_threats(Which::All, form);
            let opening = one.shortest_possible(Which::All, form).filter(|_| alone);
            find(None, &parts, opening);
        }
    }
    for place in 0..attack.versions.len() {
        let which = Which::Version(place);
        let usual = attack.openings(which, None).usual().map(Usual::ticks);
        let opening = usual.or_else(|| attack.shortest_possible(which, form));
        find(Some(place), &attack.shown_threats(which, form).0, opening);
    }
    attack.fits = fits;
}
