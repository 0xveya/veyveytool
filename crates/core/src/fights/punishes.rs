//! What the player did about the openings of an attack.
use super::attacks::{Attack, Form, Left, Openings, Part, PartId, Which};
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
    openings::{Kind, Opening},
    player::{Chain, Doing, End},
    punishes::{Place, Punish},
    rules::Rule,
    share::{FEWEST, Share},
    weapons::Wielded,
};

/// How long after a part the player usually begins to attack when too few punishes
/// tell: about what is left of a roll through it.
const ROLLED: Ticks = 4_000_000;

/// Attacks that only work after something else: on a boss that is down, and right
/// after a block.
const ANSWERS: [&str; 2] = ["Critical hit", "Guard counter"];

/// How long the fastest attack takes while none is known.
const FASTEST: Ticks = 10_000_000;

/// How far apart the moments are at which a punish could begin, and for how long
/// after a part to look at them.
const STEP: Ticks = 2_000_000;
const LONGEST: Ticks = 60_000_000;

/// Attacks of the player in a row, with what they were done with.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Move {
    pub names: Vec<&'static str>,
    pub wielded: Wielded,
}

impl Move {
    /// Whether it only works after something else.
    fn is_answer(&self) -> bool {
        self.names.iter().any(|name| ANSWERS.contains(name))
    }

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
        let hits = self.hits.max(1) as f32;
        dodge.sort_unstable();
        self.free.sort_unstable();
        self.reach.sort_unstable_by(|a, b| b.total_cmp(a));
        self.stamina.sort_unstable_by(f32::total_cmp);
        Measured {
            dodge: quarter(&dodge),
            free: quarter(&self.free),
            reach: quarter(&self.reach),
            stamina: three_quarters(&self.stamina).unwrap_or(0.),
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

/// What a move was measured to be like. Where this says a quarter, it is the middle
/// one of fewer than four times, and the more careful one of two.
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

/// The value that a quarter of all come before, in their order. Of fewer than four it is
/// the middle one, because the first one can be an exception.
fn quarter<T: Copy>(ordered: &[T]) -> Option<T> {
    let place = match ordered.len() {
        few @ 0..4 => few / 2,
        many => many / 4,
    };
    ordered.get(place).copied()
}

/// The value that three quarters of all come before, in their order. Of fewer than four
/// it is the middle one as well, and the last one of two.
fn three_quarters<T: Copy>(ordered: &[T]) -> Option<T> {
    let place = match ordered.len() {
        few @ 0..4 => few / 2,
        many => many - 1 - many / 4,
    };
    ordered.get(place).copied()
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

/// A punish against one use, with what it was done with.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub wielded: Wielded,
    pub punish: Punish,
}

impl Done {
    fn is(&self) -> Move {
        Move {
            names: self.punish.chain.moves.clone(),
            wielded: self.wielded,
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
        (seconds > 0.).then_some(self.damage / seconds)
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

    /// The openings of one kind in the uses in question, as far as they count.
    pub fn openings(&self, which: Which, kind: Kind<PartId>) -> Openings {
        let mut found = Openings {
            kind,
            times: 0,
            all: Lengths::default(),
            attacked: Lengths::default(),
            waited: Lengths::default(),
            damage: 0.,
        };
        let mut used = 0;
        for one in self.uses.iter().filter(|one| which.has(one)) {
            let lefts = one.openings.iter().filter(|left| left.kind == kind);
            for left in lefts.filter(|left| one.counts(left.opening.from)) {
                let opening = left.opening;
                found.times += 1;
                if let (true, Some(landed)) = (left.attacked, left.landed) {
                    used += 1;
                    found.damage += landed as f32;
                }
                if opening.down {
                    continue;
                }
                let until = one.until.unwrap_or(opening.until).min(opening.until);
                let length = until - opening.from;
                let cut = opening.cut || until < opening.until;
                found.all.add(length, cut);
                if length > 0 {
                    let some = match left.attacked {
                        true => &mut found.attacked,
                        false => &mut found.waited,
                    };
                    some.add(length, cut);
                }
            }
        }
        found.damage /= used.max(1) as f32;
        found
    }

    /// Every kind of opening that the uses in question left, in the order in which they
    /// come: once the attack is over, at its `parts`, in blind spots, and with the boss's stance broken.
    /// Between two parts there is only one when the `fastest` attack usually fits, and
    /// through a part when one has worked before.
    pub fn kinds(&self, which: Which, parts: &[Part], fastest: Ticks) -> Vec<Openings> {
        let all = || self.uses.iter().flat_map(|one| &one.openings);
        let worked: HashSet<Kind<PartId>> = all()
            .filter(|left| left.worked)
            .map(|left| left.kind)
            .collect();
        let place = |id: PartId| parts.iter().position(|part| part.id == id);
        let order = |kind: &Kind<PartId>| match *kind {
            Kind::After => (0, None, None),
            Kind::Through(first, last) => (1, place(first), place(last)),
            Kind::Between(before, after) => (1, place(before), place(after)),
            Kind::BlindSpot(_) => (2, None, None),
            Kind::StanceBreak => (3, None, None),
        };
        let kinds: HashSet<Kind<PartId>> = all().map(|left| left.kind).collect();
        let mut kinds: Vec<_> = kinds.intersection(&worked).copied().collect();
        kinds.sort_unstable_by_key(|kind| (order(kind), *kind));
        let openings = kinds.into_iter().map(|kind| self.openings(which, kind));
        let fits = |openings: &Openings| match openings.kind {
            Kind::Between(..) => {
                let usual = openings.all.usual();
                usual.is_some_and(|usual| usual.ticks() >= fastest)
            }
            _ => openings.times > 0,
        };
        openings.filter(fits).collect()
    }

    /// How long the openings were that the boss left after the uses in question, whether
    /// or not it counts what the player did then.
    pub fn left_openings(&self, which: Which) -> Lengths {
        let mut lengths = Lengths::default();
        let uses = self.uses.iter().filter(|one| which.has(one));
        let openings = uses.filter_map(|one| Some(one.after()?.opening));
        for opening in openings.filter(|opening| !opening.down) {
            lengths.add(opening.length(), opening.cut);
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
    let mut known: Vec<(Wielded, Measured)> = Vec::new();
    for done in attack.uses.iter().flat_map(|one| &one.punishes) {
        let after = done.punish.place == Place::After && done.punish.hits > 0;
        if let Some(measured) = measured.get(&done.is()).filter(|_| after)
            && !known.contains(&(done.wielded, *measured))
        {
            known.push((done.wielded, *measured));
        }
    }
    for one in &mut attack.uses {
        // Nobody waits on the ground.
        let waited = |left: &&Left| !left.attacked && !left.opening.down;
        let Some(left) = one.after().filter(waited) else {
            continue;
        };
        let opening = left.opening;
        if !one.counts(opening.from) {
            continue;
        }
        let opening = Opening {
            until: one.until.unwrap_or(opening.until).min(opening.until),
            ..opening
        };
        let story: &Arc<_> = &book.entries[one.entry].story;
        let thing = story.uses[one.place].thing;
        let busy = (story.player).did(Doing::UsingItem, opening.from, opening.until);
        let held = story.held(opening.from);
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
            held.is_ready(*with) && move_.fits(opening.length(), &moments).is_some()
        });
    }
}

/// How long the fastest attack takes that hit a boss after or during one of these, out of
/// what was `measured`.
pub(super) fn fastest<'a>(
    attacks: impl IntoIterator<Item = &'a Attack>,
    measured: &HashMap<Move, Measured>,
) -> Ticks {
    let uses = attacks.into_iter().flat_map(|attack| &attack.uses);
    let done = uses.flat_map(|one| &one.punishes).map(Done::is);
    let anytime = done.filter(|one| !one.is_answer());
    let takes = anytime.filter_map(|one| measured.get(&one)?.until_dodge());
    takes.min().unwrap_or(FASTEST)
}

/// How long after the last part the player usually begins to attack.
pub(super) fn delay<'a>(attacks: impl IntoIterator<Item = &'a Attack>) -> Ticks {
    let mut delays = Vec::new();
    for one in attacks.into_iter().flat_map(|attack| &attack.uses) {
        let after = one.after().map(|left| left.opening);
        let Some(opening) = after.filter(|opening| one.counts(opening.from)) else {
            continue;
        };
        let first = one
            .punishes
            .iter()
            .find(|done| done.punish.place == Place::After && one.counts(done.punish.chain.at));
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
/// that `rules` forbid, and nothing next to a part that only showed when it hit, because
/// it can come at other times too.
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
        let mut known = true;
        for part in parts {
            if known && part.known {
                gaps.push((
                    Place::Before(part.id),
                    0,
                    from,
                    part.at.saturating_sub(from),
                ));
            }
            known = part.known;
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
            let forbidden = |name: &&str| {
                let mut rules = rules.iter();
                rules.any(|rule| rule.forbids(Doing::Attacking, Some(name)))
            };
            let anytime = |moves: &&Move| !moves.is_answer() && !moves.names.iter().any(forbidden);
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
        let usual = attack.left_openings(which).usual().map(Usual::ticks);
        let opening = usual.or_else(|| attack.shortest_possible(which, form));
        find(Some(place), &attack.shown_threats(which, form).0, opening);
    }
    attack.fits = fits;
}

#[cfg(test)]
mod tests {
    use super::{quarter, three_quarters};

    #[test]
    fn one_quick_time_out_of_a_few_is_an_exception() {
        assert_eq!(quarter::<u8>(&[]), None);
        assert_eq!(quarter(&[10]), Some(10));
        assert_eq!(quarter(&[10, 20]), Some(20));
        assert_eq!(quarter(&[10, 20, 30]), Some(20));
        // From here on a quarter of them are quicker.
        assert_eq!(quarter(&[10, 20, 30, 40]), Some(20));
        assert_eq!(quarter(&[1, 2, 3, 4, 5, 6, 7, 8]), Some(3));
        // The other way around, two times don't make it lower than either was.
        assert_eq!(three_quarters(&[10, 20]), Some(20));
        assert_eq!(three_quarters(&[10, 20, 30]), Some(20));
        assert_eq!(three_quarters(&[1, 2, 3, 4, 5, 6, 7, 8]), Some(6));
    }
}
