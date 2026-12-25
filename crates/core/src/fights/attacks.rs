//! What each attack of a boss did in the fights that count.
use super::book::{Book, Entry, Fatal};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attacks::{Moves, Tried, tried},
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
    pub hit: Share,
}

/// An act with everything it did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attack {
    pub act: u8,
    /// Oldest first, empty for an act that only the game's files have.
    pub uses: Vec<Used>,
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
    /// After the attack began, as it usually is.
    pub at: Ticks,
    pub hit: Share,
}

impl Attack {
    /// Whether any part of it can hit.
    pub fn can_hit(&self) -> bool {
        self.uses.iter().any(|one| one.tried.could_hit())
    }

    /// The fewest and the most parts it has when nothing cuts it short.
    pub fn parts(&self) -> Option<(usize, usize)> {
        let parts = || self.versions.iter().map(|version| version.parts);
        Some((parts().min()?, parts().max()?))
    }

    pub fn interrupted(&self) -> Share {
        self.share(Which::Interrupted)
    }

    pub fn share(&self, which: Which) -> Share {
        let mut share = Share::default();
        for one in self.uses.iter().filter(|one| which.has(one)) {
            share.add(one.tried.hit());
        }
        share
    }

    /// The parts of the uses in question by when they come, and how often
    /// something hit that none of them explains.
    pub fn threats(&self, which: Which) -> (Vec<Part>, usize) {
        type Found = (Vec<Ticks>, Part);
        let mut parts: BTreeMap<(i32, usize, usize), Found> = BTreeMap::new();
        let mut other = 0;
        for one in self.uses.iter().filter(|one| which.has(one)) {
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
                    };
                    (Vec::new(), part)
                });
                times.push(threat.from.saturating_sub(one.at));
                part.hit.add(threat.hit.is_some());
            }
        }
        let mut parts: Vec<Part> = parts
            .into_values()
            .map(|(mut times, mut part)| {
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
                finish(attack);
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
    let tried = tried(&story.events, &story.uses, moves);
    for ((use_place, one), tried) in story.uses.iter().enumerate().zip(tried) {
        let Some(&param) = bosses.get(&one.thing) else {
            continue;
        };
        let attack = met.entry(param).or_default().entry(one.act).or_default();
        attack.act = one.act;
        attack.hit.add(tried.hit());
        attack.uses.push(Used {
            entry: place,
            place: use_place,
            at: one.at,
            attacks: one.attacks().map(|played| played.id).collect(),
            tried,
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

/// Finds the versions of an attack once all of its uses are there.
fn finish(attack: &mut Attack) {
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
                hit: Share::default(),
            });
        version.parts = version.parts.max(one.tried.threats.len());
        version.hit.add(one.tried.hit());
    }
    let mut versions: Vec<_> = versions.into_iter().collect();
    versions.sort_by(|(a, one), (b, other)| other.hit.all.cmp(&one.hit.all).then_with(|| a.cmp(b)));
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
            Sort::Uses => b.hit.all.cmp(&a.hit.all),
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
        attempt::Mark,
        contact::{Contact, PLAYER},
        record::{Event, Header, Kind, Mode, Thing, Timed},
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
        Dies,
    }
    use Does::{Dies, Hits, Pick, Plays};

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
        assert_eq!(attack.interrupted().all, 1);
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
