//! What each attack of a boss did in the fights that count.
use super::book::{Book, Entry, Fatal};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attacks::{Came, Fight, Moves, Threat, Tried, tried},
    player::{Did, Doing},
    share::Share,
    uses::attack,
};

/// What the game's files say about one form of a boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub name: Option<String>,
    pub moves: Option<Moves>,
    /// Its acts with the attacks that they can use.
    pub acts: BTreeMap<u8, Vec<i32>>,
}

/// One use of an act.
#[derive(Clone, Debug, PartialEq)]
pub struct Used {
    /// The place of the fight in the book, and of the use in its story.
    pub entry: usize,
    pub place: usize,
    pub at: Ticks,
    /// The animations of its attacks.
    pub attacks: Vec<i32>,
    pub tried: Tried,
    /// The damage that the player did to the boss meanwhile.
    pub landed: i64,
    /// The place in the versions. `None` when it was cut short, so what it would
    /// have been isn't known.
    pub version: Option<usize>,
}

/// One way in which an act goes on when nothing cuts it short.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// The animations of its attacks.
    pub attacks: Vec<i32>,
    /// How many separate threats it has.
    pub parts: usize,
    pub uses: usize,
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
    /// How many attempts it made fail.
    pub ended: usize,
    /// The most common one first.
    pub versions: Vec<Version>,
    /// The attacks it can use, from the game's files.
    pub known: Vec<i32>,
}

/// Which uses of an attack to look at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    #[default]
    All,
    Version(usize),
    Interrupted,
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
    /// The animation, how often the same attack came before in this use, and
    /// which part of it this is.
    pub animation: i32,
    pub nth: usize,
    pub part: usize,
    /// When it usually gets to the player, after the attack began.
    pub at: Ticks,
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
    pub did: Did,
    /// For how long they had been doing it then, in seconds. Negative when they
    /// only began afterwards.
    pub lead: f32,
    /// Between them and the boss, in metres.
    pub distance: Option<f32>,
}

/// Everything the player did about a part in the same way.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub doing: Doing,
    pub hit: Share,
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
                    tries: Vec::new(),
                });
                ways.len() - 1
            });
            ways[place].hit.add(one.hit);
            ways[place].tries.push(*one);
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

    /// The fewest and the most parts it has when nothing cuts it short.
    pub fn parts(&self) -> Option<(usize, usize)> {
        let parts = || self.versions.iter().map(|version| version.parts);
        Some((parts().min()?, parts().max()?))
    }

    /// How many uses there are of a kind.
    pub fn count(&self, which: Which) -> usize {
        self.uses.iter().filter(|one| which.has(one)).count()
    }

    /// The parts of the uses in question by when they come, and how often
    /// something hit that none of them explains.
    pub fn threats(&self, which: Which) -> (Vec<Part>, usize) {
        // The times at which it got to the player, and at which it came out in the
        // other uses.
        type Found = ([Vec<Ticks>; 2], Part);
        let mut parts: BTreeMap<(i32, usize, usize), Found> = BTreeMap::new();
        let mut other = 0;
        let uses = self.uses.iter().enumerate();
        for (used, one) in uses.filter(|(_, one)| which.has(one)) {
            other += usize::from(one.tried.other.is_some());
            for threat in &one.tried.threats {
                let animation = one.attacks[threat.attack];
                let same = |other: &&i32| attack(**other) == attack(animation);
                let nth = one.attacks[..threat.attack].iter().filter(same).count();
                let key = (attack(animation).unwrap_or(animation), nth, threat.part);
                let (times, part) = parts.entry(key).or_insert_with(|| {
                    let part = Part {
                        animation,
                        nth,
                        part: threat.part,
                        at: 0,
                        hit: Share::default(),
                        far: 0,
                        tries: Vec::new(),
                    };
                    (Default::default(), part)
                });
                let (kind, at) = match threat.came {
                    Came::Close { at, .. } => (0, at),
                    _ => (1, threat.from),
                };
                times[kind].push(at.saturating_sub(one.at));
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
                        did,
                        lead,
                        distance,
                    });
                }
            }
        }
        let mut parts: Vec<Part> = parts
            .into_values()
            .map(|([close, others], mut part)| {
                let mut times = if close.is_empty() { others } else { close };
                let middle = times.len() / 2;
                part.at = *times.select_nth_unstable(middle).1;
                part
            })
            .collect();
        parts.sort_by_key(|part| part.at);
        (parts, other)
    }

    /// The parts of the attacks it can use, each timed from when that attack
    /// begins. For an attack that was never met.
    pub fn known_threats(&self, moves: &Moves) -> Vec<Part> {
        let mut parts = Vec::new();
        for &animation in &self.known {
            for (part, window) in moves.parts(animation).into_iter().flatten().enumerate() {
                parts.push(Part {
                    animation,
                    nth: 0,
                    part,
                    at: (window.from * 10_000_000.) as Ticks,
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
    pub form: Arc<Form>,
    /// Those that were met, by act.
    pub met: Vec<Attack>,
    /// Those that only the game's files have.
    pub unseen: Vec<Attack>,
}

/// What every form of the boss did in the fights that count. `forms` has what is
/// known about each from the game's files, by NPC parameter. The one that hit
/// most often comes first. Without any fight these are all known forms.
pub fn list(book: &Book, counts: &[bool], forms: &HashMap<u32, Arc<Form>>) -> Vec<Attacks> {
    let mut met: HashMap<u32, BTreeMap<u8, Attack>> = HashMap::new();
    let entries = book.entries.iter().enumerate().zip(counts);
    for ((place, entry), _) in entries.filter(|(_, counts)| **counts) {
        add(&mut met, place, entry, forms);
    }
    if book.entries.is_empty() {
        met.extend(forms.keys().map(|param| (*param, BTreeMap::new())));
    }
    let mut lists: Vec<Attacks> = met
        .into_iter()
        .map(|(param, mut met)| {
            let form = forms.get(&param).cloned().unwrap_or_default();
            let unseen = form
                .acts
                .iter()
                .filter(|(act, _)| !met.contains_key(act))
                .map(|(&act, known)| Attack {
                    act,
                    known: known.clone(),
                    ..Attack::default()
                })
                .collect();
            for attack in met.values_mut() {
                finish(attack, book);
                attack.known = form.acts.get(&attack.act).cloned().unwrap_or_default();
            }
            Attacks {
                param,
                form,
                met: met.into_values().collect(),
                unseen,
            }
        })
        .collect();
    let hits = |list: &Attacks| list.met.iter().map(|attack| attack.hit.some).sum::<usize>();
    lists.sort_by_key(|list| (Reverse(hits(list)), Reverse(list.met.len()), list.param));
    lists
}

/// Adds what the boss did in one fight.
fn add(
    met: &mut HashMap<u32, BTreeMap<u8, Attack>>,
    place: usize,
    entry: &Entry,
    forms: &HashMap<u32, Arc<Form>>,
) {
    let story = &entry.story;
    let bosses: HashMap<u32, u32> = story.bosses().collect();
    let moves = |thing| forms.get(bosses.get(&thing)?)?.moves.as_ref();
    let fight = Fight {
        events: &story.events,
        uses: &story.uses,
        player: &story.player,
        distances: &story.distances,
    };
    let tried = tried(fight, moves);
    for ((use_place, one), tried) in story.uses.iter().enumerate().zip(tried) {
        let Some(&param) = bosses.get(&one.thing) else {
            continue;
        };
        let attack = met.entry(param).or_default().entry(one.act).or_default();
        attack.act = one.act;
        attack.uses.push(Used {
            entry: place,
            place: use_place,
            at: one.at,
            attacks: one.attacks().map(|played| played.id).collect(),
            tried,
            landed: story.landed_during(one),
            // Until every version is known.
            version: (!one.interrupted).then_some(0),
        });
    }
    if let Some(Fatal::Act(act)) = entry.fatal
        && let Some((at, _)) = entry.summary.verdict.failed
    {
        // Several bosses can have the same act.
        let by = story.uses.iter().rev().find(|one| {
            one.act == act && (one.at..=one.until).contains(&at) && bosses.contains_key(&one.thing)
        });
        let ended = by
            .and_then(|one| met.get_mut(&bosses[&one.thing]))
            .and_then(|attacks| attacks.get_mut(&act));
        if let Some(attack) = ended {
            attack.ended += 1;
        }
    }
}

/// Notes how far the parts of an attack reach, going by where they hit, because
/// the poses they are worked out from leave out how the boss moves between two
/// frames. Notes also when something that they shoot gets to the player.
fn learn_reach(attack: &mut Attack, book: &Book) {
    // By the number of the attack animation and the part of it.
    let key = |one: &Used, threat: &Threat| {
        let animation = one.attacks[threat.attack];
        (self::attack(animation).unwrap_or(animation), threat.part)
    };
    // From how far away each hit, and how long after the part came out if it was
    // something that it shot.
    type Hits = (f32, Vec<Option<Ticks>>);
    let mut hits: HashMap<(i32, usize), Hits> = HashMap::new();
    for one in &attack.uses {
        for threat in one.tried.threats.iter().filter(|one| one.hit.is_some()) {
            let (farthest, delays) = hits.entry(key(one, threat)).or_default();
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
    for one in &mut attack.uses {
        let story = &book.entries[one.entry].story;
        let thing = story.uses[one.place].thing;
        for place in 0..one.tried.threats.len() {
            let Some((farthest, delays)) = hits.get_mut(&key(one, &one.tried.threats[place]))
            else {
                continue;
            };
            let middle = delays.len() / 2;
            let delay = *delays.select_nth_unstable(middle).1;
            one.tried.threats[place].learn(*farthest, delay, &story.player, |at| {
                story.distances.at(thing, at)
            });
        }
    }
}

/// Counts what an attack did and finds its versions, once all uses are there.
fn finish(attack: &mut Attack, book: &Book) {
    learn_reach(attack, book);
    for one in attack.uses.iter().filter(|one| one.tried.could_hit()) {
        attack.hit.add(one.tried.hit());
    }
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
                hit: Share::default(),
            });
        version.parts = version.parts.max(one.tried.threats.len());
        version.uses += 1;
        if one.tried.could_hit() {
            version.hit.add(one.tried.hit());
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

/// What the attack list begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Sort {
    #[default]
    TimesHit,
    ShareHit,
    Uses,
    Ended,
}

/// The places of `attacks` in order, then of those that were used too rarely to
/// be compared, and of those that can't hit when it is about hits.
pub fn sorted(attacks: &[Attack], sort: Sort) -> (Vec<usize>, Vec<usize>) {
    let mut places: Vec<usize> = (0..attacks.len()).collect();
    let share = |attack: &Attack| attack.hit.share().unwrap_or(0.);
    places.sort_by(|&a, &b| {
        let (a, b) = (&attacks[a], &attacks[b]);
        let first = match sort {
            Sort::TimesHit => b.hit.some.cmp(&a.hit.some),
            Sort::ShareHit => share(b).total_cmp(&share(a)),
            Sort::Uses => b.uses.len().cmp(&a.uses.len()),
            Sort::Ended => b.ended.cmp(&a.ended).then(b.hit.some.cmp(&a.hit.some)),
        };
        let hits_first = match sort {
            Sort::Uses => std::cmp::Ordering::Equal,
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
mod tests {
    use super::*;
    use crate::fights::book;
    use veyveytool_fights::{
        attacks::Window,
        attempt::Mark,
        contact::{Contact, PLAYER},
        record::{Event, Header, Kind, Mode, Thing, Timed, Value},
    };
    use veyveytool_storage::Fights;

    const TENTH: Ticks = 1_000_000;
    /// The NPC parameters of two bosses that fight together.
    const ONE: u32 = 10;
    const OTHER: u32 = 20;

    /// What a fight against both has, in tenths of a second.
    #[derive(Clone, Copy)]
    enum Does {
        /// Someone picks an act.
        Pick(u32, u8),
        Plays(u32, i32),
        /// Someone hits the player.
        Hits(u32, i32),
        /// How far the player is from someone, in centimetres.
        Away(u32, i64),
        /// An animation of the player.
        Moves(i32),
        Dies,
    }
    use Does::{Away, Dies, Hits, Pick, Plays};

    fn book_of(fights: &[&[(Ticks, Does)]]) -> Book {
        let folder = tempfile::tempdir().unwrap();
        let store = Fights::open(folder.path()).unwrap();
        for (turn, fight) in (0..).zip(fights) {
            let header = Header {
                game: "elden-ring".into(),
                boss: "1".into(),
                boss_name: "Two of them".into(),
                category: crate::fights::NORMAL,
                mode: Mode::Attempt,
                began_at: turn,
                game_version: String::new(),
            };
            let mut events = vec![(0, Event::Mark(Mark::Began))];
            for (number, param) in [(1, ONE), (2, OTHER)] {
                let thing = Thing {
                    number,
                    kind: Kind::Boss,
                    model: 0,
                    param,
                    owner: None,
                };
                events.push((0, Event::Thing(thing)));
                let bar = Mark::Bar {
                    thing: number,
                    name: 1,
                };
                events.push((0, Event::Mark(bar)));
            }
            for &(at, does) in *fight {
                let event = match does {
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
                    Away(thing, now) => Event::Changed {
                        thing,
                        value: Value::Distance,
                        detail: 0,
                        now,
                    },
                    Hits(thing, hp_before) => Event::Contact(Contact {
                        attacker: Some(thing),
                        victim: PLAYER,
                        attack: 1,
                        player_table: false,
                        landed: true,
                        damage: 100,
                        stamina_damage: 0,
                        stagger: 0,
                        hp_before: Some(hp_before),
                        caller: 0,
                        switches: 0,
                        record: Vec::new(),
                    }),
                    Dies => Event::Mark(Mark::PlayerDied),
                };
                events.push((at, event));
            }
            events.push((500, Event::Mark(Mark::PlayerLeft)));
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
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let lists = list(book, &vec![true; book.entries.len()], &forms);
        let list = lists.iter().find(|list| list.param == ONE).unwrap();
        list.met[0].clone()
    }

    fn lists(book: &Book) -> Vec<Attacks> {
        list(book, &vec![true; book.entries.len()], &HashMap::new())
    }

    #[test]
    fn each_boss_has_its_own_uses_of_the_same_act() {
        let book = book_of(&[&[
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (12, Pick(2, 7)),
            (12, Plays(2, 3000)),
            // Both are attacking when the second one kills.
            (15, Hits(2, 100)),
            (15, Dies),
        ]]);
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
    }

    #[test]
    fn only_fights_that_count_are_in_the_numbers() {
        let fight = [(10, Pick(1, 7)), (10, Plays(1, 3000)), (12, Hits(1, 500))];
        let book = book_of(&[&fight, &fight]);
        let lists = list(&book, &[false, true], &HashMap::new());
        assert_eq!(lists[0].met[0].hit.all, 1);
        assert_eq!(lists[0].met[0].uses[0].entry, 1);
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
