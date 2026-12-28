//! What each attack of a boss did in the fights that count.
pub(super) mod doubts;

use super::{
    behavior::{Next, RINGS, Spot},
    book::{Book, Entry, Story},
    punishes::{self, Done, Measured, Move},
    scope::Scope,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attacks::{Came, Fight, Hit, Moves, Swing, Threat, Tried, tried},
    gaps::{Near, Stroke},
    lengths::{Lengths, Usual},
    openings::{self, BlindSpot, Kind, Opening},
    player::{Chain, Did, Doing},
    rules::Rule,
    share::{FEWEST, Share},
    uses::{Use, attack},
};

/// What the game's files say about one form of a boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub name: Option<String>,
    pub moves: Option<Moves>,
    /// Its acts with the attacks that they can use.
    pub acts: BTreeMap<u8, Vec<i32>>,
}

impl Form {
    /// Whether everything that is known about the attacks of both is the same.
    fn attacks_like(&self, other: &Self) -> bool {
        (self.moves.is_some() || !self.acts.is_empty())
            && self.moves == other.moves
            && self.acts == other.acts
    }
}

/// One use of an act.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    /// The place of the fight in the book, its ID, and the place of the use in its story.
    pub entry: usize,
    pub fight: i64,
    pub place: usize,
    pub at: Ticks,
    /// The animations of its attacks.
    pub attacks: Vec<i32>,
    /// Until when it counts what the player did, `None` when that doesn't.
    pub until: Option<Ticks>,
    pub tried: Tried,
    /// The damage that the player did to the boss meanwhile.
    pub landed: i64,
    /// All that it left to the player, in no order.
    pub openings: Vec<Left>,
    /// Whether they waited after it although they could have attacked, going by what
    /// they did before.
    pub missed: bool,
    pub punishes: Vec<Done>,
    /// The place in the versions. `None` when it was cut short, so what it would
    /// have been isn't known.
    pub version: Option<usize>,
    /// The phase that it began in, the first one is 0.
    pub phase: usize,
    /// Whether a practice tool made the boss do it.
    pub forced: bool,
    /// Where the player was when the boss picked it.
    pub spot: Spot,
    /// What the boss picked itself after it.
    pub next: Option<Next>,
}

/// An opening of one use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Left {
    pub kind: Kind<PartId>,
    pub opening: Opening,
    /// Whether the player attacked in it, with any weapon.
    pub attacked: bool,
    /// The damage that they did in it, `None` when they attacked only with weapons that
    /// don't count.
    pub landed: Option<i64>,
    /// Whether an attack of theirs landed without them being hit. Only asked of those
    /// through a part.
    pub worked: bool,
}

/// What follows one use of a fight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    pub after: Option<Opening>,
    pub stance_breaks: Vec<Opening>,
}

/// The openings of one kind.
#[derive(Clone, Debug, PartialEq)]
pub struct Openings {
    pub kind: Kind<PartId>,
    /// How many there were.
    pub times: usize,
    /// How long they were, in all, and where the player attacked or waited. Without
    /// those that began with the player knocked down, and those of which another boss
    /// or failing left nothing count only in the first.
    pub all: Lengths,
    pub attacked: Lengths,
    pub waited: Lengths,
    /// The damage in one on average, of those in which the player attacked.
    pub damage: f32,
}

/// One way in which an act goes on when nothing cuts it short.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// The animations of its attacks.
    pub attacks: Vec<i32>,
    /// How many separate threats it has.
    pub parts: usize,
    /// 0 when it was only met in fights that don't count.
    pub uses: usize,
    /// Its parts as they came in those, without what the player did about them.
    pub elsewhere: Vec<Part>,
    /// Out of the uses that could have hit the player.
    pub hit: Share,
}

/// An act with everything it did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attack {
    pub act: u8,
    /// Oldest first, empty for an act that only the game's files have.
    pub uses: Vec<Used>,
    /// Out of the uses that could have hit the player.
    pub hit: Share,
    /// The most damage the player did in one opening after it.
    pub most: i64,
    /// How many attempts it made fail.
    pub ended: usize,
    /// The most common one first.
    pub versions: Vec<Version>,
    /// The only phase that it comes in, as far as all fights tell. The first one is 0.
    pub phase: Option<usize>,
    /// The attacks it can use, from the game's files.
    pub known: Vec<i32>,
    /// What else the player could do about it.
    pub fits: Vec<punishes::Fit>,
}

/// Which uses of an attack to look at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    Version(usize),
    Interrupted,
}

/// Which part of an attack something is, whatever else came before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PartId {
    /// The number of the attack animation, the same in every phase.
    pub attack: i32,
    /// How often the same attack came before in this use, and which part of it
    /// this is.
    pub nth: usize,
    pub part: usize,
}

impl Used {
    /// Whether it counts what the player did at some moment.
    pub fn counts(&self, at: Ticks) -> bool {
        self.until.is_some_and(|until| at <= until)
    }

    /// Whether any of it that counts hit the player.
    pub fn hit(&self) -> bool {
        let threats = self.tried.threats.iter().filter_map(|threat| threat.hit);
        let mut hits = threats.chain(self.tried.other);
        hits.any(|hit| self.counts(hit.at))
    }

    /// The same, or could have.
    pub fn could_hit(&self) -> bool {
        let mut threats = self.tried.threats.iter();
        self.hit() || threats.any(|threat| threat.could_hit() && self.counts(threat.when()))
    }

    /// The opening once it was over.
    pub fn after(&self) -> Option<&Left> {
        let mut openings = self.openings.iter();
        openings.find(|left| left.kind == Kind::After)
    }

    /// Which part one of its threats is.
    pub fn part(&self, threat: usize) -> PartId {
        PartId::new(&self.attacks, &self.tried.threats[threat])
    }
}

impl PartId {
    /// Of a use with these attack animations.
    fn new(attacks: &[i32], threat: &Threat) -> Self {
        let animation = attacks[threat.attack];
        let same = |other: &&i32| attack(**other) == attack(animation);
        Self {
            attack: attack(animation).unwrap_or(animation),
            nth: attacks[..threat.attack].iter().filter(same).count(),
            part: threat.part,
        }
    }
}

impl Which {
    pub fn has(self, one: &Used) -> bool {
        match self {
            Self::All => true,
            Self::Version(place) => one.version == Some(place),
            Self::Interrupted => one.version.is_none(),
        }
    }
}

/// Something to avoid in an attack.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: PartId,
    /// The animation, which another phase can have its own of.
    pub animation: i32,
    /// When it usually gets to the player and until when it can, after the attack
    /// began.
    pub at: Ticks,
    pub until: Ticks,
    /// Whether the game's files say when it can hit. Otherwise this is only when it did.
    pub known: bool,
    /// Out of the times it got to the player.
    pub hit: Share,
    /// How often the player was too far away for it.
    pub far: usize,
    /// Every time it got to the player and what they did is known, oldest first.
    pub tries: Vec<Try>,
}

/// What the player did about one part of one use.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Try {
    /// The place of the use in [`Attack::uses`].
    pub used: usize,
    /// When the part got to the player.
    pub at: Ticks,
    pub hit: bool,
    /// Which swing it was that hit, if the part has several.
    pub swing: Option<Swing>,
    pub did: Did,
    /// For how long they had been doing it then, in seconds. Negative when they
    /// only began afterwards.
    pub lead: f32,
    /// Between them and the boss, in metres.
    pub distance: Option<f32>,
    /// How close it came if it didn't hit, as far as that is known.
    pub near: Option<Near>,
    /// Whether they dodged something that would have missed anyway.
    pub for_nothing: bool,
}

/// Everything the player did about a part in the same way.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub doing: Doing,
    /// Without those that were for nothing.
    pub hit: Share,
    pub for_nothing: usize,
    pub tries: Vec<Try>,
}

impl Part {
    /// What the player did about it, in no order.
    pub fn ways(&self) -> Vec<Way> {
        let mut ways: Vec<Way> = Vec::new();
        for one in &self.tries {
            let place = ways.iter().position(|way| way.doing == one.did.doing);
            let place = place.unwrap_or_else(|| {
                ways.push(Way {
                    doing: one.did.doing,
                    hit: Share::default(),
                    for_nothing: 0,
                    tries: Vec::new(),
                });
                ways.len() - 1
            });
            let way = &mut ways[place];
            match one.for_nothing {
                true => way.for_nothing += 1,
                false => way.hit.add(one.hit),
            }
            way.tries.push(*one);
        }
        ways
    }
}

impl Attack {
    /// Whether any part of it can hit.
    pub fn can_hit(&self) -> bool {
        let mut tried = self.uses.iter().map(|one| &one.tried);
        tried.any(|tried| tried.hit() || !tried.threats.is_empty())
    }

    /// Whether it is known how close any part of it came.
    pub fn has_distances(&self) -> bool {
        let mut threats = self.uses.iter().flat_map(|one| &one.tried.threats);
        threats.any(|threat| threat.passing.is_some())
    }

    /// The fewest and the most parts it has when nothing cuts it short.
    pub fn parts(&self) -> Option<(usize, usize)> {
        let parts = || self.versions.iter().map(|version| version.parts);
        Some((parts().min()?, parts().max()?))
    }

    /// How many uses there are of a kind.
    pub fn count(&self, which: Which) -> usize {
        self.uses.iter().filter(|one| which.has(one)).count()
    }

    /// Whether each part comes at the same time in all uses in question, unlike in
    /// combos of different lengths.
    pub fn has_one_clock(&self, which: Which) -> bool {
        match which {
            Which::Version(_) => true,
            _ => {
                self.versions.len() < 2
                    && self.count(Which::Interrupted) == 0
                    && !(self.uses.is_empty() && self.known.len() > 1)
            }
        }
    }

    /// The parts of the uses in question by when they come, and how often
    /// something hit that none of them explains.
    pub fn threats(&self, which: Which) -> (Vec<Part>, usize) {
        // The times at which it got to the player, and at which it came out in the
        // other uses.
        type Found = ([Vec<(Ticks, Ticks)>; 2], Part);
        let mut parts: BTreeMap<PartId, Found> = BTreeMap::new();
        let mut other = 0;
        let uses = self.uses.iter().enumerate();
        for (used, one) in uses.filter(|(_, one)| which.has(one)) {
            other += usize::from(one.tried.other.is_some_and(|hit| one.counts(hit.at)));
            for (place, threat) in one.tried.threats.iter().enumerate() {
                let id = one.part(place);
                let (times, part) = parts.entry(id).or_insert_with(|| {
                    let part = Part {
                        id,
                        animation: one.attacks[threat.attack],
                        at: 0,
                        until: 0,
                        known: threat.came != Came::Unknown,
                        hit: Share::default(),
                        far: 0,
                        tries: Vec::new(),
                    };
                    (Default::default(), part)
                });
                let (kind, at) = match (threat.came, threat.hit) {
                    (Came::Close { at, .. }, _) | (_, Some(Hit { at, .. })) => (0, at),
                    _ => (1, threat.from),
                };
                let until = threat.span().1.max(at);
                times[kind].push((at.saturating_sub(one.at), until - at));
                if !one.counts(threat.when()) {
                    continue;
                }
                if !threat.could_hit() {
                    part.far += 1;
                    continue;
                }
                part.hit.add(threat.hit.is_some());
                if let (Came::Close { at, distance }, Some(did), Some(lead)) =
                    (threat.came, threat.answer, threat.lead())
                {
                    part.tries.push(Try {
                        used,
                        at,
                        hit: threat.hit.is_some(),
                        swing: threat.hit.and_then(|hit| hit.swing),
                        did,
                        lead,
                        distance,
                        near: threat.passing.map(|passing| passing.near),
                        for_nothing: threat.was_dodged_for_nothing(),
                    });
                }
            }
        }
        let mut parts: Vec<Part> = parts
            .into_values()
            .map(|([close, others], mut part)| {
                let mut times = if close.is_empty() { others } else { close };
                let middle = times.len() / 2;
                let (at, length) = *times.select_nth_unstable(middle).1;
                (part.at, part.until) = (at, at + length);
                part
            })
            .collect();
        parts.sort_by_key(|part| part.at);
        (parts, other)
    }

    /// The parts to show for the uses in question, see [`Self::threats`]: those
    /// that the game's files have when it was never met, and those that came in other
    /// fights for a version that was only met there.
    pub fn shown_threats(&self, which: Which, form: &Form) -> (Vec<Part>, usize) {
        if let Which::Version(place) = which
            && let Some(version) = self.versions.get(place).filter(|one| one.uses == 0)
        {
            return (version.elsewhere.clone(), 0);
        }
        match &form.moves {
            Some(moves) if self.uses.is_empty() => (self.known_threats(moves), 0),
            _ => self.threats(which),
        }
    }

    /// The parts of the attacks it can use, each timed from when that attack
    /// begins.
    fn known_threats(&self, moves: &Moves) -> Vec<Part> {
        let mut parts = Vec::new();
        for &animation in &self.known {
            for (part, window) in moves.parts(animation).into_iter().flatten().enumerate() {
                parts.push(Part {
                    id: PartId {
                        attack: attack(animation).unwrap_or(animation),
                        nth: 0,
                        part,
                    },
                    animation,
                    at: (window.from * 10_000_000.) as Ticks,
                    until: (window.until * 10_000_000.) as Ticks,
                    known: true,
                    hit: Share::default(),
                    far: 0,
                    tries: Vec::new(),
                });
            }
        }
        parts
    }
}

/// The attacks of one form of the boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attacks {
    /// Its NPC parameter.
    pub param: u32,
    /// Those of others with the same attacks, which are here too.
    pub also: Vec<u32>,
    pub form: Arc<Form>,
    /// Those that were met, by act.
    pub met: Vec<Attack>,
    /// Those that only the game's files have, or that were only met in fights that
    /// don't count.
    pub unseen: Vec<Attack>,
    /// What the moves of the player were like in all fights.
    pub measured: Arc<HashMap<Move, Measured>>,
    /// How long the fastest of those takes that they used against it.
    pub fastest: Ticks,
}

/// What every form of the boss did in what `scope` has. `forms` has what is
/// known about each from the game's files, by NPC parameter. The one that hit
/// most often comes first. Without any fight these are all known forms. Those with
/// the same attacks share one list.
///
/// What only the boss decides is learned from the fights that don't count as well: when
/// its parts come, how far they reach and which versions there are. `rules` are what
/// the player may not do.
///
/// Tells also what followed each use, by the ID of the fight, whether or not that is in
/// question.
pub fn list(
    book: &Book,
    scope: &Scope,
    forms: &HashMap<u32, Arc<Form>>,
    rules: &[Rule],
) -> (Vec<Attacks>, HashMap<i64, Vec<Rest>>) {
    let same = same_attacks(book, forms);
    let (mut met, mut others) = (Met::new(), Met::new());
    let mut rest = HashMap::new();
    for fight in fought(book, forms) {
        rest.insert(fight.entry.id, fight.add(scope, &mut met, &mut others));
    }
    let known = forms.keys().filter(|_| book.entries.is_empty());
    let known = known.map(|param| same.get(param).unwrap_or(param));
    for param in others.keys().chain(known) {
        met.entry(*param).or_default();
    }
    let measured = Arc::new(punishes::measured(book, rules));
    let mut lists: Vec<Attacks> = met
        .into_iter()
        .map(|(param, mut met)| {
            let mut others = others.remove(&param).unwrap_or_default();
            others.values_mut().for_each(finish);
            let phases = only_phases(book.forms_in.len(), [&met, &others]);
            let counts = |one: &Move| scope.filters.has_wielded(one.wielded);
            let usable = measured.iter().filter(|(one, _)| counts(one));
            let usable = usable.map(|(one, measured)| (one.clone(), *measured));
            let usable: HashMap<Move, Measured> = usable.collect();
            let form = forms.get(&param).cloned().unwrap_or_default();
            let fastest = punishes::fastest(met.values(), &usable);
            for attack in met.values_mut() {
                finish(attack);
                punishes::find_missed(attack, book, &measured);
                attack.known = form.acts.get(&attack.act).cloned().unwrap_or_default();
            }
            let unseen: BTreeSet<u8> = form.acts.keys().chain(others.keys()).copied().collect();
            let mut unseen: Vec<Attack> = unseen
                .into_iter()
                .filter(|act| !met.contains_key(act))
                .map(|act| Attack {
                    act,
                    known: form.acts.get(&act).cloned().unwrap_or_default(),
                    ..Attack::default()
                })
                .collect();
            let delay = punishes::delay(met.values());
            for attack in met.values_mut().chain(&mut unseen) {
                attack.phase = phases.get(&attack.act).copied();
                if let Some(other) = others.get(&attack.act) {
                    add_versions(attack, other);
                }
                punishes::find_fits(attack, book, &form, (&usable, rules), delay);
            }
            Attacks {
                param,
                also: (same.iter())
                    .filter(|(other, first)| **first == param && **other != param)
                    .map(|(other, _)| *other)
                    .collect(),
                form,
                met: met.into_values().collect(),
                unseen,
                measured: Arc::clone(&measured),
                fastest,
            }
        })
        .collect();
    let hits = |list: &Attacks| list.met.iter().map(|attack| attack.hit.some).sum::<usize>();
    lists.sort_by_key(|list| (Reverse(hits(list)), Reverse(list.met.len()), list.param));
    (lists, rest)
}

/// The form that stands for another one with the same attacks, by the NPC parameter
/// of that one.
fn same_attacks(book: &Book, forms: &HashMap<u32, Arc<Form>>) -> HashMap<u32, u32> {
    // Phases are told apart by their form.
    if book.phase_forms().is_some() {
        return HashMap::new();
    }
    let sorted: BTreeMap<u32, &Arc<Form>> = forms.iter().map(|(id, form)| (*id, form)).collect();
    let first = |form: &Form| {
        let mut all = sorted.iter();
        all.find(|(_, other)| other.attacks_like(form))
            .map(|(param, _)| *param)
    };
    let found = sorted.iter().map(|(param, form)| (*param, first(form)));
    found
        .filter_map(|(param, first)| Some((param, first?)))
        .collect()
}

/// What came of one use of a fight, and the opening after it. Both are given by their
/// place, and `lists` has what is known about the attacks. They can be from before a
/// fight was deleted.
pub(super) fn outcome(
    book: &Book,
    (entry, place): (usize, usize),
    lists: &[Attacks],
) -> Option<(Tried, Option<Opening>)> {
    let mut uses = lists
        .iter()
        .flat_map(|list| &list.met)
        .flat_map(|attack| &attack.uses);
    let fight = book.entries.get(entry)?.id;
    if let Some(used) = uses.find(|one| (one.fight, one.place) == (fight, place)) {
        return Some((used.tried.clone(), used.after().map(|left| left.opening)));
    }
    // It is one of those that aren't in question.
    let forms: HashMap<u32, Arc<Form>> = lists
        .iter()
        .flat_map(|list| {
            let params = [list.param].into_iter().chain(list.also.iter().copied());
            params.map(|param| (param, Arc::clone(&list.form)))
        })
        .collect();
    let mut tried = fought(book, &forms).swap_remove(entry).tried;
    let story = &book.entries[entry].story;
    let opening = *openings::after(&story.uses, &tried, &story.player).get(place)?;
    Some((tried.swap_remove(place), opening))
}

/// Which use hit the player each time that they were hit, by its place in the story.
pub(super) fn hits_by(story: &Story, forms: &HashMap<u32, Arc<Form>>) -> Vec<Option<usize>> {
    let mut by = vec![None; story.taken().count()];
    let (_, tried) = tried_in((story, &[]), forms, &HashMap::new());
    for (place, one) in tried.iter().enumerate() {
        for &nth in &one.struck {
            by[nth] = Some(place);
        }
    }
    by
}

/// What came of each use of a fight, with the NPC parameter of each boss by its
/// number: that of the one that stands for it in `same`.
fn tried_in(
    (story, strokes): (&Story, &[Stroke]),
    forms: &HashMap<u32, Arc<Form>>,
    same: &HashMap<u32, u32>,
) -> (HashMap<u32, u32>, Vec<Tried>) {
    let bosses: HashMap<u32, u32> = story
        .bosses()
        .map(|(thing, param)| (thing, same.get(&param).copied().unwrap_or(param)))
        .collect();
    let moves = |thing| forms.get(bosses.get(&thing)?)?.moves.as_ref();
    let fight = Fight {
        events: &story.events,
        uses: &story.uses,
        player: &story.player,
        distances: &story.distances,
        strokes,
    };
    let tried = tried(fight, moves);
    (bosses, tried)
}

/// Every fight of the book with what all of them told about the attacks.
fn fought<'a>(book: &'a Book, forms: &HashMap<u32, Arc<Form>>) -> Vec<Fought<'a>> {
    let same = same_attacks(book, forms);
    let entries = book.entries.iter().enumerate();
    let mut fights: Vec<Fought> = entries
        .map(|(place, entry)| {
            let (bosses, tried) = tried_in((&entry.story, &entry.strokes), forms, &same);
            Fought {
                place,
                entry,
                bosses,
                tried,
            }
        })
        .collect();
    learn(&mut fights);
    doubts::leave_out(&mut fights);
    fights
}

/// The acts of every form, by its NPC parameter.
type Met = HashMap<u32, BTreeMap<u8, Attack>>;

/// A fight with what its attacks did.
struct Fought<'a> {
    /// Its place in the book.
    place: usize,
    entry: &'a Entry,
    /// The NPC parameter of each boss, by its number, or that of another one with the
    /// same attacks.
    bosses: HashMap<u32, u32>,
    /// For each use of the story.
    tried: Vec<Tried>,
}

impl Fought<'_> {
    /// Adds its uses to those of the same act: to `others` when they don't count. Says
    /// what followed each.
    fn add(self, scope: &Scope, met: &mut Met, others: &mut Met) -> Vec<Rest> {
        let until = scope.filters.until(self.entry);
        let (entry, story) = (self.entry, &self.entry.story);
        let after = openings::after(&story.uses, &self.tried, &story.player);
        let between = openings::between(&story.uses, &self.tried, &story.player);
        let breaks = openings::stance_breaks(&story.uses, &story.events, &story.player);
        let spot = BlindSpot {
            close: RINGS[0],
            gap: f32::from(scope.smallest_gap) / 100.,
        };
        let (player, distances) = (&story.player, &story.distances);
        let blind = openings::blind_spots(&story.uses, &self.tried, player, distances, spot);
        let fight = veyveytool_fights::punishes::Fight {
            events: &story.events,
            uses: &story.uses,
            player: &story.player,
            distances: &story.distances,
            stance: &story.stance,
        };
        let punishes = veyveytool_fights::punishes::punishes(fight, &self.tried, &after);
        // Only asked for when some weapons don't count.
        let counted: Vec<Chain> = match scope.filters.weapon {
            Some(_) => (story.player.chains().into_iter())
                .filter(|chain| scope.filters.has_wielded(story.wielded(chain)))
                .collect(),
            None => Vec::new(),
        };
        let deadly = entry.blame.failed();
        let rest = after.into_iter().zip(breaks);
        let rest = rest.map(|(after, stance_breaks)| Rest {
            after,
            stance_breaks,
        });
        let rest: Vec<Rest> = rest.collect();
        let found = self.tried.into_iter().zip(between).zip(blind).zip(punishes);
        let uses = story.uses.iter().enumerate().zip(found);
        for ((place, one), (((tried, between), blind), punishes)) in uses {
            let Some(&param) = self.bosses.get(&one.thing) else {
                continue;
            };
            let found = match scope.has(self.place, entry, one) {
                true => &mut *met,
                false => &mut *others,
            };
            let attack = found.entry(param).or_default().entry(one.act).or_default();
            attack.act = one.act;
            let ended = deadly.is_some_and(|nth| tried.struck.contains(&nth));
            attack.ended += usize::from(ended);
            let attacks: Vec<i32> = one.attacks().map(|played| played.id).collect();
            let left = |kind: Kind, opening: Opening, worked| {
                // What the player did afterwards doesn't count.
                let over = until.map_or(opening.until, |until| until.max(opening.from));
                let (from, until) = (opening.from, opening.until.min(over));
                let attacked = story.player.did(Doing::Attacking, from, until);
                let mut counted = counted.iter();
                let is_counted = !attacked
                    || scope.filters.weapon.is_none()
                    || counted.any(|chain| chain.at < until && from < chain.until);
                Left {
                    kind: kind.map(|part| PartId::new(&attacks, &tried.threats[part])),
                    opening,
                    attacked,
                    landed: is_counted.then(|| story.landed(one.thing, from, until)),
                    worked,
                }
            };
            let punishes = punishes.into_iter().map(|punish| Done {
                wielded: story.wielded(&punish.chain),
                punish,
            });
            let punishes: Vec<Done> = punishes
                .filter(|done| scope.filters.has_wielded(done.wielded))
                .collect();
            let through = punishes.iter().filter_map(|Done { punish, .. }| {
                let through = openings::through(punish, &tried, rest[place].after);
                let (first, last, opening) = through?;
                let worked = punish.hits > 0 && !punish.was_hit;
                Some(left(Kind::Through(first, last), opening, worked))
            });
            let between = between
                .into_iter()
                .map(|(before, next, opening)| left(Kind::Between(before, next), opening, true));
            let after = rest[place].after.map(|one| left(Kind::After, one, true));
            let breaks = rest[place].stance_breaks.iter();
            let breaks = breaks.map(|one| left(Kind::StanceBreak, *one, true));
            let blind = blind.into_iter();
            let blind = blind.map(|(side, opening)| left(Kind::BlindSpot(side), opening, true));
            let openings: Vec<Left> = (after.into_iter())
                .chain(between)
                .chain(through)
                .chain(blind)
                .chain(breaks)
                .collect();
            attack.uses.push(Used {
                entry: self.place,
                fight: entry.id,
                place,
                at: one.at,
                attacks,
                until,
                tried,
                landed: story.landed(one.thing, one.at, one.until),
                openings,
                missed: false,
                phase: entry.phase(one.at),
                forced: story.is_forced(one),
                spot: Spot::new(one.distance, one.angle),
                next: story.next(place),
                punishes,
                // Until every version is known.
                version: (!one.interrupted).then_some(0),
            });
        }
        rest
    }
}

/// Notes how far the parts of the attacks reach, going by where they hit, because
/// the poses they are worked out from leave out how the boss moves between two
/// frames. Notes also when something that they shoot gets to the player.
fn learn(fights: &mut [Fought]) {
    // The NPC parameter, the number of the attack animation and the part of it.
    type Part = (u32, i32, usize);
    // From how far away each hit, and how long after the part came out if it was
    // something that it shot.
    type Hits = (f32, Vec<Option<Ticks>>);
    let key = |bosses: &HashMap<u32, u32>, one: &Use, threat: &Threat| -> Option<Part> {
        let animation = one.attacks().nth(threat.attack)?.id;
        let animation = attack(animation).unwrap_or(animation);
        Some((*bosses.get(&one.thing)?, animation, threat.part))
    };
    let mut hits: HashMap<Part, Hits> = HashMap::new();
    for fight in fights.iter() {
        for (one, tried) in fight.entry.story.uses.iter().zip(&fight.tried) {
            for threat in tried.threats.iter().filter(|one| one.hit.is_some()) {
                let Some(key) = key(&fight.bosses, one, threat) else {
                    continue;
                };
                let (farthest, delays) = hits.entry(key).or_default();
                if let Came::Close {
                    distance: Some(distance),
                    ..
                } = threat.came
                {
                    *farthest = farthest.max(distance);
                }
                delays.push(threat.delay());
            }
        }
    }
    let usual: HashMap<Part, (f32, Option<Ticks>)> = hits
        .into_iter()
        .map(|(part, (farthest, mut delays))| {
            let middle = delays.len() / 2;
            (part, (farthest, *delays.select_nth_unstable(middle).1))
        })
        .collect();
    for fight in fights {
        let story = &fight.entry.story;
        for (one, tried) in story.uses.iter().zip(&mut fight.tried) {
            for threat in &mut tried.threats {
                let known = key(&fight.bosses, one, threat).and_then(|key| usual.get(&key));
                if let Some(&(farthest, delay)) = known {
                    threat.learn(farthest, delay, &story.player, |at| {
                        story.distances.at(one.thing, at)
                    });
                }
            }
        }
    }
}

/// Counts what an attack did and finds its versions, once all uses are there.
fn finish(attack: &mut Attack) {
    for one in attack.uses.iter().filter(|one| one.could_hit()) {
        attack.hit.add(one.hit());
    }
    attack.most = attack
        .uses
        .iter()
        .filter_map(|one| one.after().filter(|left| one.counts(left.opening.from)))
        .filter_map(|left| left.landed)
        .max()
        .unwrap_or(0);
    let numbers = |attacks: &[i32]| -> Vec<Option<i32>> {
        attacks.iter().copied().map(self::attack).collect()
    };
    let mut versions: HashMap<Vec<Option<i32>>, Version> = HashMap::new();
    for one in attack.uses.iter().filter(|one| one.version.is_some()) {
        let version = versions
            .entry(numbers(&one.attacks))
            .or_insert_with(|| Version {
                attacks: one.attacks.clone(),
                parts: 0,
                uses: 0,
                elsewhere: Vec::new(),
                hit: Share::default(),
            });
        version.parts = version.parts.max(one.tried.threats.len());
        version.uses += 1;
        if one.could_hit() {
            version.hit.add(one.hit());
        }
    }
    let mut versions: Vec<_> = versions.into_iter().collect();
    versions.sort_by(|(a, one), (b, other)| other.uses.cmp(&one.uses).then_with(|| a.cmp(b)));
    let places: HashMap<_, _> = versions
        .iter()
        .enumerate()
        .map(|(place, (numbers, _))| (numbers.clone(), place))
        .collect();
    for one in &mut attack.uses {
        if one.version.is_some() {
            one.version = places.get(&numbers(&one.attacks)).copied();
        }
    }
    attack.versions = versions.into_iter().map(|(_, version)| version).collect();
}

impl Version {
    /// Whether it has these attacks, in any phase.
    pub fn is(&self, attacks: &[i32]) -> bool {
        let numbers = self.attacks.iter().copied().map(attack);
        numbers.eq(attacks.iter().copied().map(attack))
    }
}

/// The acts that the boss only picks itself in one of `phases`. An act that never came
/// in the others is only one of them when it came often enough to be compared, and also
/// would have in the others if it were as likely there.
fn only_phases(phases: usize, met: [&BTreeMap<u8, Attack>; 2]) -> HashMap<u8, usize> {
    let mut counts: BTreeMap<u8, Vec<usize>> = BTreeMap::new();
    let mut all = vec![0; phases];
    for attack in met.into_iter().flat_map(BTreeMap::values) {
        for one in attack.uses.iter().filter(|one| !one.forced) {
            counts.entry(attack.act).or_insert_with(|| vec![0; phases])[one.phase] += 1;
            all[one.phase] += 1;
        }
    }
    let only = counts.into_iter().filter_map(|(act, counts)| {
        let phase = counts.iter().position(|count| *count > 0)?;
        let elsewhere = all.iter().sum::<usize>() - all[phase];
        let alone = counts.iter().sum::<usize>() == counts[phase];
        let expected = counts[phase] * elsewhere / all[phase];
        (alone && expected.min(counts[phase]) >= FEWEST).then_some((act, phase))
    });
    only.collect()
}

/// Adds the versions that only `other` has, the same attack in the fights that don't
/// count.
fn add_versions(attack: &mut Attack, other: &Attack) {
    for (place, version) in other.versions.iter().enumerate() {
        if attack.versions.iter().any(|one| one.is(&version.attacks)) {
            continue;
        }
        let (mut parts, _) = other.threats(Which::Version(place));
        for part in &mut parts {
            part.hit = Share::default();
            part.far = 0;
            part.tries.clear();
        }
        attack.versions.push(Version {
            uses: 0,
            hit: Share::default(),
            elsewhere: parts,
            ..version.clone()
        });
    }
}

/// What the attack list begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    TimesHit,
    ShareHit,
    /// The longest usual opening.
    Opening,
    Uses,
    Ended,
    /// The most damage the player did in one opening.
    Landed,
}

/// The places of `attacks` in order, then of those that were used too rarely to
/// be compared, and of those that can't hit when it is about hits.
pub fn sorted(attacks: &[Attack], sort: Sort) -> (Vec<usize>, Vec<usize>) {
    let mut places: Vec<usize> = (0..attacks.len()).collect();
    let share = |attack: &Attack| attack.hit.share().unwrap_or(0.);
    let openings: Vec<_> = attacks
        .iter()
        .map(|attack| {
            let openings = attack.openings(Which::All, Kind::After);
            openings.all.usual().map(Usual::ticks)
        })
        .collect();
    places.sort_by(|&a, &b| {
        let opening = openings[b].cmp(&openings[a]);
        let (a, b) = (&attacks[a], &attacks[b]);
        let first = match sort {
            Sort::TimesHit => b.hit.some.cmp(&a.hit.some),
            Sort::ShareHit => share(b).total_cmp(&share(a)),
            Sort::Opening => opening,
            Sort::Landed => b.most.cmp(&a.most),
            Sort::Uses => b.uses.len().cmp(&a.uses.len()),
            Sort::Ended => b.ended.cmp(&a.ended).then(b.hit.some.cmp(&a.hit.some)),
        };
        let hits_first = match sort {
            Sort::Uses | Sort::Opening | Sort::Landed => std::cmp::Ordering::Equal,
            _ => b.can_hit().cmp(&a.can_hit()),
        };
        hits_first
            .then(first)
            .then(b.hit.all.cmp(&a.hit.all))
            .then(a.act.cmp(&b.act))
    });
    match sort {
        Sort::ShareHit => places
            .into_iter()
            .partition(|&place| attacks[place].hit.share().is_some()),
        _ => (places, Vec::new()),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::fights::{
        behavior::Why,
        book,
        scope::{Company, Filters},
    };
    use veyveytool_fights::{
        attacks::Window,
        attempt::Mark,
        contact::{Contact, PLAYER},
        gaps::Passed,
        punishes::Place,
        record::{Event, Header, Kind, Mode, Setup, Thing, Timed, Tool, Value},
        side::Side,
        weapons::Wielded,
    };
    use veyveytool_storage::Fights;

    pub const TENTH: Ticks = 1_000_000;
    /// The NPC parameters of two bosses that fight together.
    pub const ONE: u32 = 10;
    const OTHER: u32 = 20;

    /// What a fight against both has, in tenths of a second.
    #[derive(Clone, Copy)]
    pub enum Does {
        /// Someone picks an act.
        Pick(u32, u8),
        Plays(u32, i32),
        /// Someone hits the player.
        Hits(u32, i32),
        /// How far the player is from someone, in centimetres.
        Away(u32, i64),
        /// An animation of the player.
        Moves(i32),
        /// The player hits someone.
        Lands(u32, i32),
        /// The weapon in the player's right hand.
        Holds(i64),
        /// The one in their left hand.
        HoldsLeft(i64),
        /// How they hold them, see [`Setup::Grip`].
        Grips(i64),
        /// The act that a practice tool makes someone pick.
        Forces(u32, i64),
        Stamina(i64),
        /// Hits that weren't read.
        Loses(u32),
        /// Someone gets an effect.
        Gets(u32, i64),
        /// Someone never has a health bar.
        Hides(u32),
        /// Someone's health bar appears, which otherwise is there from the start.
        Comes(u32),
        /// Someone's health reaches 0.
        Falls(u32),
        /// Someone switches No Death on.
        Cheats,
        Dies,
    }
    use Does::{Away, Dies, Forces, Hits, Holds, Lands, Pick, Plays, Stamina};

    /// These fights with all that is in them.
    fn all_of(fights: &[bool]) -> Scope {
        Scope {
            fights: fights.to_vec(),
            ..Scope::default()
        }
    }

    pub fn book_of(fights: &[&[(Ticks, Does)]]) -> Book {
        book_against("1", [ONE, OTHER], fights)
    }

    /// `params` are those of the first and the second one.
    fn book_against(boss: &str, params: [u32; 2], fights: &[&[(Ticks, Does)]]) -> Book {
        let folder = tempfile::tempdir().unwrap();
        let store = Fights::open(folder.path()).unwrap();
        for (turn, fight) in (0..).zip(fights) {
            let header = Header {
                game: "elden-ring".into(),
                boss: boss.into(),
                boss_name: "Two of them".into(),
                category: crate::fights::NORMAL,
                mode: Mode::Attempt,
                began_at: turn,
                game_version: String::new(),
            };
            let mut events = vec![(0, Event::Mark(Mark::Began))];
            for (number, param) in (1..).zip(params) {
                let hides = |does: &Does| matches!(does, Does::Hides(thing) if *thing == number);
                let hidden = fight.iter().any(|(_, does)| hides(does));
                let thing = Thing {
                    number,
                    kind: if hidden { Kind::Other } else { Kind::Boss },
                    model: 0,
                    param,
                    owner: None,
                };
                events.push((0, Event::Thing(thing)));
                if hidden {
                    continue;
                }
                let bar = Mark::Bar {
                    thing: number,
                    name: 1,
                };
                let comes = fight
                    .iter()
                    .find(|(_, does)| matches!(does, Does::Comes(thing) if *thing == number));
                events.push((comes.map_or(0, |(at, _)| *at), Event::Mark(bar)));
            }
            let hit = |attacker, victim, damage, hp_before| {
                Event::Contact(Contact {
                    attacker: Some(attacker),
                    victim,
                    attack: 1,
                    player_table: attacker == PLAYER,
                    landed: true,
                    damage,
                    stamina_damage: 0,
                    stagger: 0,
                    hp_before: Some(hp_before),
                    caller: 0,
                    switches: 0,
                    record: Vec::new(),
                })
            };
            let changed = |thing, value, detail, now| Event::Changed {
                thing,
                value,
                detail,
                now,
            };
            for &(at, does) in *fight {
                let event = match does {
                    Does::Comes(_) | Does::Hides(_) => continue,
                    Pick(thing, act) => Event::Act {
                        thing,
                        act,
                        distance: 0.,
                        angle: 0.,
                        memory: Vec::new(),
                    },
                    Plays(thing, id) => Event::Animation {
                        thing,
                        id,
                        from: 0.,
                        length: 1.,
                        over: false,
                    },
                    Does::Moves(id) => Event::Animation {
                        thing: PLAYER,
                        id,
                        from: 0.,
                        length: 1.,
                        over: false,
                    },
                    Away(thing, now) => changed(thing, Value::Distance, 0, now),
                    // The first right weapon comes after the first left one.
                    Holds(weapon) => changed(PLAYER, Value::Equipment, 1, weapon),
                    Does::HoldsLeft(weapon) => changed(PLAYER, Value::Equipment, 0, weapon),
                    Does::Grips(grip) => changed(PLAYER, Value::Setup, Setup::Grip as i64, grip),
                    Forces(thing, act) => changed(thing, Value::Tool, Tool::ForcedAct as i64, act),
                    Stamina(now) => changed(PLAYER, Value::Stamina, 0, now),
                    Hits(thing, hp_before) => hit(thing, PLAYER, 100, hp_before),
                    Lands(thing, damage) => hit(PLAYER, thing, damage, 9000),
                    Does::Loses(hits) => Event::Missed { hits, frames: 1 },
                    Does::Cheats => changed(PLAYER, Value::Tool, Tool::NoDeath as i64, 1),
                    Does::Gets(thing, effect) => changed(thing, Value::Effect, effect, 1),
                    Does::Falls(thing) => Event::Mark(Mark::Down { thing, down: true }),
                    Dies => Event::Mark(Mark::PlayerDied),
                };
                events.push((at, event));
            }
            events.push((500, Event::Mark(Mark::PlayerLeft)));
            events.sort_by_key(|(at, _)| *at);
            let events = events.into_iter().map(|(at, event)| Timed {
                at: at * TENTH,
                event,
            });
            let (id, _) = store.begin(&header).unwrap();
            store.add(id, 0, events.collect::<Vec<_>>()).unwrap();
            store.finish(id).unwrap();
        }
        book::load(&store, "elden-ring", None, None, None).unwrap()
    }

    /// What the first boss does with act 7, when its attack 3000 can hit in `window`.
    fn attack_with(book: &Book, window: Window) -> Attack {
        list_with(book, window).met.remove(0)
    }

    /// The same with everything else it does.
    fn list_with(book: &Book, window: Window) -> Attacks {
        list_in(book, &all_of(&vec![true; book.entries.len()]), window)
    }

    fn list_in(book: &Book, scope: &Scope, window: Window) -> Attacks {
        list_of(book, scope, vec![window])
    }

    /// The same when each of these is a part of the attack.
    fn list_of(book: &Book, scope: &Scope, parts: Vec<Window>) -> Attacks {
        let form = Form {
            moves: Some(Moves::new([(3000, parts)])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let lists = list(book, scope, &forms, &[]).0;
        lists.into_iter().find(|list| list.param == ONE).unwrap()
    }

    fn lists(book: &Book) -> Vec<Attacks> {
        list(
            book,
            &all_of(&vec![true; book.entries.len()]),
            &HashMap::new(),
            &[],
        )
        .0
    }

    #[test]
    fn a_boss_is_alone_once_the_other_one_fell() {
        let use_ = |at, thing| [(at, Pick(thing, 7)), (at, Plays(thing, 3000))];
        let fight = [
            &use_(10, 1)[..],
            &use_(20, 2),
            &[(30, Does::Falls(2))],
            &use_(40, 1),
            &use_(60, 1),
        ];
        let book = book_of(&[&fight.concat()]);
        assert_eq!(book.together, 2);
        let uses = |company| {
            let scope = Scope {
                company,
                ..all_of(&[true])
            };
            let lists = list(&book, &scope, &HashMap::new(), &[]).0;
            [ONE, OTHER].map(|param| {
                let list = lists.iter().find(|list| list.param == param).unwrap();
                list.met.iter().map(|one| one.uses.len()).sum::<usize>()
            })
        };
        assert_eq!(uses(Company::Any), [3, 1]);
        assert_eq!(uses(Company::Together), [1, 1]);
        assert_eq!(uses(Company::Alone), [2, 0]);
    }

    /// The first one goes away with health left.
    #[test]
    fn a_form_that_follows_another_one_is_never_with_it() {
        let fight = [
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (100, Does::Comes(2)),
            (110, Pick(2, 7)),
            (110, Plays(2, 3000)),
        ];
        assert_eq!(book_of(&[&fight]).together, 1);
    }

    #[test]
    fn bosses_with_the_same_attacks_share_a_list() {
        let fight = [
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (12, Hits(1, 500)),
            (30, Pick(2, 7)),
            (30, Plays(2, 3000)),
        ];
        let book = book_of(&[&fight]);
        let form = |attack| {
            let acts = BTreeMap::from([(7, vec![attack])]);
            Arc::new(Form {
                acts,
                ..Form::default()
            })
        };
        let lists = |other| {
            let forms = HashMap::from([(ONE, form(3000)), (OTHER, form(other))]);
            let lists = list(&book, &all_of(&[true]), &forms, &[]).0;
            let uses = |list: &Attacks| (list.param, list.met[0].uses.len());
            lists.iter().map(uses).collect::<Vec<_>>()
        };
        assert_eq!(lists(3000), [(ONE, 2)]);
        assert_eq!(lists(3001), [(ONE, 1), (OTHER, 1)]);
    }

    #[test]
    fn each_boss_has_its_own_uses_of_the_same_act() {
        let book = book_of(&[&[
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (12, Pick(2, 7)),
            (12, Plays(2, 3000)),
            // Spirit ashes pick acts as well.
            (13, Pick(3, 7)),
            (13, Plays(3, 3000)),
            // Both are attacking when the second one kills.
            (15, Hits(2, 100)),
            (15, Dies),
        ]]);
        assert_eq!(book.entries[0].story.uses.len(), 2);
        let lists = lists(&book);
        // The one that hit comes first.
        let params: Vec<u32> = lists.iter().map(|list| list.param).collect();
        assert_eq!(params, [OTHER, ONE]);
        let did: Vec<_> = lists.iter().map(|list| &list.met[0]).collect();
        assert_eq!((did[0].hit.some, did[0].ended), (1, 1));
        assert_eq!((did[1].hit.some, did[1].ended), (0, 0));
        assert_eq!((did[0].hit.all, did[1].hit.all), (1, 1));
    }

    #[test]
    fn combos_that_go_on_differently_are_versions_and_cut_ones_are_not() {
        let combo = |at, second| {
            [
                (at, Pick(1, 7)),
                (at, Plays(1, 3000)),
                (at + 10, Plays(1, second)),
                (at + 20, Plays(1, 0)),
            ]
        };
        let mut fight = Vec::new();
        fight.extend(combo(10, 3001));
        fight.extend(combo(50, 3002));
        // The player attacks and rolls while that one comes.
        fight.extend([(62, Does::Moves(30_000)), (66, Does::Moves(27_100))]);
        // The same in another phase.
        fight.extend(combo(100, 1_003_002));
        fight.extend([
            (150, Pick(1, 7)),
            (150, Plays(1, 3000)),
            // A stagger halfway through.
            (155, Plays(1, 8000)),
        ]);
        let lists = lists(&book_of(&[&fight]));
        let attack = &lists.iter().find(|list| list.param == ONE).unwrap().met[0];
        let versions: Vec<_> = attack
            .versions
            .iter()
            .map(|version| (version.attacks.clone(), version.hit.all))
            .collect();
        assert_eq!(versions, [(vec![3000, 3002], 2), (vec![3000, 3001], 1)]);
        assert_eq!(attack.count(Which::Interrupted), 1);
        // The first attack is the same part in all of them.
        let (parts, _) = attack.threats(Which::All);
        let parts: Vec<_> = parts
            .iter()
            .map(|part| (part.animation, part.at / TENTH, part.hit.all))
            .collect();
        assert_eq!(parts, [(3000, 0, 4), (3001, 10, 1), (3002, 10, 2)]);
        // It is only the second part of its own version.
        let part = PartId {
            attack: 3002,
            nth: 0,
            part: 0,
        };
        let rows = attack.punishes(Which::All, &HashMap::new());
        let places: Vec<_> = rows.iter().map(|row| row.key.place).collect();
        assert_eq!(places, [Place::During(part, part)]);
    }

    #[test]
    fn only_fights_that_count_are_in_the_numbers() {
        let fight = [(10, Pick(1, 7)), (10, Plays(1, 3000)), (12, Hits(1, 500))];
        // The other one goes on, and has an act that the first never has.
        let mut other = fight.to_vec();
        other.extend([
            (15, Plays(1, 3001)),
            (17, Hits(1, 400)),
            (30, Pick(1, 8)),
            (30, Plays(1, 3002)),
            (50, Pick(2, 7)),
            (50, Plays(2, 3000)),
        ]);
        let book = book_of(&[&other, &fight]);
        let lists = list(&book, &all_of(&[false, true]), &HashMap::new(), &[]).0;
        let one = lists.iter().find(|list| list.param == ONE).unwrap();
        let met = &one.met[0];
        assert_eq!((one.met.len(), met.hit.all), (1, 1));
        assert_eq!(met.uses[0].entry, 1);
        // What the boss can do is known from it, but not how the player did.
        let versions: Vec<_> = met
            .versions
            .iter()
            .map(|one| (one.uses, one.parts))
            .collect();
        assert_eq!(versions, [(1, 1), (0, 2)]);
        let (parts, _) = met.shown_threats(Which::Version(1), &Form::default());
        let parts: Vec<_> = parts
            .iter()
            .map(|part| (part.at / TENTH, part.hit.all, part.tries.len()))
            .collect();
        assert_eq!(parts, [(2, 0, 0), (7, 0, 0)]);
        assert_eq!((one.unseen.len(), one.unseen[0].act), (1, 8));
        let second = lists.iter().find(|list| list.param == OTHER).unwrap();
        assert_eq!((second.met.len(), second.unseen.len()), (0, 1));
    }

    #[test]
    fn filters_leave_out_what_the_player_did_but_not_what_the_boss_can_do() {
        let fight = [
            (0, Holds(100)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (12, Hits(1, 500)),
            (15, Plays(1, 3001)),
            (25, Plays(1, 0)),
            (50, Pick(1, 7)),
            (50, Plays(1, 3000)),
            // This would have been deadly, and the attack goes on.
            (52, Hits(1, 100)),
            (55, Plays(1, 3001)),
            (57, Hits(1, 500)),
            (65, Plays(1, 0)),
            (70, Holds(200)),
            (90, Pick(1, 7)),
            (90, Plays(1, 3000)),
            (99, Plays(1, 0)),
        ];
        let mut unsure = fight.to_vec();
        unsure.extend([(0, Does::Cheats), (0, Does::Loses(1))]);
        let mut book = book_of(&[&fight, &unsure, &fight]);
        book.entries[2].mode = Mode::Practice;
        let scope = |fights: [bool; 3], filters| Scope {
            fights: fights.to_vec(),
            filters,
            ..Scope::default()
        };
        // How often it was used, and how often it and its two parts hit.
        let numbers = |scope: &Scope| {
            let list = list(&book, scope, &HashMap::new(), &[]).0.remove(0);
            let attack = &list.met[0];
            let (parts, _) = attack.threats(Which::All);
            let hits = parts.iter().map(|part| part.hit);
            let hits: Vec<_> = [attack.hit].into_iter().chain(hits).collect();
            (
                attack.uses.len(),
                hits.iter()
                    .map(|hit| (hit.some, hit.all))
                    .collect::<Vec<_>>(),
            )
        };
        let first = [true, false, false];
        let everything = scope(first, Filters::default());
        assert_eq!(numbers(&everything), (3, vec![(2, 3), (2, 3), (1, 2)]));
        assert_eq!(everything.uses(&book), 3);
        let before = Filters {
            before_failing: true,
            ..Filters::default()
        };
        // The hit that failed it still counts, but nothing after that.
        let numbers_before = (3, vec![(2, 2), (2, 2), (0, 1)]);
        assert_eq!(numbers(&scope(first, before)), numbers_before);
        assert_eq!(scope(first, before).uses(&book), 2);
        // Practice only tells what the boss does.
        let (uses, hits) = numbers(&scope([true, false, true], before));
        assert_eq!((uses, hits), (6, numbers_before.1));
        assert_eq!(scope([false, false, true], before).uses(&book), 0);
        // With the other weapon there is only the last attack.
        let other = Filters {
            weapon: Some(200),
            ..Filters::default()
        };
        assert_eq!(numbers(&scope(first, other)), (1, vec![(0, 1), (0, 1)]));
        let third = Filters {
            weapon: Some(300),
            ..Filters::default()
        };
        assert!(book.entries.iter().all(|entry| !third.has(entry)));
        // Whatever is unsure can be left out for each reason alone.
        for (no_death, missing) in [(true, false), (false, true)] {
            let sure = Filters {
                no_death,
                missing,
                ..Filters::default()
            };
            let has: Vec<bool> = book.entries.iter().map(|entry| sure.has(entry)).collect();
            assert_eq!(has, [true, false, true]);
        }
    }

    #[test]
    fn phases_have_their_own_attacks() {
        // Morgott, and the effect that he gets when the second phase begins.
        const MORGOTT: (&str, [u32; 2]) = ("11000800", [21_300_534, OTHER]);
        const CHANGED: i64 = 16_208;
        let fight = |phases: [&[u8]; 2]| {
            let mut fight = Vec::new();
            for (at, act) in (1..).map(|turn| turn * 20).zip(phases.concat()) {
                if at == 20 * (phases[0].len() as Ticks + 1) {
                    fight.push((at, Does::Gets(1, CHANGED)));
                }
                fight.extend([
                    (at, Pick(1, act)),
                    (at, Plays(1, 3000)),
                    (at + 9, Plays(1, 0)),
                ]);
            }
            fight
        };
        // An act that came only twice says nothing, however long the first phase was.
        let twice = fight([&[7; 20], &[7, 9, 9]]);
        let rare = lists(&book_against(MORGOTT.0, MORGOTT.1, &[&twice])).remove(0);
        assert_eq!(rare.met[1].phase, None);
        let fight = fight([&[7, 7, 7, 7, 7, 7, 7, 7, 9], &[7, 7, 8, 8, 8, 8, 8, 8]]);
        let book = book_against(MORGOTT.0, MORGOTT.1, &[&fight]);
        assert_eq!(book.phases, ["Phase 1", "Phase 2"]);
        assert_eq!(book.phase_forms(), None);
        let met = |phase| {
            let scope = Scope {
                phase,
                ..all_of(&[true])
            };
            let list = list(&book, &scope, &HashMap::new(), &[]).0.remove(0);
            let met = list
                .met
                .iter()
                .map(|one| (one.act, one.uses.len(), one.phase));
            (met.collect::<Vec<_>>(), list.unseen.len())
        };
        // The one that came only once in the first phase could come in both.
        let all = vec![(7, 10, None), (8, 6, Some(1)), (9, 1, None)];
        assert_eq!(met(None), (all, 0));
        assert_eq!(met(Some(0)), (vec![(7, 8, None), (9, 1, None)], 1));
        assert_eq!(met(Some(1)), (vec![(7, 2, None), (8, 6, Some(1))], 1));
    }

    #[test]
    fn a_form_belongs_to_a_phase_when_it_is_alone_in_it() {
        // Beast Clergyman, and Maliketh.
        const FORMS: [u32; 2] = [21_100_072, 21_101_072];
        let use_ = |at, thing| [(at, Pick(thing, 7)), (at, Plays(thing, 3000))];
        let forms =
            |fight: &[(Ticks, Does)]| book_against("13000800", FORMS, &[fight]).phase_forms();
        let mut fight = [use_(20, 1), use_(100, 2)].concat();
        assert_eq!(forms(&fight), Some(FORMS.to_vec()));
        fight.extend(use_(140, 1));
        assert_eq!(
            forms(&fight),
            None,
            "both of them are there in the second one"
        );
    }

    /// The first form of the Fire Giant has no health bar. It belongs to the second one,
    /// which waits under the ground.
    #[test]
    fn a_form_without_a_health_bar_is_the_boss_while_it_fights() {
        const FORMS: [u32; 2] = [47_601_050, 47_600_050];
        let use_ = |at, thing| {
            [
                (at, Pick(thing, 7)),
                (at, Plays(thing, 3000)),
                (at + 9, Plays(thing, 0)),
            ]
        };
        let fight = [
            vec![(0, Does::Hides(2))],
            use_(20, 2).to_vec(),
            vec![(60, Does::Gets(2, 12_705))],
            use_(80, 2).to_vec(),
            use_(200, 1).to_vec(),
        ];
        let book = book_against("1252520800", FORMS, &[&fight.concat()]);
        assert_eq!(book.phases, ["Phase 1", "Phase 1.5", "Phase 2"]);
        let entry = &book.entries[0];
        let began: Vec<Ticks> = entry.phases.iter().map(|one| one.began / TENTH).collect();
        assert_eq!(began, [0, 60, 200]);
        let uses = entry.story.uses.iter();
        let uses: Vec<_> = uses
            .map(|one| (one.thing, entry.phase(one.at), entry.story.has_company(one)))
            .collect();
        assert_eq!(uses, [(2, 0, false), (2, 1, false), (1, 2, false)]);
        assert_eq!(book.together, 1);
    }

    #[test]
    fn attacks_that_never_got_to_the_player_say_nothing_about_dodging() {
        // Each time from another distance. The game's files say 4 m, but it hits
        // once at 5 m.
        let fights = [300, 460, 500, 520, 900].map(|away| {
            let mut fight = vec![
                (0, Away(1, away)),
                (0, Does::Moves(20_100)),
                (10, Pick(1, 7)),
                (10, Plays(1, 3000)),
                // A roll.
                (18, Does::Moves(27_100)),
                (40, Plays(1, 0)),
            ];
            if away == 500 {
                fight.push((20, Hits(1, 900)));
            }
            fight
        });
        let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        let window = Window {
            from: 1.,
            until: 1.2,
            attacks: vec![1],
            reach: vec![4.; 6],
            is_melee: true,
        };
        let attack = attack_with(&book, window);
        // 5.2 and 9 m are too far.
        assert_eq!(attack.uses.len(), 5);
        assert_eq!((attack.hit.some, attack.hit.all), (1, 3));
        let (parts, _) = attack.threats(Which::All);
        assert_eq!((parts[0].hit.all, parts[0].far), (3, 2));
        let ways = parts[0].ways();
        assert_eq!(ways.len(), 1);
        assert_eq!((ways[0].doing, ways[0].hit), (Doing::Rolling, attack.hit));
        assert!(
            ways[0]
                .tries
                .iter()
                .all(|one| (one.lead - 0.2).abs() < 0.01)
        );
    }

    #[test]
    fn dodging_what_would_have_missed_anyway_does_not_count() {
        const ROLL: i32 = 27_100;
        const WALK: i32 = 20_100;
        // What they did, how close it came and would have come without a dodge, and whether
        // it hit.
        let tries = [
            (ROLL, None, -0.1, false),
            (ROLL, Some(0.6), 0.15, false),
            (ROLL, Some(-0.1), 0.5, true),
            // For nothing.
            (ROLL, Some(0.6), 0.5, false),
            // It should have hit, so nothing is known about it.
            (ROLL, Some(-0.1), 0.5, false),
            (WALK, Some(0.5), 0.5, false),
        ];
        let fights = tries.map(|(moves, _, _, hits)| {
            let mut fight = vec![
                (0, Away(1, 300)),
                (0, Does::Moves(WALK)),
                (10, Pick(1, 7)),
                (10, Plays(1, 3000)),
                (18, Does::Moves(moves)),
            ];
            if hits {
                fight.push((21, Hits(1, 900)));
            }
            fight
        });
        let mut book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        for (entry, (_, gap, gap_undodged, _)) in book.entries.iter_mut().zip(tries) {
            let passed = Passed {
                thing: 1,
                from: 20 * TENTH,
                until: 22 * TENTH,
                animation: 3000,
                attack: 1,
                gap,
                gap_to_all: gap.unwrap_or(-0.1),
                gap_undodged,
                angle: 0.,
            };
            entry.strokes = Arc::new(Stroke::all(&[passed], &entry.story.events));
        }
        let window = Window {
            from: 1.,
            until: 1.2,
            attacks: vec![1],
            reach: vec![4.; 6],
            is_melee: true,
        };
        let (parts, _) = attack_with(&book, window).threats(Which::All);
        let ways = parts[0].ways();
        let ways = ways.iter().map(|way| {
            let Share { some, all } = way.hit;
            (way.doing, (some, all), way.for_nothing, way.tries.len())
        });
        assert_eq!(
            ways.collect::<Vec<_>>(),
            [
                (Doing::Rolling, (1, 4), 1, 5),
                (Doing::Walking, (0, 1), 0, 1)
            ]
        );
    }

    #[test]
    fn a_blind_spot_lasts_until_an_attack_there_needs_a_dodge() {
        const ROLL: i32 = 27_100;
        // It attacks every 3 s and can hit from 0.5 to 0.7 s after that. The player walks
        // 2 m behind it, and it misses them by 10, 50, 30 and 10 cm.
        let begins = [10, 40, 70, 100];
        let openings = |smallest_gap, extra: &[(Ticks, Does)]| {
            let mut fight = vec![(0, Away(1, 200)), (0, Does::Moves(20_100))];
            for (at, act) in begins.into_iter().zip([7, 7, 7, 8]) {
                fight.extend([(at, Pick(1, act)), (at, Plays(1, 3000))]);
            }
            fight.push((130, Plays(1, 0)));
            fight.extend_from_slice(extra);
            fight.sort_by_key(|(at, _)| *at);
            let mut book = book_of(&[&fight]);
            let passed = begins.into_iter().zip([0.1, 0.5, 0.3, 0.1]);
            let passed = passed.map(|(at, gap)| Passed {
                thing: 1,
                from: (at + 5) * TENTH,
                until: (at + 7) * TENTH,
                animation: 3000,
                attack: 1,
                gap: Some(gap),
                gap_to_all: gap,
                gap_undodged: gap,
                angle: 3.,
            });
            let entry = &mut book.entries[0];
            let passed: Vec<_> = passed.collect();
            entry.strokes = Arc::new(Stroke::all(&passed, &entry.story.events));
            let window = Window {
                from: 0.5,
                until: 0.7,
                attacks: vec![1],
                reach: vec![4.; 6],
                is_melee: true,
            };
            let form = Form {
                moves: Some(Moves::new([(3000, vec![window])])),
                ..Form::default()
            };
            let scope = Scope {
                smallest_gap,
                ..all_of(&[true])
            };
            let forms = HashMap::from([(ONE, Arc::new(form))]);
            let list = list(&book, &scope, &forms, &[]).0.remove(0);
            let uses = list.met.iter().flat_map(|attack| &attack.uses);
            let openings = uses.flat_map(|one| {
                let openings = one.openings.iter();
                let blind =
                    openings.filter(|left| left.kind == openings::Kind::BlindSpot(Side::Behind));
                blind.map(|left| {
                    let Opening {
                        from, until, cut, ..
                    } = left.opening;
                    (one.at / TENTH, from / TENTH, until / TENTH, cut)
                })
            });
            openings.collect::<Vec<_>>()
        };
        // From when the second attack begins until the last one can hit. The third one is
        // the same act, so that it counts once.
        assert_eq!(openings(20, &[]), [(40, 40, 105, false)]);
        assert_eq!(openings(40, &[]), [(40, 40, 75, false)]);
        assert_eq!(openings(60, &[]), []);
        let rolls = [(73, Does::Moves(ROLL)), (80, Does::Moves(20_100))];
        assert_eq!(openings(20, &rolls), [(40, 40, 75, false)]);
        // They go away after the second attack and come back after the third.
        let leaves = [(60, Away(1, 900)), (90, Away(1, 200))];
        assert_eq!(openings(20, &leaves), [(40, 40, 60, true)]);
        // They only come close during the third.
        let comes = [(1, Away(1, 900)), (72, Away(1, 900)), (73, Away(1, 200))];
        assert_eq!(openings(20, &comes), [(70, 72, 105, false)]);
    }

    #[test]
    fn what_was_shot_is_avoided_when_it_lands() {
        let shot = |hits: Option<(Ticks, Does)>| {
            let mut fight = vec![
                (0, Away(1, 700)),
                (0, Does::Moves(20_100)),
                (10, Pick(1, 7)),
                (10, Plays(1, 3000)),
                (42, Does::Moves(27_100)),
                (60, Plays(1, 0)),
            ];
            fight.extend(hits);
            fight
        };
        let fights = [shot(Some((45, Hits(1, 900)))), shot(None)];
        let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        let window = Window {
            from: 0.,
            until: 0.1,
            attacks: vec![1],
            reach: vec![2.; 3],
            is_melee: true,
        };
        let attack = attack_with(&book, window);
        let (parts, _) = attack.threats(Which::All);
        assert_eq!(parts[0].at, 35 * TENTH);
        let ways = parts[0].ways();
        assert_eq!(ways.len(), 1);
        assert_eq!(ways[0].doing, Doing::Rolling);
        assert_eq!((ways[0].hit.some, ways[0].hit.all), (1, 2));
    }

    #[test]
    fn a_hit_belongs_to_the_attack_that_shot_it_everywhere() {
        let window = |attack| Window {
            from: 0.,
            until: 0.1,
            attacks: vec![attack],
            reach: Vec::new(),
            is_melee: true,
        };
        let moves = Moves::new([(3000, vec![window(1)]), (3001, vec![window(2)])]);
        let form = Form {
            moves: Some(moves),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let mut book = book_of(&[&[
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (30, Pick(1, 8)),
            (30, Plays(1, 3001)),
            (35, Hits(1, 100)),
            (35, Dies),
        ]]);
        let fatal = |book: &Book, act| {
            let act = book::BossAct { param: ONE, act };
            assert_eq!(book.entries[0].fatal, Some(book::Fatal::Act(act)));
        };
        // All that is known without the game's files is what went on by then.
        fatal(&book, 8);
        assert!(book.learn(&forms) && !book.learn(&forms));
        fatal(&book, 7);
        let entry = &book.entries[0];
        let lines = book::moments(&entry.story.events, entry);
        let hit = lines.iter().filter(|line| !line.taken.is_empty());
        assert_eq!(hit.map(|line| line.used).collect::<Vec<_>>(), [Some(0)]);
        let list = list(&book, &all_of(&[true]), &forms, &[]).0.remove(0);
        let ended = list
            .met
            .iter()
            .map(|one| (one.act, one.hit.some, one.ended));
        assert_eq!(ended.collect::<Vec<_>>(), [(7, 1, 1), (8, 0, 0)]);
    }

    /// An attack that can hit until 1.7 s, and the next one that can from 6.5 s on,
    /// with what the player does and how things are.
    fn opening(extra: &[(Ticks, Does)]) -> Vec<(Ticks, Does)> {
        let mut fight = vec![
            (0, Holds(100)),
            (0, Stamina(90)),
            (0, Away(1, 200)),
            (0, Does::Moves(20_100)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (60, Pick(1, 8)),
            (60, Plays(1, 3000)),
        ];
        fight.extend(extra);
        fight.sort_by_key(|(at, _)| *at);
        fight
    }

    fn window() -> Window {
        Window {
            from: 0.5,
            until: 0.7,
            attacks: vec![1],
            reach: vec![9.; 3],
            is_melee: true,
        }
    }

    #[test]
    fn a_punish_counts_its_misses_and_shows_which_openings_were_missed() {
        // A heavy attack until the player rolls, a second later.
        let punish = [(20, Does::Moves(30_500)), (30, Does::Moves(27_100))];
        let fights = [
            opening(&[punish[0], (25, Lands(1, 300)), punish[1]]),
            opening(&punish),
            // From here on, they wait: with all they need, and then without.
            opening(&[]),
            opening(&[(0, Away(1, 800))]),
            opening(&[(0, Holds(200))]),
            opening(&[(0, Stamina(0))]),
            opening(&[(22, Does::Moves(50_000)), (40, Does::Moves(20_100))]),
            // The next attack comes after 0.6 s.
            opening(&[(18, Pick(1, 8)), (18, Plays(1, 3000))]),
        ];
        let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        let attack = attack_with(&book, window());
        let measured = crate::fights::punishes::measured(&book, &[]);
        let rows = attack.punishes(Which::All, &measured);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        let sword = Wielded::One {
            weapon: 100,
            two_handed: false,
        };
        assert_eq!(row.key.moves.wielded, sword);
        assert_eq!((row.landed.some, row.landed.all), (1, 2));
        assert_eq!(row.damage, 150.);
        assert_eq!((row.start, row.end()), (10 * TENTH, Some(20 * TENTH)));
        assert_eq!(attack.missed(Which::All), [2]);
    }

    #[test]
    fn attacks_with_each_weapon_have_their_own_numbers() {
        // An R1 with the dagger in their right hand, and one with the fist weapon in their
        // left hand once they hold that in both.
        const DAGGER: i64 = 100;
        const FIST: i64 = 200;
        let fight = |grip, attack, damage| {
            opening(&[
                (0, Does::HoldsLeft(FIST)),
                (0, Does::Grips(grip)),
                (20, Does::Moves(attack)),
                (25, Lands(1, damage)),
                (30, Does::Moves(27_100)),
            ])
        };
        let fights = [fight(1, 30_000, 100), fight(2, 32_000, 400)];
        let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        let shown = |weapon| {
            let filters = Filters {
                weapon,
                ..Filters::default()
            };
            let scope = Scope {
                filters,
                ..all_of(&[true; 2])
            };
            let list = list_in(&book, &scope, window());
            let rows = list.met[0].punishes(Which::All, &list.measured);
            let rows = rows.iter().map(|row| {
                let wielded = row.key.moves.wielded;
                let measured = list.measured[&row.key.moves].damage;
                (wielded, row.landed.all, row.damage, measured)
            });
            let mut rows: Vec<_> = rows.collect();
            rows.sort_by(|a, b| a.2.total_cmp(&b.2));
            let openings = list.met[0].openings(Which::All, openings::Kind::After);
            (rows, openings.damage)
        };
        let one = |weapon, two_handed| Wielded::One { weapon, two_handed };
        let dagger = (one(DAGGER, false), 1, 100., 100.);
        let fist = (one(FIST, true), 1, 400., 400.);
        assert_eq!(shown(None), (vec![dagger, fist], 250.));
        // Both were in a hand all the time, but only one of them attacked each time.
        assert_eq!(shown(Some(DAGGER)), (vec![dagger], 100.));
        assert_eq!(shown(Some(FIST)), (vec![fist], 400.));
    }

    #[test]
    fn openings_before_failing_end_when_the_attempt_failed() {
        // It fails 1.3 s after the last part, and then the player attacks. The first
        // one fails before the opening, and practice doesn't count at all.
        let fight = |fails| opening(&[(fails, Hits(2, 100)), (35, Does::Moves(30_500))]);
        let mut book = book_of(&[&fight(15), &fight(30), &fight(30)]);
        book.entries[2].mode = Mode::Practice;
        let filters = Filters {
            before_failing: true,
            ..Filters::default()
        };
        let scope = Scope {
            filters,
            ..all_of(&[true; 3])
        };
        let list = list_in(&book, &scope, window());
        let openings = |attacked| {
            let openings = list.met[0].openings(Which::All, openings::Kind::After);
            let lengths = if attacked {
                openings.attacked
            } else {
                openings.all
            };
            (lengths.len(), lengths.usual())
        };
        assert_eq!(openings(false), (1, Some(Usual::AtLeast(13 * TENTH))));
        assert_eq!(openings(true), (0, None));
        // What once took them a second would have fit before one of them failed.
        let punish = [
            (20, Does::Moves(30_500)),
            (25, Lands(1, 300)),
            (30, Does::Moves(27_100)),
        ];
        let book = book_of(&[&opening(&punish), &fight(22), &fight(30)]);
        let list = list_in(&book, &scope, window());
        assert_eq!(list.met[0].missed(Which::All), [2]);
    }

    #[test]
    fn a_punish_went_best_when_nothing_hit_back() {
        let punish = |hits: &[(Ticks, Does)]| {
            let mut fight = opening(&[(20, Does::Moves(30_500)), (30, Does::Moves(27_100))]);
            fight.extend(hits);
            fight.sort_by_key(|(at, _)| *at);
            fight
        };
        let fights = [
            punish(&[(25, Lands(1, 900)), (26, Hits(1, 100))]),
            punish(&[(25, Lands(1, 300))]),
            punish(&[(25, Lands(1, 400))]),
            punish(&[]),
        ];
        let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
        let attack = attack_with(&book, window());
        let key = attack.punishes(Which::All, &HashMap::new()).remove(0).key;
        let (used, at) = attack.best(Which::All, &key).unwrap();
        assert_eq!((attack.uses[used].entry, at), (2, 20 * TENTH));
    }

    #[test]
    fn a_move_takes_as_long_as_when_all_of_it_hit() {
        /// Somebody else who takes part.
        const ADD: u32 = 3;
        // Two light attacks.
        let combo = |at, hits: &[Ticks], until| {
            let mut fight = vec![
                (at, Does::Moves(30_000)),
                (at + 7, Does::Moves(30_010)),
                (until, Does::Moves(27_100)),
            ];
            fight.extend(hits.iter().map(|hit| (*hit, Lands(1, 100))));
            fight
        };
        let mut fight = vec![(0, Holds(100)), (0, Away(1, 200))];
        fight.extend(combo(20, &[24, 31], 36));
        // The player rolls before the second one hits.
        fight.extend(combo(50, &[54], 58));
        fight.extend([
            (70, Does::Moves(30_500)),
            (75, Lands(ADD, 100)),
            (80, Does::Moves(27_100)),
        ]);
        let measured = crate::fights::punishes::measured(&book_of(&[&fight]), &[]);
        let found: Vec<_> = measured
            .iter()
            .map(|(one, measured)| (one.name(), measured.until_dodge()))
            .collect();
        assert_eq!(found, [("R1 × 2".into(), Some(16 * TENTH))]);
    }

    #[test]
    fn an_opening_that_a_stagger_ends_would_have_been_longer() {
        let mut fight = opening(&[]);
        // The next attack is staggered, 0.8 s after the last part.
        fight.extend([(65, Pick(1, 8)), (75, Plays(1, 8000))]);
        let list = list_with(&book_of(&[&fight]), window());
        let usual = |place: usize| {
            list.met[place]
                .openings(Which::All, openings::Kind::After)
                .all
                .usual()
        };
        // Until the next one can hit, half a second after it begins.
        assert_eq!(usual(0), Some(Usual::Is(48 * TENTH)));
        assert_eq!(usual(1), Some(Usual::AtLeast(8 * TENTH)));
    }

    #[test]
    fn what_worked_elsewhere_should_fit_with_time_reach_and_stamina() {
        // Two light attacks after act 7, which take 80 stamina. Then act 8 comes,
        // after which nothing was tried.
        let fight = |away, stamina| {
            opening(&[
                (20, Does::Moves(30_000)),
                (23, Lands(1, 100)),
                (23, Stamina(50)),
                (26, Does::Moves(30_010)),
                (29, Lands(1, 200)),
                (29, Stamina(10)),
                (33, Does::Moves(27_100)),
                (55, Stamina(stamina)),
                (59, Away(1, away)),
            ])
        };
        let fitting_with = |fight: &[(Ticks, Does)], rules: &[Rule]| {
            let book = book_of(&[fight]);
            let form = Form {
                moves: Some(Moves::new([(3000, vec![window()])])),
                ..Form::default()
            };
            let forms = HashMap::from([(ONE, Arc::new(form))]);
            let list = list(&book, &all_of(&[true]), &forms, rules).0.remove(0);
            [0, 1].map(|place| list.met[place].should_fit(Which::All, &list.measured))
        };
        let fitting = |fight: &[(Ticks, Does)]| fitting_with(fight, &[]);
        let [tried, never] = fitting(&fight(200, 90));
        assert!(tried.is_empty(), "it was tried there: {tried:?}");
        assert_eq!(never.len(), 1);
        let row = &never[0];
        assert_eq!(row.key.moves.name(), "R1 × 2");
        assert_eq!((row.key.place, row.key.parts), (Place::After, 1));
        assert_eq!((row.damage, row.landed.all), (300., 0));
        // The attack is over after 0.7 s, and what is left of a roll takes 0.4 s.
        assert_eq!(row.start, 11 * TENTH);
        // Without rolling, nobody knows yet when it can be dodged after it.
        assert!(fitting_with(&fight(200, 90), &[Rule::NoRoll])[1].is_empty());
        assert_eq!(fitting_with(&fight(200, 90), &[Rule::NoJump])[1].len(), 1);
        // Without the game's files, the attack was only seen when it hit.
        let mut hit = fight(200, 90);
        hit.push((90, Hits(1, 900)));
        let list = &lists(&book_of(&[&hit]))[0];
        assert_eq!(list.met[1].threats(Which::All).0[0].at, 30 * TENTH);
        assert!(list.met[1].fits.is_empty());
        // The second attack can't be begun without any stamina.
        assert!(fitting(&fight(200, 30))[1].is_empty());
        // Nor can the attacks of another weapon.
        let mut other = fight(200, 90);
        other.push((57, Holds(200)));
        assert_eq!(fitting(&other)[1].len(), 1);
        let filters = Filters {
            weapon: Some(200),
            ..Filters::default()
        };
        let scope = Scope {
            filters,
            ..all_of(&[true])
        };
        let list = list_in(&book_of(&[&other]), &scope, window());
        assert!(list.met[0].fits.is_empty());
        let mut far = fight(800, 90);
        assert!(fitting(&far)[1].is_empty());
        // Two seconds later the boss comes near.
        far.push((80, Away(1, 200)));
        let start = fitting(&far)[1][0].start;
        assert!((19 * TENTH..23 * TENTH).contains(&start), "{start}");
    }

    #[test]
    fn a_gap_between_two_parts_fits_what_half_of_the_uses_allow() {
        // After act 7: a light attack that is over after 0.6 s, and two that need
        // something else first.
        let fight = |away| {
            opening(&[
                (20, Does::Moves(30_000)),
                (23, Lands(1, 100)),
                (26, Does::Moves(27_100)),
                (30, Does::Moves(30_700)),
                (33, Lands(1, 100)),
                (36, Does::Moves(27_100)),
                (40, Does::Moves(31_700)),
                (43, Lands(1, 100)),
                (46, Does::Moves(27_100)),
                (59, Away(1, away)),
            ])
        };
        let later = Window {
            from: 2.5,
            until: 2.7,
            ..window()
        };
        let starts = |away: [i64; 3]| {
            let fights = away.map(fight);
            let book = book_of(&fights.each_ref().map(|fight| &fight[..]));
            let moves = Moves::new([(3000, vec![window(), later.clone()])]);
            let form = Form {
                moves: Some(moves),
                ..Form::default()
            };
            let forms = HashMap::from([(ONE, Arc::new(form))]);
            let list = list(&book, &all_of(&[true; 3]), &forms, &[]).0.remove(0);
            let rows = list.met[1].should_fit(Which::All, &list.measured);
            let between = rows.iter().filter(|row| match row.key.place {
                Place::Before(part) => part.part == 1,
                _ => false,
            });
            between
                .map(|row| (row.key.moves.name(), row.start))
                .collect::<Vec<_>>()
        };
        assert_eq!(starts([200, 200, 900]), [("R1".into(), 11 * TENTH)]);
        assert_eq!(starts([200, 900, 900]), []);
    }

    #[test]
    fn an_attack_has_the_kinds_of_openings_that_can_be_used() {
        // It can hit from 1.5 to 1.7 s, and from 2.4 to 2.6 s.
        let later = Window {
            from: 1.4,
            until: 1.6,
            ..window()
        };
        let kinds = |extra: &[(Ticks, Does)]| {
            let book = book_of(&[&opening(extra)]);
            let list = list_of(&book, &all_of(&[true]), vec![window(), later.clone()]);
            let (parts, _) = list.met[0].threats(Which::All);
            let kinds = list.met[0].kinds(Which::All, &parts, list.fastest);
            let place = |id| parts.iter().position(|part| part.id == id).unwrap();
            let kinds = kinds.iter().map(|one| (one.kind.map(place), one.damage));
            kinds.collect::<Vec<_>>()
        };
        use openings::Kind::{After, Between, StanceBreak, Through};
        // 0.7 s are too short while nobody knows a faster attack than one of a second.
        assert_eq!(kinds(&[]), [(After, 0.)]);
        // One that they can dodge after 0.6 s.
        let quick = [
            (30, Does::Moves(30_000)),
            (33, Lands(1, 100)),
            (36, Does::Moves(27_100)),
        ];
        assert_eq!(kinds(&quick), [(After, 100.), (Between(0, 1), 0.)]);
        // One goes through the second part, and lands or doesn't.
        let through = [(22, Does::Moves(30_000)), (28, Does::Moves(27_100))];
        assert_eq!(kinds(&through), [(After, 0.)]);
        let landed = [through[0], (25, Lands(1, 100)), through[1]];
        let found = kinds(&landed);
        assert_eq!(found.last(), Some(&(Through(1, 1), 100.)));
        // The boss's stance breaks after the attack.
        let broken = [
            (40, Plays(1, 8000)),
            (42, Does::Moves(30_000)),
            (45, Lands(1, 900)),
        ];
        assert_eq!(kinds(&broken).last(), Some(&(StanceBreak, 900.)));
    }

    #[test]
    fn versions_met_only_in_other_fights_have_no_common_clock() {
        let version = |attacks: &[i32]| Version {
            attacks: attacks.to_vec(),
            parts: attacks.len(),
            uses: 0,
            elsewhere: Vec::new(),
            hit: Share::default(),
        };
        let mut attack = Attack {
            known: vec![3000],
            versions: vec![version(&[3000])],
            ..Attack::default()
        };
        assert!(attack.has_one_clock(Which::All));
        attack.versions.push(version(&[3000, 3001]));
        assert!(!attack.has_one_clock(Which::All));
        assert!(attack.has_one_clock(Which::Version(1)));
    }

    #[test]
    fn the_shortest_opening_is_followed_by_the_quickest_attack() {
        let quick = Window {
            from: 0.3,
            ..window()
        };
        let moves = [(3000, vec![window()]), (3001, vec![quick.clone()])];
        let form = Form {
            // It can go on 1.5 s after it began, 0.8 s after it could last hit.
            moves: Some(Moves::new(moves).with_ends([(3000, 1.5)])),
            acts: [(7, vec![3000]), (8, vec![3001, 3000])].into(),
            ..Form::default()
        };
        let attack = Attack {
            known: vec![3000],
            ..Attack::default()
        };
        let shortest = attack.shortest_possible(Which::All, &form).unwrap();
        assert!(shortest.abs_diff(11 * TENTH) < 100, "{shortest}");
    }

    #[test]
    fn what_follows_an_attack_tells_what_made_it_likely() {
        // Act 9 follows act 7 when the player drinks, act 8 when they don't.
        let mut fight = Vec::new();
        for turn in 0..12 {
            let at = 10 + turn * 40;
            let drinks = turn % 2 == 0;
            fight.extend([(at, Pick(1, 7)), (at, Plays(1, 3000))]);
            if drinks {
                fight.push((at + 5, Does::Moves(50_110)));
            }
            let next = if drinks { 9 } else { 8 };
            // It walks up to the player first, who can't change its mind any more.
            fight.extend([(at + 15, Pick(1, next)), (at + 20, Plays(1, 3000))]);
            if !drinks {
                fight.push((at + 17, Does::Moves(50_110)));
            }
        }
        let list = lists(&book_of(&[&fight])).remove(0);
        let followed = list.met[0].followed(Which::All);
        let half = Share { some: 6, all: 12 };
        let always = Share { some: 6, all: 6 };
        let found: Vec<_> = followed
            .iter()
            .map(|one| (one.act, one.share, one.why))
            .collect();
        assert_eq!(
            found,
            [(8, half, None), (9, half, Some((Why::Drank, always)))]
        );
        // All were picked with the player right in front.
        let here = list.positions(7)[0][0];
        assert_eq!(here, Share { some: 12, all: 24 });
        // What the player made it do says nothing about what it does.
        fight.insert(0, (0, Forces(1, 9)));
        let list = lists(&book_of(&[&fight])).remove(0);
        let followed = list.met[0].followed(Which::All);
        assert_eq!((followed.len(), followed[0].share.all), (1, 6));
        assert_eq!(list.positions(7)[0][0].all, 18);
        assert_eq!(list.met[2].forced(), 6);
    }

    #[test]
    fn rare_attacks_are_not_ranked_by_share() {
        let attack = |act, some, all| Attack {
            act,
            hit: Share { some, all },
            ..Attack::default()
        };
        let attacks = [attack(1, 1, 1), attack(2, 3, 30), attack(3, 4, 10)];
        assert_eq!(sorted(&attacks, Sort::ShareHit), (vec![2, 1], vec![0]));
        assert_eq!(
            sorted(&attacks, Sort::TimesHit),
            (vec![2, 1, 0], Vec::new())
        );
    }
}
