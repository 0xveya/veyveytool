//! What came of each attack of a boss by itself, wherever in a combo it was.
use super::{
    Form, Fought,
    replies::{Came, During, Recovery, Reply, replies},
    told_by,
};
use crate::fights::{
    book::{Book, Combo, Entry},
    scope::Scope,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attacks::{SAME_PART, Threat, Window},
    gaps::Near,
    player::{Did, Doing, History},
    rules::Rule,
    share::{FEWEST, Share},
    uses::{Played, attack},
};

const SECOND: f32 = 10_000_000.;
/// What hits the player interrupts them within the same frame, so what they were doing is
/// looked up this much earlier.
const BEFORE: Ticks = 200_000;
/// Something that takes a while has to go on for this long while a blow can land to be what
/// the player did about it.
const NOTABLE: Ticks = 500_000;
/// Ticks of the same attack this close together are one hit.
const SAME_HIT: Ticks = 10_000_000;

/// An attack of a boss with every time that it came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Single {
    /// What it is told by: the number of its animation, which is the same in every phase, or
    /// the whole animation for a version that is something else to avoid.
    pub number: i32,
    /// What tells it from other versions of it. `None` when it is the only one.
    pub version: Option<Version>,
    /// In the order in which they come.
    pub blows: Vec<Blow>,
    /// Those that count, oldest first. Empty for an attack that only the game's files have.
    pub tries: Vec<Try>,
    /// Those that would count, but the boss did something else before they could hit.
    pub broken: Vec<Try>,
    /// What the player did to the boss after one of them began.
    pub replies: Vec<Reply>,
    /// How many of the tries hit the player.
    pub hit: Share,
    /// How many attempts it made fail.
    pub ended: usize,
}

/// What tells one version of an attack from the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Version {
    /// It came in these phases, by their places in [`Book::phases`], and no other version did.
    Phases(Vec<usize>),
    /// Several came in the same phase, so only its animation does.
    Animation,
}

/// One of the times that an attack can hit, which the player has to avoid on its own. A swing
/// and something that is shot are one when they get to the player together.
#[derive(Clone, Debug, PartialEq)]
pub struct Blow {
    /// The stretches in which it can hit, in seconds of the animation. There are two when a
    /// swing and something that is shot come shortly after each other. What is shot has the
    /// time at which it usually gets to the player. Empty without the game's files.
    pub when: Vec<(f32, f32)>,
    /// How many tries it was the first to hit in.
    pub hits: usize,
}

/// One time that an attack came.
#[derive(Clone, Debug, PartialEq)]
pub struct Try {
    /// The number of the fight in the store, the place of the use in its story, and that of
    /// the attack in [`Tried::attacks`](veyveytool_fights::attacks::Tried::attacks).
    pub fight: i64,
    pub place: usize,
    pub nth: usize,
    /// The number of its animation in the phase in which it came, and how many parts that has.
    animation: (usize, i32),
    /// When its animation is at 0, even if it began later in there.
    pub zero: Ticks,
    /// When the boss did something else.
    pub until: Ticks,
    /// When nothing of it could hit anymore either. What it shot can still fly after `until`.
    pub over: Ticks,
    /// What the player was doing at each blow that came out, in order up to the first one
    /// that hit them.
    pub steps: Vec<Step>,
    /// The place of the blow that hit them first, and when that was.
    pub hit: Option<usize>,
    pub landed: Option<Ticks>,
    pub fair: Fair,
    /// Whether it made the attempt fail.
    pub ended: bool,
    /// Whether the player attacked during or after it, also with a weapon that isn't in
    /// question.
    pub answered: bool,
    start: Start,
}

/// What the player was doing when a blow came.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    /// The place of the blow in [`Single::blows`].
    pub blow: usize,
    pub what: What,
    /// When they began it and did something else, in seconds of the attack's animation.
    pub from: f32,
    pub until: f32,
    pub hit: bool,
    /// How close it came, as far as that was worked out.
    pub near: Option<Near>,
}

/// A try in which an attack missed the player, to compare with one in which it hit them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rival {
    /// Its place in [`Single::tries`].
    pub place: usize,
    /// Whether they did the same at every blow before the one that hit.
    pub is_same: bool,
    /// How close that one came to them this time.
    pub near: Option<Near>,
}

/// Something the player does, apart by the attack that it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct What {
    pub doing: Doing,
    name: Option<&'static str>,
}

/// Whether a try tells how well something works that the rules allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fair {
    /// The player wasn't hit by anything else and did nothing forbidden in this combo until
    /// then, nor in the one before.
    Clean,
    /// They were or did, but another try that was clean began just like it.
    Alike,
    /// They were or did, so they may only have been there because of it.
    Unlike,
    /// They did something forbidden during the attack.
    Forbidden,
    /// Something else hit them during the attack.
    Struck,
}

/// Where the player was when an attack began and what kept them busy.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Start {
    /// Their distance from the boss in metres, and the direction from where it faced in
    /// radians.
    spot: Option<(f32, f32)>,
    busy: Option<Doing>,
}

/// The tries in which the player did the same at a blow.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// `None` for those in which that blow never came, but a later one did. Another phase can
    /// have blows of its own, and what was shot can land after the boss was stopped.
    pub what: Option<What>,
    /// Their places in [`Single::tries`].
    pub tries: Vec<usize>,
    pub hits: usize,
    /// When they usually began it and did something else, in seconds of the animation.
    pub when: Option<(f32, f32)>,
}

impl What {
    pub(super) fn of(did: &Did) -> Self {
        Self {
            doing: did.doing,
            name: did.name.filter(|_| did.doing.is_timed()),
        }
    }

    pub fn name(self) -> &'static str {
        self.name.unwrap_or(self.doing.name())
    }
}

impl Fair {
    /// Whether it says something about what the player did.
    pub fn counts(self) -> bool {
        matches!(self, Self::Clean | Self::Alike)
    }
}

impl Start {
    /// Whether nothing that matters was different.
    fn is_like(self, other: Self) -> bool {
        const NEAR: f32 = 1.;
        const TURNED: f32 = 30.;
        let (Some((away, side)), Some((other_away, other_side))) = (self.spot, other.spot) else {
            return false;
        };
        let turned = (side - other_side).rem_euclid(std::f32::consts::TAU);
        let turned = turned.min(std::f32::consts::TAU - turned);
        // Right at the boss a step is a large turn.
        let is_there = turned <= TURNED.to_radians() || away.max(other_away) < NEAR;
        self.busy == other.busy && (away - other_away).abs() <= NEAR && is_there
    }
}

impl Single {
    /// What the player did about the blow after those of `way`, of the tries that count and
    /// in which they did that before. The most common comes first.
    pub fn rows(&self, way: &[Option<What>]) -> Vec<Row> {
        let next = way.len();
        let mut rows: BTreeMap<Option<What>, Vec<(usize, Option<&Step>)>> = BTreeMap::new();
        for (place, one) in self.tries.iter().enumerate() {
            let step = |blow| one.steps.iter().find(|step| step.blow == blow);
            let what = |blow| step(blow).map(|step| step.what);
            // The boss can stop, or the player was hit before.
            let is_over = one.steps.last().is_none_or(|last| last.blow < next);
            if is_over || !one.fair.counts() || !(0..next).map(what).eq(way.iter().copied()) {
                continue;
            }
            rows.entry(what(next))
                .or_default()
                .push((place, step(next)));
        }
        let rows = rows.into_iter().map(|(what, tries)| {
            let steps = || tries.iter().filter_map(|(_, step)| *step);
            let mut times: Vec<_> = steps().map(|step| (step.from, step.until)).collect();
            Row {
                what,
                tries: tries.iter().map(|(place, _)| *place).collect(),
                hits: steps().filter(|step| step.hit).count(),
                when: (!times.is_empty()).then(|| middle(&mut times)),
            }
        });
        let mut rows: Vec<Row> = rows.collect();
        rows.sort_by_key(|row| (Reverse(row.tries.len()), row.what.is_none()));
        rows
    }

    /// The tries that show how one could have gone that hit the player: those that count, began
    /// just like it and hit nowhere. Empty when nothing is known about the start.
    pub fn rivals(&self, hit: &Try) -> Vec<Rival> {
        let Some(blow) = hit.hit else {
            return Vec::new();
        };
        let earlier = |one: &Try| -> Vec<(usize, What)> {
            let steps = one.steps.iter().take_while(|step| step.blow < blow);
            steps.map(|step| (step.blow, step.what)).collect()
        };
        let before = earlier(hit);
        let tries = self.tries.iter().enumerate();
        // In another phase the boss can move differently.
        let like = tries.filter(|(_, one)| {
            one.hit.is_none()
                && one.fair.counts()
                && one.animation == hit.animation
                && one.start.is_like(hit.start)
        });
        let rivals = like.filter_map(|(place, one)| {
            // The boss can stop before that blow.
            let step = one.steps.iter().find(|step| step.blow == blow)?;
            Some(Rival {
                place,
                is_same: earlier(one) == before,
                near: step.near,
            })
        });
        rivals.collect()
    }

    /// How far away from the boss the player usually was when it began, in metres.
    pub fn away(&self) -> Option<f32> {
        let tries = self.tries.iter().chain(&self.broken);
        let mut away: Vec<f32> = tries.filter_map(|one| Some(one.start.spot?.0)).collect();
        away.sort_by(f32::total_cmp);
        away.get(away.len() / 2).copied()
    }

    /// The number of its animation in the phase in which the most of it can hit, out of those
    /// in which it came. Of several it is the one in which it came the most.
    pub fn fullest(&self) -> i32 {
        let mut counts: BTreeMap<(usize, i32), usize> = BTreeMap::new();
        for one in self.tries.iter().chain(&self.broken) {
            *counts.entry(one.animation).or_default() += 1;
        }
        let versions = counts.into_iter().rev();
        let fullest = versions.max_by_key(|((parts, _), count)| (*parts, *count));
        fullest.map_or(self.number, |((_, animation), _)| animation)
    }

    /// How often the player was hit in the tries that are `fair` in this way.
    pub fn share(&self, fair: Fair) -> Share {
        let mut share = Share::default();
        for one in self.tries.iter().filter(|one| one.fair == fair) {
            share.add(one.hit.is_some());
        }
        share
    }

    /// The blow that most hits came from, when there are several and it stands out.
    pub fn mostly(&self) -> Option<usize> {
        const MOST: f32 = 0.6;
        let hits = self.blows.iter().map(|blow| blow.hits);
        let share = |some| Share {
            some,
            all: self.hit.some,
        };
        let is_most = |hits| share(hits).share() >= Some(MOST);
        let found = hits.clone().position(is_most);
        found.filter(|_| self.blows.len() > 1)
    }
}

/// The one in the middle by when it began.
fn middle(times: &mut [(f32, f32)]) -> (f32, f32) {
    let middle = times.len() / 2;
    *times
        .select_nth_unstable_by(middle, |a, b| a.0.total_cmp(&b.0))
        .1
}

/// The attacks of one form of the boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Singles {
    /// By their numbers.
    pub attacks: Vec<Single>,
    /// The number of every version of the attacks that have several with what tells it apart,
    /// also of those that don't come in the phase in question.
    pub versions: Vec<(i32, Version)>,
    /// How often the player was hit by something that is none of them.
    pub others: usize,
}

impl Singles {
    /// The number of the animation that shows an attack best, see [`Single::fullest`].
    pub fn fullest(&self, number: i32) -> i32 {
        let attack = self.attacks.iter().find(|one| one.number == number);
        attack.map_or(number, Single::fullest)
    }

    /// The other versions of an attack.
    pub fn others(&self, number: i32) -> impl Iterator<Item = &(i32, Version)> {
        let versions = self.versions.iter();
        versions.filter(move |(other, _)| *other != number && attack(*other) == attack(number))
    }

    /// The version of the attack with this number that comes in a phase.
    pub fn in_phase(&self, number: i32, phase: usize) -> i32 {
        let mut all = self.attacks.iter();
        let version = all.find(|one| match &one.version {
            Some(Version::Phases(phases)) => {
                attack(one.number) == Some(number) && phases.contains(&phase)
            }
            _ => false,
        });
        version.map_or(number, |one| one.number)
    }
}

/// Tells the versions of each attack apart. `seen` has the phases in which each came, in all
/// fights. Leaves out those that don't come in the phase in question, and returns all of them.
fn tell_versions(
    attacks: &mut BTreeMap<i32, Single>,
    seen: &BTreeMap<i32, BTreeSet<usize>>,
    phase: Option<usize>,
) -> Vec<(i32, Version)> {
    let mut told = Vec::new();
    let mut versions: BTreeMap<Option<i32>, Vec<i32>> = BTreeMap::new();
    for number in seen.keys() {
        versions.entry(attack(*number)).or_default().push(*number);
    }
    for all in versions.values().filter(|all| all.len() > 1) {
        let phases = all.iter().map(|number| seen[number].len());
        let different: BTreeSet<usize> = all.iter().flat_map(|one| &seen[one]).copied().collect();
        let by_phase = phases.sum::<usize>() == different.len();
        for number in all {
            let phases = &seen[number];
            let version = match by_phase {
                true => Version::Phases(phases.iter().copied().collect()),
                false => Version::Animation,
            };
            if by_phase && phase.is_some_and(|phase| !phases.contains(&phase)) {
                attacks.remove(number);
            } else if let Some(single) = attacks.get_mut(number) {
                single.version = Some(version.clone());
            }
            told.push((*number, version));
        }
    }
    told
}

/// Those of every form in what `scope` has and of the `known` ones, by its NPC parameter.
/// `rules` are what the player may not do.
pub(super) fn singles(
    book: &Book,
    fights: &[Fought],
    scope: &Scope,
    (forms, known): (&HashMap<u32, Arc<Form>>, &BTreeSet<u32>),
    rules: &[Rule],
) -> HashMap<u32, Singles> {
    let known = known.iter().map(|param| (*param, BTreeMap::new()));
    let mut found: HashMap<u32, BTreeMap<i32, Single>> = known.collect();
    let mut pieces: HashMap<(u32, i32), Vec<Piece>> = HashMap::new();
    let mut others: HashMap<u32, usize> = HashMap::new();
    let mut seen: HashMap<u32, BTreeMap<i32, BTreeSet<usize>>> = HashMap::new();
    let recovery = Recovery::new(book, rules);
    for fight in fights {
        let mut came: Vec<Came> = Vec::new();
        for param in fight.bosses.values() {
            found.entry(*param).or_default();
        }
        let until = scope.filters.until(fight.entry);
        let bad = Bad::new(fight.entry, rules);
        let uses = fight.entry.story.uses.iter().enumerate();
        for (place, one) in uses.clone() {
            let Some(&param) = fight.bosses.get(&one.thing) else {
                continue;
            };
            let earlier = fight.entry.story.uses[..place].iter();
            let before = earlier.rev().find(|before| before.thing == one.thing);
            let before = before.map_or(0, |before| before.at);
            for (nth, played) in fight.tried[place].attacks.iter().enumerate() {
                let threats = || {
                    let threats = fight.tried[place].threats.iter();
                    threats.filter(move |threat| threat.attack == nth)
                };
                let has_come = threats().next().is_some();
                let form = forms.get(&param).map(Arc::as_ref);
                let moves = form.and_then(|form| form.moves.as_ref());
                let parts = moves.and_then(|moves| moves.parts(played.id));
                let can_hit = has_come || parts.is_some_and(|parts| !parts.is_empty());
                let Some(number) = told_by(form, played.id).filter(|_| can_hit) else {
                    continue;
                };
                let phases = seen.entry(param).or_default().entry(number).or_default();
                phases.insert(fight.entry.phase(played.at));
                let all = found.entry(param).or_default();
                let single = all.entry(number).or_insert_with(|| Single {
                    number,
                    ..Single::default()
                });
                let counts = scope.has(fight.place, fight.entry, one.thing, played.at)
                    && until.is_some_and(|until| played.at <= until);
                let during = match has_come {
                    true => During::Try(single.tries.len()),
                    false => During::Broken(single.broken.len()),
                };
                came.push(Came {
                    thing: one.thing,
                    at: played.at,
                    place,
                    nth,
                    number,
                    listed: counts.then_some((param, during)),
                });
                if !counts {
                    continue;
                }
                let count = parts.map_or(0, <[Window]>::len);
                let mut one = fight.one((place, nth), (played, count), before, &bad);
                if !has_come {
                    single.broken.push(one);
                    continue;
                }
                let pieces = pieces.entry((param, number)).or_insert_with(|| {
                    let mut pieces = Vec::new();
                    Piece::places(&mut pieces, moves.and_then(|moves| moves.parts(number)));
                    pieces
                });
                let places = Piece::places(pieces, parts);
                one.renumber(&places);
                let shot = threats().filter(|threat| !threat.is_melee && threat.could_hit());
                for threat in shot {
                    let (from, until) = threat.span();
                    let span = (one.seconds(from), one.seconds(until));
                    if let Some(place) = places.get(threat.part) {
                        pieces[*place].landed.push(span);
                    }
                }
                single.ended += usize::from(one.ended);
                single.tries.push(one);
            }
        }
        came.sort_by_key(|one| one.at);
        let counts = |combo: &Combo| {
            scope.filters.has_wielded(combo.wielded)
                && until.is_some_and(|until| combo.chain.at <= until)
        };
        for answered in replies((fight, forms), &came, &recovery, &bad, counts) {
            let all = found.entry(answered.param).or_default();
            let Some(single) = all.get_mut(&answered.number) else {
                continue;
            };
            if let During::Try(place) = answered.during {
                single.tries[place].answered = true;
            }
            single.replies.extend(answered.reply);
        }
        for param in fight.others(scope) {
            *others.entry(param).or_default() += 1;
        }
    }
    let lists = found.into_iter().map(|(param, mut attacks)| {
        let form = forms.get(&param);
        for number in form.into_iter().flat_map(|form| can_hit(form)) {
            // Another version of it can have come.
            if !attacks.keys().any(|other| attack(*other) == Some(number)) {
                let single = Single {
                    number,
                    ..Single::default()
                };
                attacks.insert(number, single);
            }
        }
        let seen = seen.get(&param);
        let versions = seen.map(|seen| tell_versions(&mut attacks, seen, scope.phase));
        for (number, single) in &mut attacks {
            let moves = form.and_then(|form| form.moves.as_ref());
            let mut pieces = pieces.remove(&(param, *number)).unwrap_or_default();
            Piece::places(&mut pieces, moves.and_then(|moves| moves.parts(*number)));
            let (whens, places) = blows(&mut pieces);
            for one in &mut single.tries {
                one.order(&places);
                single.hit.add(one.hit.is_some());
            }
            let hits = |place: usize| {
                let hit = single.tries.iter().filter_map(|one| one.hit);
                hit.filter(|blow| *blow == place).count()
            };
            let blow = |place: usize| Blow {
                when: whens.get(place).cloned().unwrap_or_default(),
                hits: hits(place),
            };
            single.blows = (0..whens.len().max(1)).map(blow).collect();
            find_alike(&mut single.tries, &mut single.broken);
        }
        let singles = Singles {
            attacks: attacks.into_values().collect(),
            versions: versions.unwrap_or_default(),
            others: others.remove(&param).unwrap_or_default(),
        };
        (param, singles)
    });
    lists.collect()
}

/// A part of an attack in any phase. The same attack can shoot something in one phase only, so
/// its swings are matched by their order and so is what it shoots.
struct Piece {
    is_melee: bool,
    nth: usize,
    /// When it comes out, in seconds of the animation.
    window: (f32, f32),
    /// When it got to the player each time, if it was shot and they weren't too far away.
    landed: Vec<(f32, f32)>,
}

impl Piece {
    /// Where each part of an attack is in `known`, which gets those that are new.
    fn places(known: &mut Vec<Self>, parts: Option<&[Window]>) -> Vec<usize> {
        let mut seen = [0; 2];
        let parts = parts.into_iter().flatten().map(|part| {
            let nth = seen[usize::from(part.is_melee)];
            seen[usize::from(part.is_melee)] += 1;
            let same = |one: &Self| (one.is_melee, one.nth) == (part.is_melee, nth);
            known.iter().position(same).unwrap_or_else(|| {
                known.push(Self {
                    is_melee: part.is_melee,
                    nth,
                    window: (part.from, part.until),
                    landed: Vec::new(),
                });
                known.len() - 1
            })
        });
        parts.collect()
    }
}

/// When each blow of an attack comes, and which of them each of its pieces belongs to.
fn blows(pieces: &mut [Piece]) -> (Vec<Vec<(f32, f32)>>, Vec<usize>) {
    /// Stretches that are at most a frame apart are one.
    const FRAME: f32 = 0.034;
    let mut places = vec![0; pieces.len().max(1)];
    let parts = pieces.iter_mut().enumerate().map(|(part, piece)| {
        let landed = (!piece.landed.is_empty()).then(|| middle(&mut piece.landed));
        (part, piece.is_melee, landed.unwrap_or(piece.window))
    });
    let mut parts: Vec<_> = parts.collect();
    // What was shot can get there after something that came out later.
    parts.sort_by(|(.., a), (.., b)| a.0.total_cmp(&b.0));
    let mut blows: Vec<Vec<(f32, f32)>> = Vec::new();
    // The only part of the last blow so far: whether it is melee, and when it comes.
    let mut alone: Option<(bool, (f32, f32))> = None;
    for (part, is_melee, (from, until)) in parts {
        let same = alone.filter(|(other, last)| {
            *other != is_melee && (from - last.0 <= SAME_PART || from <= last.1)
        });
        match (blows.last_mut(), same) {
            (Some(blow), Some((_, last))) => {
                match from - last.1 <= FRAME {
                    true => blow[0].1 = last.1.max(until),
                    false => blow.push((from, until)),
                }
                alone = None;
            }
            _ => {
                blows.push(vec![(from, until)]);
                alone = Some((is_melee, (from, until)));
            }
        }
        places[part] = blows.len() - 1;
    }
    (blows, places)
}

/// Whether what a part shot got to the player after it had come out.
pub(super) fn is_shot(threat: &Threat) -> bool {
    threat.span().0 > threat.until
}

/// The attacks of its acts that can hit.
fn can_hit(form: &Form) -> BTreeSet<i32> {
    let known = form.acts.values().flatten();
    let known = known.filter(|animation| {
        let parts = form.moves.as_ref().map(|moves| moves.parts(**animation));
        parts.is_none_or(|parts| parts.is_some_and(|parts| !parts.is_empty()))
    });
    known.filter_map(|animation| attack(*animation)).collect()
}

/// Finds the tries that began just like a clean one.
fn find_alike(tries: &mut [Try], broken: &mut [Try]) {
    let clean = tries.iter().chain(&*broken);
    let clean = clean.filter(|one| one.fair == Fair::Clean);
    let clean: Vec<Start> = clean.map(|one| one.start).collect();
    let all = tries.iter_mut().chain(broken);
    for one in all.filter(|one| one.fair == Fair::Unlike) {
        if clean.iter().any(|start| start.is_like(one.start)) {
            one.fair = Fair::Alike;
        }
    }
}

/// What makes the tries after it unfair, by when it happened.
pub(super) struct Bad {
    /// Something forbidden that the player did.
    pub forbidden: Vec<Ticks>,
    /// They were hit, one for each time in [`Story::taken`](crate::fights::book::Story::taken).
    pub hit: Vec<Ticks>,
}

impl Bad {
    fn new(entry: &Entry, rules: &[Rule]) -> Self {
        let did = entry.story.player.all().iter();
        let forbids = |did: &&Did| rules.iter().any(|rule| rule.forbids(did.doing, did.name));
        Self {
            forbidden: did.filter(forbids).map(|did| did.at).collect(),
            hit: entry.story.taken().map(|(at, _)| at).collect(),
        }
    }

    pub fn any(times: &[Ticks], from: Ticks, until: Ticks) -> bool {
        times.partition_point(|at| *at < from) < times.partition_point(|at| *at < until)
    }

    pub fn has_any(&self, from: Ticks, until: Ticks) -> bool {
        Self::any(&self.forbidden, from, until) || Self::any(&self.hit, from, until)
    }
}

impl Try {
    /// Goes by the pieces of the attack from now on. `places` has the one of each part.
    fn renumber(&mut self, places: &[usize]) {
        let blows = self.steps.iter_mut().map(|step| &mut step.blow);
        for blow in blows.chain(&mut self.hit) {
            *blow = places.get(*blow).copied().unwrap_or_default();
        }
    }

    /// Puts the steps in the order of the blows when `places` has the blow of each piece of the
    /// attack, with one step for each, and leaves out what followed the first hit.
    fn order(&mut self, places: &[usize]) {
        // Of two pieces that come together, the one that hit first tells what the player did,
        // or else one that they did something about.
        let hit = self.hit;
        let rank = |step: &Step| (Some(step.blow) != hit, !step.what.doing.is_timed());
        self.steps
            .sort_by_key(|step| (places[step.blow], rank(step)));
        self.hit = hit.map(|piece| places[piece]);
        for step in &mut self.steps {
            step.blow = places[step.blow];
            // Another one can hit them as well, after that.
            step.hit &= Some(step.blow) == self.hit;
        }
        self.steps.dedup_by(|other, step| {
            let is_same = other.blow == step.blow;
            if is_same {
                // It is only known for the swing.
                step.near = step.near.or(other.near);
            }
            is_same
        });
        if let Some(hit) = self.hit {
            self.steps.retain(|step| step.blow <= hit);
        }
    }

    /// Seconds into the animation at some moment. Negative before it began.
    pub fn seconds(&self, at: Ticks) -> f32 {
        since(self.zero, at)
    }
}

fn since(zero: Ticks, at: Ticks) -> f32 {
    (at as f64 - zero as f64) as f32 / SECOND
}

impl Fought<'_> {
    /// What came of one attack, by the place of its use and its own in there. It comes with how
    /// many parts it has. `before` is when the combo before it began.
    fn one(
        &self,
        (place, nth): (usize, usize),
        (played, parts): (&Played, usize),
        before: Ticks,
        bad: &Bad,
    ) -> Try {
        let story = &self.entry.story;
        let tried = &self.tried[place];
        let thing = story.uses[place].thing;
        let zero = played.zero();
        let until = story.uses[place].over(played);
        let threats = || tried.threats.iter().filter(|threat| threat.attack == nth);
        let steps = threats().filter_map(|threat| step(&story.player, threat, (zero, until)));
        // Nothing that the player does after it matters.
        let hits = threats().filter_map(|threat| Some((threat.hit?.at, threat.part)));
        let hit = hits.min();
        let over = threats().map(|threat| threat.span().1).max();
        let over = hit.map(|(at, _)| at).or(over).unwrap_or(until);
        let shots = threats().filter(|threat| !threat.is_melee);
        let shots = shots.map(|threat| threat.span().1.max(threat.when()));
        let deadly = self.entry.blame.failed();
        let is_deadly = |struck: &&(usize, Option<usize>)| Some(struck.0) == deadly;
        let deadly = tried.struck.iter().find(is_deadly);
        let deadly = deadly.and_then(|(_, threat)| Some(&tried.threats[(*threat)?]));
        let struck: Vec<usize> = tried
            .struck
            .iter()
            .filter(|(_, threat)| threat.is_some_and(|one| tried.threats[one].attack == nth))
            .map(|(hit, _)| *hit)
            .collect();
        let mut others = bad.hit.iter().enumerate();
        let is_struck =
            others.any(|(hit, at)| (played.at..over).contains(at) && !struck.contains(&hit));
        let spot = story.distances.at(thing, played.at);
        let now = story.player.at(played.at).map(|did| did.doing);
        Try {
            fight: self.entry.id,
            place,
            nth,
            animation: (parts, played.id),
            zero,
            until,
            over: shots.fold(until, Ticks::max),
            steps: steps.collect(),
            hit: hit.map(|(_, part)| part),
            landed: hit.map(|(at, _)| at),
            fair: if Bad::any(&bad.forbidden, played.at, over) {
                Fair::Forbidden
            } else if is_struck {
                Fair::Struck
            } else if bad.has_any(before, played.at) {
                Fair::Unlike
            } else {
                Fair::Clean
            },
            ended: deadly.is_some_and(|threat| threat.attack == nth),
            answered: false,
            start: Start {
                spot: spot.zip(story.angles.at(thing, played.at)),
                busy: now.filter(|doing| doing.is_timed()),
            },
        }
    }

    /// The NPC parameter of a boss for each time that something hit the player that was none
    /// of the attacks. For what belongs to nobody it is that of the last one that attacked.
    fn others(&self, scope: &Scope) -> Vec<u32> {
        let (entry, story) = (self.entry, &self.entry.story);
        let known = self.tried.iter().flat_map(|tried| &tried.struck);
        let known: BTreeSet<usize> = known
            .filter_map(|(nth, threat)| threat.map(|_| *nth))
            .collect();
        let mut last: HashMap<(Option<u32>, u32), Ticks> = HashMap::new();
        let mut found = Vec::new();
        for (nth, (at, contact)) in story.taken().enumerate() {
            if known.contains(&nth) {
                continue;
            }
            let before = last.insert((contact.attacker, contact.attack), at);
            if before.is_some_and(|before| at - before <= SAME_HIT) {
                continue;
            }
            let begun = story.uses.partition_point(|one| one.at <= at);
            let attacker = story.uses[..begun].last().map(|one| one.thing);
            let attacker = contact
                .attacker
                .filter(|who| self.bosses.contains_key(who))
                .or(attacker);
            if let Some(param) = attacker.and_then(|who| self.bosses.get(&who))
                && scope.has_hit(self.place, entry, at)
            {
                found.push(*param);
            }
        }
        found
    }
}

/// What the player was doing when a blow came: at the moment that it hit them, or else what
/// went on for most of the time in which it could. Walking and the like is only it when they
/// did nothing else. `zero` is when the animation of the attack began and `until` when the
/// boss did something else.
fn step(player: &History, threat: &Threat, (zero, over): (Ticks, Ticks)) -> Option<Step> {
    // What was shot can land after that.
    let over = over.max(threat.span().1);
    let did = player.all();
    let ends = |place: usize| did.get(place + 1).map_or(Ticks::MAX, |next| next.at);
    let place = match threat.hit {
        Some(hit) => {
            let at = hit.at.saturating_sub(BEFORE);
            did.partition_point(|did| did.at <= at).checked_sub(1)?
        }
        None => {
            let (from, until) = threat.span();
            let until = until.max(from + 1);
            let first = did.partition_point(|did| did.at <= from).saturating_sub(1);
            let during = (first..did.len()).take_while(|place| did[*place].at < until);
            during
                .map(|place| (place, ends(place).min(until) - did[place].at.max(from)))
                .max_by_key(|&(place, time)| (did[place].doing.is_timed() && time > NOTABLE, time))?
                .0
        }
    };
    Some(Step {
        blow: threat.part,
        what: What::of(&did[place]),
        from: since(zero, did[place].at),
        until: since(zero, ends(place).min(over.max(did[place].at))),
        hit: threat.hit.is_some(),
        near: threat.passing.map(|passing| passing.near),
    })
}

/// What the list begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    Uses,
    TimesHit,
    ShareHit,
    /// How many attempts it made fail.
    Ended,
}

/// The places of `attacks` in order, then of those that came too rarely to be compared.
pub fn sorted(attacks: &[Single], sort: Sort) -> (Vec<usize>, Vec<usize>) {
    let mut places: Vec<usize> = (0..attacks.len()).collect();
    let share = |single: &Single| single.hit.share().unwrap_or(0.);
    places.sort_by(|&a, &b| {
        let (a, b) = (&attacks[a], &attacks[b]);
        let first = match sort {
            Sort::Uses => std::cmp::Ordering::Equal,
            Sort::TimesHit => b.hit.some.cmp(&a.hit.some),
            Sort::ShareHit => share(b).total_cmp(&share(a)),
            Sort::Ended => b.ended.cmp(&a.ended).then(b.hit.some.cmp(&a.hit.some)),
        };
        first
            .then(b.tries.len().cmp(&a.tries.len()))
            .then(a.number.cmp(&b.number))
    });
    match sort {
        Sort::ShareHit => places
            .into_iter()
            .partition(|&place| attacks[place].hit.all >= FEWEST),
        _ => (places, Vec::new()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::fights::attacks::{
        self,
        tests::{
            Does::{self, Away, Dies, Hits, Moves, Pick, Plays, Turns},
            ONE, all_of, book_of,
        },
    };
    use veyveytool_fights::attacks::Window;

    pub const WALK: i32 = 20_100;
    pub const ROLL: i32 = 27_100;
    const R1: i32 = 30_000;

    pub fn window(from: f32, until: f32) -> Window {
        Window {
            from,
            until,
            attacks: vec![1],
            reach: Vec::new(),
            is_melee: true,
        }
    }

    /// The attacks of the first boss, which can hit in these windows.
    pub fn singles(
        fights: &[Vec<(Ticks, Does)>],
        moves: &[(i32, Vec<Window>)],
        rules: &[Rule],
    ) -> Singles {
        let fights: Vec<&[(Ticks, Does)]> = fights.iter().map(Vec::as_slice).collect();
        let book = book_of(&fights);
        let form = Form {
            moves: Some(attacks::Moves::new(moves.iter().cloned())),
            acts: BTreeMap::from([(7, moves.iter().map(|(id, _)| *id).collect())]),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let scope = all_of(&vec![true; fights.len()]);
        let lists = attacks::list(&book, &scope, &forms, rules).0;
        let list = lists.into_iter().find(|list| list.param == ONE);
        list.unwrap().singles
    }

    /// A fight in which act 7 begins after a second with attack 3000, and goes on for four.
    pub fn attacked(with: &[(Ticks, Does)]) -> Vec<(Ticks, Does)> {
        let mut fight = vec![
            (0, Moves(WALK)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (50, Plays(1, 0)),
        ];
        fight.extend(with);
        fight
    }

    /// What the player did at the blow after those of `way`, with the tries and hits.
    fn rows(single: &Single, way: &[Option<What>]) -> Vec<(&'static str, Vec<usize>, usize)> {
        let rows = single.rows(way).into_iter();
        rows.map(|row| (row.what.map_or("–", What::name), row.tries, row.hits))
            .collect()
    }

    #[test]
    fn what_the_player_did_is_told_blow_by_blow() {
        let r1 = [(18, Moves(R1)), (25, Moves(WALK))];
        let hit = [(21, Hits(1, 900)), (21, Moves(5000)), (28, Moves(WALK))];
        let fights = [
            attacked(&r1),
            attacked(&[&r1[..], &[(29, Moves(ROLL)), (35, Moves(WALK))]].concat()),
            attacked(&hit),
        ];
        let blows = vec![window(1., 1.2), window(2., 2.2)];
        let singles = singles(&fights, &[(3000, blows)], &[]);
        let single = &singles.attacks[0];
        let rows = |way: &[Option<What>]| rows(single, way);
        assert_eq!(rows(&[]), [("R1", vec![0, 1], 0), ("Walked", vec![2], 1)]);
        let first = single.rows(&[]);
        let (from, until) = first[0].when.unwrap();
        assert!((from - 0.8).abs() < 0.01 && (until - 1.5).abs() < 0.01);
        assert_eq!(
            rows(&[first[0].what]),
            [("Rolled", vec![1], 0), ("Walked", vec![0], 0)]
        );
        // Who was hit by the first one couldn't do anything about the second one.
        assert_eq!(rows(&[first[1].what]), []);
        assert_eq!((single.hit.some, single.hit.all), (1, 3));
        let hits: Vec<_> = single.blows.iter().map(|blow| blow.hits).collect();
        assert_eq!(hits, [1, 0]);
    }

    #[test]
    fn a_try_counts_after_a_mistake_when_a_clean_one_began_just_like_it() {
        let at = |away, turned| [(0, Away(1, away)), (0, Turns(1, turned))];
        // They roll before the attack begins.
        let rolled = [(3, Moves(ROLL)), (7, Moves(WALK))];
        let after_roll = |away, turned, with: &[(Ticks, Does)]| {
            attacked(&[&at(away, turned)[..], &rolled, with].concat())
        };
        let fights = [
            // Nearly behind the boss, at its right.
            attacked(&at(300, 3100)),
            attacked(&at(50, 0)),
            // At its left, but as close as that.
            after_roll(350, -3100, &[]),
            after_roll(420, 3100, &[]),
            after_roll(300, 2000, &[]),
            // Next to it every step is a large turn.
            after_roll(60, 2000, &[]),
            // They were still busy.
            after_roll(300, 3100, &[(9, Moves(R1)), (15, Moves(WALK))]),
            attacked(&[&at(300, 3100)[..], &[(15, Moves(ROLL))]].concat()),
            // Once it was over.
            attacked(&[&at(900, 0)[..], &[(35, Moves(ROLL))]].concat()),
            // Something else hits them, before and after it can.
            attacked(&[&at(300, 3100)[..], &[(15, Hits(3, 900))]].concat()),
            attacked(&[&at(300, 3100)[..], &[(35, Hits(3, 900))]].concat()),
        ];
        let singles = singles(
            &fights,
            &[(3000, vec![window(1., 1.2)])],
            &[Rule::NoRoll, Rule::NoJump],
        );
        let fair: Vec<_> = singles.attacks[0]
            .tries
            .iter()
            .map(|one| one.fair)
            .collect();
        use Fair::*;
        assert_eq!(
            fair,
            [
                Clean, Clean, Alike, Unlike, Unlike, Alike, Unlike, Forbidden, Clean, Struck, Clean
            ]
        );
    }

    #[test]
    fn a_failed_try_is_compared_with_those_that_could_have_been_it() {
        let begun = |animation, away, with: &[(Ticks, Does)]| {
            let mut fight = attacked(&[&[(0, Away(1, away)), (0, Turns(1, 0))], with].concat());
            let plays = fight
                .iter_mut()
                .find(|(at, does)| *at == 10 && matches!(does, Plays(..)));
            plays.unwrap().1 = Plays(1, animation);
            fight
        };
        const LATER: i32 = 1_003_000;
        let r1 = [(18, Moves(R1)), (25, Moves(WALK))];
        let hit = |at| [(at, Hits(1, 900)), (at, Moves(5000)), (at + 7, Moves(WALK))];
        let fights = [
            // The second blow hits them after an R1.
            begun(3000, 300, &[&r1[..], &hit(31)].concat()),
            // They did the same until then, whatever came after that.
            begun(
                3000,
                350,
                &[&r1[..], &[(28, Moves(R1)), (35, Moves(WALK))]].concat(),
            ),
            // They only walked.
            begun(3000, 300, &[]),
            // Too far away, in another phase, against the rules, and hit by the first blow.
            begun(3000, 500, &r1),
            begun(LATER, 300, &r1),
            begun(3000, 300, &[(29, Moves(ROLL)), (35, Moves(WALK))]),
            begun(3000, 300, &hit(21)),
            // The boss stopped before the second one.
            begun(3000, 300, &[(25, Plays(1, 8700))]),
        ];
        let blows = || vec![window(1., 1.2), window(2., 2.2)];
        let moves = [(3000, blows()), (LATER, blows())];
        let singles = singles(&fights, &moves, &[Rule::NoRoll]);
        let single = &singles.attacks[0];
        let rivals = |place: usize| -> Vec<_> {
            let rivals = single.rivals(&single.tries[place]).into_iter();
            rivals.map(|one| (one.place, one.is_same)).collect()
        };
        assert_eq!(rivals(0), [(1, true), (2, false)]);
        // Nothing came before the first blow, which the boss got to in the last one, too.
        assert_eq!(rivals(6), [(1, true), (2, true), (7, true)]);
        assert_eq!(rivals(1), [], "it missed them");
    }

    #[test]
    fn a_mistake_reaches_until_the_end_of_the_next_combo() {
        // Between the first two attacks.
        let mut fight = vec![(0, Away(1, 300)), (0, Turns(1, 0)), (23, Hits(3, 900))];
        for at in [10, 40, 70] {
            fight.extend([
                (at, Pick(1, 7)),
                (at, Plays(1, 3000)),
                (at + 15, Plays(1, 3001)),
            ]);
        }
        let blow = || vec![window(1., 1.2)];
        let singles = singles(&[fight], &[(3000, blow()), (3001, blow())], &[]);
        let clean = |single: &Single| -> Vec<bool> {
            let tries = single.tries.iter();
            tries.map(|one| one.fair == Fair::Clean).collect()
        };
        let all: Vec<_> = singles.attacks.iter().map(clean).collect();
        assert_eq!(all, [[true, false, true], [false, false, true]]);
    }

    #[test]
    fn the_fullest_version_of_an_attack_is_from_a_phase_in_which_it_came() {
        const LATER: i32 = 1_003_000;
        const LAST: i32 = 2_003_000;
        let blow = window(1., 1.2);
        let explodes = Window {
            is_melee: false,
            ..window(2., 2.2)
        };
        let moves = [
            (3000, vec![blow.clone()]),
            (LATER, vec![blow.clone()]),
            (LAST, vec![blow, explodes]),
        ];
        let fullest = |came: &[i32]| {
            let fights = came.iter().map(|animation| {
                let mut fight = attacked(&[]);
                fight[2] = (10, Plays(1, *animation));
                fight
            });
            let all = singles(&fights.collect::<Vec<_>>(), &moves, &[]);
            all.attacks[0].fullest()
        };
        assert_eq!(fullest(&[3000, LATER, LATER]), LATER);
        assert_eq!(fullest(&[LATER, 3000, 3000]), 3000);
        assert_eq!(fullest(&[3000, 3000, LAST]), LAST);
    }

    #[test]
    fn what_lands_later_is_a_later_blow() {
        // It shoots something and then swings, before that gets anywhere.
        let shot = Window {
            is_melee: false,
            ..window(0.2, 0.3)
        };
        let fight = attacked(&[(28, Hits(1, 900))]);
        let moves = [(3000, vec![shot, window(1., 1.2)])];
        let all = singles(&[fight], &moves, &[]);
        let single = &all.attacks[0];
        let blows = single.blows.iter();
        let blows: Vec<_> = blows
            .map(|blow| ((blow.when[0].0 * 10.).round(), blow.hits))
            .collect();
        assert_eq!(blows, [(10., 0), (18., 1)]);
        assert_eq!(single.rows(&[]).len(), 1, "the swing missed them before");
        // It still counts when the boss staggers after half a second.
        let fight = attacked(&[(15, Plays(1, 8700)), (28, Hits(1, 900))]);
        let all = singles(&[fight], &moves, &[]);
        let one = &all.attacks[0].tries[0];
        let landed = one.landed.map(|at| one.seconds(at));
        assert_eq!((one.seconds(one.until), landed), (0.5, Some(1.8)));
        assert!(one.over >= one.landed.unwrap(), "{one:?}");
        // The swing never came.
        let single = &all.attacks[0];
        assert_eq!(rows(single, &[]), [("–", vec![0], 0)]);
        assert_eq!(rows(single, &[None]), [("Walked", vec![0], 1)]);
    }

    #[test]
    fn a_try_is_hit_once_by_what_hit_it_first() {
        // It usually lands after the swing, but this time it was quicker.
        let shot = Window {
            is_melee: false,
            ..window(0.2, 0.3)
        };
        let slow = attacked(&[(28, Hits(1, 900))]);
        let quick = attacked(&[(18, Hits(1, 900)), (21, Hits(1, 800))]);
        let fights = [slow.clone(), slow, quick];
        let moves = [(3000, vec![shot, window(1., 1.2)])];
        let all = singles(&fights, &moves, &[]);
        let single = &all.attacks[0];
        let hits: Vec<_> = single.blows.iter().map(|blow| blow.hits).collect();
        assert_eq!(hits, [0, 3]);
        assert_eq!(rows(single, &[]), [("Walked", vec![0, 1, 2], 0)]);
    }

    #[test]
    fn a_swing_and_a_shot_that_come_together_are_one_blow() {
        let burst = Window {
            is_melee: false,
            ..window(1.2, 1.4)
        };
        let fights = [
            // They only do something about the second one.
            attacked(&[(22, Moves(ROLL)), (28, Moves(WALK))]),
            // They attack during the first one, but the second one hits them afterwards.
            attacked(&[(18, Moves(R1)), (22, Moves(WALK)), (23, Hits(1, 900))]),
        ];
        let later = Window {
            is_melee: false,
            ..window(2.3, 2.4)
        };
        let moves = [(3000, vec![window(1., 1.2), burst, window(2., 2.2), later])];
        let singles = singles(&fights, &moves, &[]);
        let single = &singles.attacks[0];
        let hits: Vec<_> = single.blows.iter().map(|blow| blow.hits).collect();
        assert_eq!(hits, [1, 0]);
        assert_eq!(single.blows[0].when, [(1., 1.4)]);
        assert_eq!(single.blows[1].when, [(2., 2.2), (2.3, 2.4)]);
        assert_eq!(
            rows(single, &[]),
            [("Rolled", vec![0], 0), ("Walked", vec![1], 1)]
        );
    }

    #[test]
    fn an_attack_is_the_same_wherever_it_comes() {
        let fight = vec![
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            // A leap that can't hit, and the same attack in another phase.
            (40, Pick(1, 8)),
            (40, Plays(1, 3001)),
            (45, Plays(1, 1_003_000)),
            // Over before it could hit.
            (70, Plays(1, 3002)),
            (75, Pick(1, 7)),
            (75, Plays(1, 3000)),
            (86, Hits(1, 100)),
            (86, Dies),
        ];
        let blow = || vec![window(1., 1.2)];
        let moves = [
            (3000, blow()),
            (3001, Vec::new()),
            (3002, blow()),
            (3003, blow()),
        ];
        let singles = singles(&[fight], &moves, &[]);
        let all = singles.attacks.iter();
        let all: Vec<_> = all
            .map(|one| (one.number, one.tries.len(), one.hit.some, one.ended))
            .collect();
        assert_eq!(all, [(3000, 3, 1, 1), (3002, 0, 0, 0), (3003, 0, 0, 0)]);
    }

    #[test]
    fn a_later_phase_can_shoot_between_the_same_swings() {
        let fire = Window {
            is_melee: false,
            ..window(1.5, 1.6)
        };
        let swings = [window(1., 1.2), window(2., 2.2)];
        let [first, second] = swings.clone();
        let moves = [
            (3000, swings.to_vec()),
            (1_003_000, vec![first, fire, second]),
        ];
        let mut later = attacked(&[(31, Hits(1, 900))]);
        later[2] = (10, Plays(1, 1_003_000));
        let fights = [attacked(&[(31, Hits(1, 900))]), later];
        let singles = singles(&fights, &moves, &[]);
        let single = &singles.attacks[0];
        let blows = single.blows.iter();
        let blows: Vec<_> = blows.map(|blow| (blow.when[0].0, blow.hits)).collect();
        assert_eq!(blows, [(1., 0), (1.5, 0), (2., 2)]);
        // The fire only came in one of them, and both were hit by the last swing.
        let walked = single.rows(&[])[0].what;
        assert_eq!(
            rows(single, &[walked]),
            [("Walked", vec![1], 0), ("–", vec![0], 0)]
        );
        assert_eq!(rows(single, &[walked, walked]), [("Walked", vec![1], 1)]);
        assert_eq!(rows(single, &[walked, None]), [("Walked", vec![0], 1)]);
    }

    #[test]
    fn attacks_are_known_before_the_first_fight() {
        let moves = [(3000, vec![window(1., 1.2)]), (3001, Vec::new())];
        let singles = singles(&[], &moves, &[]);
        let all = singles.attacks.iter();
        let all: Vec<_> = all
            .map(|one| (one.number, one.blows[0].when.clone()))
            .collect();
        assert_eq!(all, [(3000, vec![(1., 1.2)])]);
    }

    #[test]
    fn what_is_no_attack_of_the_boss_is_counted_by_itself() {
        // The same thing hurts them twice within half a second.
        let fight = attacked(&[(40, Hits(3, 900)), (45, Hits(3, 800)), (70, Hits(3, 700))]);
        let singles = singles(&[fight], &[(3000, vec![window(1., 1.2)])], &[]);
        assert_eq!((singles.attacks[0].hit.some, singles.others), (0, 2));
    }

    #[test]
    fn rare_attacks_are_not_ranked_by_share() {
        let attack = |number, some, all| Single {
            number,
            hit: Share { some, all },
            ..Single::default()
        };
        let attacks = [attack(1, 1, 1), attack(2, 3, 30), attack(3, 4, 10)];
        assert_eq!(sorted(&attacks, Sort::ShareHit), (vec![2, 1], vec![0]));
        assert_eq!(
            sorted(&attacks, Sort::TimesHit),
            (vec![2, 1, 0], Vec::new())
        );
    }

    #[test]
    fn a_blow_only_stands_out_when_most_of_enough_hits_are_its_own() {
        let mostly = |hits: &[usize]| {
            let blows = hits.iter().map(|hits| Blow {
                when: Vec::new(),
                hits: *hits,
            });
            let some = hits.iter().sum();
            let single = Single {
                blows: blows.collect(),
                hit: Share { some, all: 100 },
                ..Single::default()
            };
            single.mostly()
        };
        assert_eq!(mostly(&[2, 3]), Some(1));
        assert_eq!(mostly(&[0, 4]), None, "too few");
        assert_eq!(mostly(&[5, 5]), None);
        assert_eq!(mostly(&[9]), None, "it is the only one");
    }
}
