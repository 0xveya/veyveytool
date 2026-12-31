//! What the attacks of a boss did in the fights that count.
pub mod combos;
pub(super) mod doubts;
pub mod recap;
pub mod replies;
pub mod single;

use super::{
    book::{Book, Entry, Story},
    scope::Scope,
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};
use veyveytool_fights::{
    attacks::{Came, Fight, Moves, Threat, Tried, tried},
    gaps::Stroke,
    openings::{self, Opening},
    rules::Rule,
    uses::{Played, Use, attack},
};

/// What the game's files say about one form of a boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Form {
    pub name: Option<String>,
    pub moves: Option<Moves>,
    /// Its acts with the attacks that they can begin with. Those without any aren't there.
    pub acts: BTreeMap<u8, Vec<i32>>,
}

/// What an attack is told by, see [`Moves::told_by`]. Without the game's files that is its
/// number.
fn told_by(form: Option<&Form>, animation: i32) -> Option<i32> {
    match form.and_then(|form| form.moves.as_ref()) {
        Some(moves) => moves.told_by(animation),
        None => attack(animation),
    }
}

impl Form {
    /// Whether a use began with an attack of the act that was picked. It is one as well when
    /// nothing is known about the acts.
    fn is_picked(&self, used: &Use) -> bool {
        let is_link = |id| self.moves.as_ref().is_some_and(|moves| moves.is_link(id));
        let first = used.attacks().find(|one| !is_link(one.id));
        let first = first.and_then(|one| attack(one.id));
        let attacks = used.act().and_then(|act| self.acts.get(&act));
        let mut attacks = attacks.into_iter().flatten();
        self.acts.is_empty() || attacks.any(|one| attack(*one) == first)
    }

    /// Whether everything that is known about the attacks of both is the same.
    fn attacks_like(&self, other: &Self) -> bool {
        (self.moves.is_some() || !self.acts.is_empty())
            && self.moves == other.moves
            && self.acts == other.acts
    }
}

/// What came of one use of an act.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub tried: Tried,
    /// The opening once it was over.
    pub after: Option<Opening>,
    pub stance_breaks: Vec<Opening>,
}

/// What came of every use of an act, by the ID of the fight and then by its place in the
/// story.
pub type Outcomes = HashMap<i64, Vec<Outcome>>;

/// The attacks of one form of the boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attacks {
    /// Its NPC parameter.
    pub param: u32,
    /// Those of others with the same attacks, which are here too.
    pub also: Vec<u32>,
    pub form: Arc<Form>,
    /// Its single attacks.
    pub singles: single::Singles,
    pub combos: combos::Combos,
}

impl Attacks {
    /// Whether these are the attacks of a boss with this NPC parameter.
    pub fn is_of(&self, param: u32) -> bool {
        self.param == param || self.also.contains(&param)
    }
}

/// What every form of the boss that ever did something did in what `scope` has. `forms` has
/// what is known about each from the game's files, by NPC parameter. The one that hit most
/// often comes first. Without any fight these are all known forms. Those with the same
/// attacks share one list.
///
/// What only the boss decides is learned from the fights that don't count as well: when
/// its parts come and how far they reach. `rules` are what the player may not do.
///
/// The outcomes are those of all fights, whether or not they are in question.
pub fn list(
    book: &Book,
    scope: &Scope,
    forms: &HashMap<u32, Arc<Form>>,
    rules: &[Rule],
) -> (Vec<Attacks>, Outcomes) {
    let same = same_attacks(book, forms);
    let fights = fought(book, forms);
    // Without any fights, all of them.
    let known = forms.keys().filter(|_| book.entries.is_empty());
    let known = known.map(|param| same.get(param).unwrap_or(param));
    let known: BTreeSet<u32> = known.copied().collect();
    let mut singles = single::singles(book, &fights, scope, (forms, &known), rules);
    let mut combos = combos::combos(&fights, scope, forms);
    let met = fights.iter().flat_map(Fought::met);
    let params: BTreeSet<u32> = met.chain(known).collect();
    let lists = params.into_iter().map(|param| Attacks {
        param,
        also: (same.iter())
            .filter(|(other, first)| **first == param && **other != param)
            .map(|(other, _)| *other)
            .collect(),
        form: forms.get(&param).cloned().unwrap_or_default(),
        singles: singles.remove(&param).unwrap_or_default(),
        combos: combos.remove(&param).unwrap_or_default(),
    });
    let mut lists: Vec<Attacks> = lists.collect();
    let hits = |list: &Attacks| {
        let hits = list.singles.attacks.iter().map(|single| single.hit.some);
        hits.sum::<usize>()
    };
    let combos = |list: &Attacks| list.combos.all.len();
    lists.sort_by_key(|list| (Reverse(hits(list)), Reverse(combos(list)), list.param));
    let outcomes = fights.into_iter();
    let outcomes = outcomes.map(|fight| (fight.entry.id, fight.outcomes()));
    (lists, outcomes.collect())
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

/// Which use hit the player each time that they were hit, by its place in the story.
pub(super) fn hits_by(story: &Story, forms: &HashMap<u32, Arc<Form>>) -> Vec<Option<usize>> {
    let mut by = vec![None; story.taken().count()];
    let (_, tried) = tried_in((story, &[]), forms, &HashMap::new());
    for (place, one) in tried.iter().enumerate() {
        for &(nth, _) in &one.struck {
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
    learn(&mut fights, forms);
    doubts::leave_out(&mut fights);
    fights
}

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
    /// The NPC parameter of the boss of each use.
    fn met(&self) -> impl Iterator<Item = u32> {
        let uses = self.entry.story.uses.iter();
        uses.filter_map(|one| self.bosses.get(&one.thing).copied())
    }

    /// What came of each use of the story.
    fn outcomes(self) -> Vec<Outcome> {
        let story = &self.entry.story;
        let after = openings::after(&story.uses, &self.tried, &story.player);
        let breaks = openings::stance_breaks(&story.uses, &story.events, &story.player);
        let found = self.tried.into_iter().zip(after).zip(breaks);
        let found = found.map(|((tried, after), stance_breaks)| Outcome {
            tried,
            after,
            stance_breaks,
        });
        found.collect()
    }
}

/// Notes how far the parts of the attacks reach, going by where they hit, because
/// the poses they are worked out from leave out how the boss moves between two
/// frames. Notes also when something that they shoot gets to the player.
fn learn(fights: &mut [Fought], forms: &HashMap<u32, Arc<Form>>) {
    // The NPC parameter, the animation and the part of it. The same attack can have other
    // parts in another phase.
    type Part = (u32, i32, usize);
    // From how far away it hit, and how much later than expected it did at the earliest if it
    // is something that was shot. What stays there can hit much later than it got there.
    type Known = (f32, Option<i64>);
    let key = |boss: Option<&u32>, attacks: &[Played], threat: &Threat| -> Option<Part> {
        let boss = *boss?;
        let animation = attacks[threat.attack].id;
        let moves = forms.get(&boss).and_then(|form| form.moves.as_ref());
        let version = moves.and_then(|moves| moves.version(animation));
        Some((boss, version.unwrap_or(animation), threat.part))
    };
    let mut known: HashMap<Part, Known> = HashMap::new();
    for fight in fights.iter() {
        for (one, tried) in fight.entry.story.uses.iter().zip(&fight.tried) {
            for threat in tried.threats.iter().filter(|one| one.hit.is_some()) {
                let boss = fight.bosses.get(&one.thing);
                let Some(key) = key(boss, &tried.attacks, threat) else {
                    continue;
                };
                let (farthest, soonest) = known.entry(key).or_default();
                if let Came::Close {
                    distance: Some(distance),
                    ..
                } = threat.came
                {
                    *farthest = farthest.max(distance);
                }
                *soonest = soonest.iter().copied().chain(threat.delay()).min();
            }
        }
    }
    for fight in fights {
        let story = &fight.entry.story;
        for (one, tried) in story.uses.iter().zip(&mut fight.tried) {
            let boss = fight.bosses.get(&one.thing);
            for threat in &mut tried.threats {
                let known = key(boss, &tried.attacks, threat).and_then(|key| known.get(&key));
                if let Some(&(farthest, delay)) = known {
                    threat.learn(farthest, delay, &story.player, |at| {
                        story.distances.at(one.thing, at)
                    });
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::fights::{
        book,
        scope::{Company, Filters},
    };
    use veyveytool_fights::{
        Ticks,
        attacks::Window,
        attempt::Mark,
        contact::{Contact, PLAYER},
        player::Doing,
        record::{Event, Header, Kind, Mode, Setup, Thing, Timed, Tool, Value},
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
        /// Where the player is from where someone faces, in thousandths of radians.
        Turns(u32, i64),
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
    use Does::{Away, Dies, Forces, Hits, Holds, Lands, Pick, Plays};

    /// These fights with all that is in them.
    pub fn all_of(fights: &[bool]) -> Scope {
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
                player: None,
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
                    Does::Turns(thing, now) => changed(thing, Value::Angle, 0, now),
                    // The first right weapon comes after the first left one.
                    Holds(weapon) => changed(PLAYER, Value::Equipment, 1, weapon),
                    Does::HoldsLeft(weapon) => changed(PLAYER, Value::Equipment, 0, weapon),
                    Does::Grips(grip) => changed(PLAYER, Value::Setup, Setup::Grip as i64, grip),
                    Forces(thing, act) => changed(thing, Value::Tool, Tool::ForcedAct as i64, act),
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
                list.combos.all.len()
            })
        };
        assert_eq!(uses(Company::Any), [3, 1]);
        assert_eq!(uses(Company::Together), [1, 1]);
        assert_eq!(uses(Company::Alone), [2, 0]);
    }

    /// What a part of an attack in the last fight did, when the first boss is `metres` away in
    /// each and plays the animation at 1 s. `hits` are the tenths of a second at which it hits.
    fn came(
        moves: &[(i32, Vec<Window>)],
        fights: &[(i64, i32, Option<Ticks>)],
        part: usize,
    ) -> Came {
        let fight = |&(metres, animation, hits): &(i64, i32, Option<Ticks>)| {
            let hit = hits.map(|at| (at, Hits(1, 900)));
            let comes = [
                (0, Away(1, metres * 100)),
                (10, Pick(1, 7)),
                (10, Plays(1, animation)),
            ];
            comes.into_iter().chain(hit).collect::<Vec<_>>()
        };
        let fights: Vec<_> = fights.iter().map(fight).collect();
        let book = book_of(&fights.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let form = Form {
            moves: Some(Moves::new(moves.iter().cloned())),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let (_, outcomes) = list(&book, &all_of(&vec![true; fights.len()]), &forms, &[]);
        outcomes[&book.entries.last().unwrap().id][0].tried.threats[part].came
    }

    fn part(from: f32, is_melee: bool, reach: Vec<f32>) -> Window {
        Window {
            from,
            until: from + 0.1,
            attacks: vec![1],
            reach,
            is_melee,
        }
    }

    #[test]
    fn a_swing_says_nothing_about_the_fire_of_another_phase() {
        let swing = |from| part(from, true, vec![3.; 4]);
        let fire = part(1.5, false, vec![3.; 4]);
        let moves = [
            (3000, vec![swing(1.), swing(2.)]),
            (1_003_000, vec![swing(1.), fire, swing(2.)]),
        ];
        // The second swing of the first phase hit from 8 m away.
        let fights = [(8, 3000, Some(30)), (6, 1_003_000, None)];
        assert!(matches!(came(&moves, &fights, 1), Came::Short { .. }));
    }

    #[test]
    fn a_shot_takes_as_long_as_it_has_to_fly() {
        // Ten metres a second.
        let shot = part(1., false, (0..60).map(|step| step as f32 / 3.).collect());
        // It should have come after 0.95 s, and did 0.25 s later than that.
        let fights = [(10, 3000, Some(32)), (3, 3000, None)];
        let Came::Close { at, .. } = came(&[(3000, vec![shot])], &fights, 0) else {
            panic!("it got to them");
        };
        // 0.25 s to get to someone 3 m away, and that much later again.
        assert!((24 * TENTH..=26 * TENTH).contains(&at), "{at}");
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
            let uses = |list: &Attacks| (list.param, list.combos.all.len());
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
        let single = |list: &Attacks| {
            let single = &list.singles.attacks[0];
            (single.hit.some, single.hit.all, single.ended)
        };
        assert_eq!(
            [single(&lists[0]), single(&lists[1])],
            [(1, 1, 1), (0, 1, 0)]
        );
    }

    #[test]
    fn only_fights_that_count_are_in_the_numbers() {
        let fight = [(10, Pick(1, 7)), (10, Plays(1, 3000)), (12, Hits(1, 500))];
        // The other one goes on, and has a boss that the first never has.
        let mut other = fight.to_vec();
        other.extend([
            (15, Plays(1, 3001)),
            (17, Hits(1, 400)),
            (50, Pick(2, 7)),
            (50, Plays(2, 3000)),
        ]);
        let book = book_of(&[&other, &fight]);
        let lists = list(&book, &all_of(&[false, true]), &HashMap::new(), &[]).0;
        // Everything that ever came is known, but not how the player did.
        let known = |list: &Attacks| -> Vec<_> {
            let singles = list.singles.attacks.iter();
            singles
                .map(|one| (one.number, one.tries.len(), one.hit.some))
                .collect()
        };
        let params: Vec<u32> = lists.iter().map(|list| list.param).collect();
        assert_eq!(params, [ONE, OTHER]);
        assert_eq!(known(&lists[0]), [(3000, 1, 1), (3001, 0, 0)]);
        assert_eq!(known(&lists[1]), [(3000, 0, 0)]);
        let combos = &lists[0].combos.all;
        assert_eq!((combos.len(), combos[0].fight), (1, book.entries[1].id));
        assert!(lists[1].combos.all.is_empty());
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
        // How many combos there were, and how often each attack hit.
        let numbers = |scope: &Scope| {
            let list = list(&book, scope, &HashMap::new(), &[]).0.remove(0);
            let hits = list.singles.attacks.iter().map(|one| one.hit);
            let hits: Vec<_> = hits.map(|hit| (hit.some, hit.all)).collect();
            (list.combos.all.len(), hits)
        };
        let first = [true, false, false];
        let everything = scope(first, Filters::default());
        assert_eq!(numbers(&everything), (3, vec![(2, 3), (1, 2)]));
        assert_eq!(everything.uses(&book), 3);
        let before = Filters {
            before_failing: true,
            ..Filters::default()
        };
        // The hit that failed it still counts, but nothing after that.
        let numbers_before = (3, vec![(2, 2), (0, 1)]);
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
        assert_eq!(numbers(&scope(first, other)), (1, vec![(0, 1), (0, 0)]));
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
            .map(|one| {
                (
                    one.thing,
                    entry.phase(one.at),
                    entry.story.has_company(one.thing, one.at),
                )
            })
            .collect();
        assert_eq!(uses, [(2, 0, false), (2, 1, false), (1, 2, false)]);
        assert_eq!(book.together, 1);
    }

    #[test]
    fn a_hit_belongs_to_the_attack_that_shot_it_everywhere() {
        let window = |attack| Window {
            from: 0.,
            until: 0.1,
            attacks: vec![attack],
            reach: Vec::new(),
            is_melee: false,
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
        let singles = list.singles.attacks.iter();
        let ended = singles.map(|one| (one.number, one.hit.some, one.ended));
        assert_eq!(ended.collect::<Vec<_>>(), [(3000, 1, 1), (3001, 0, 0)]);
    }

    /// Morgott, and the effect that he gets when the second phase begins.
    const MORGOTT: (&str, [u32; 2]) = ("11000800", [21_300_534, OTHER]);
    const CHANGED: i64 = 16_208;

    #[test]
    fn a_version_that_is_avoided_in_another_way_is_listed_by_itself() {
        use single::Version::{self, Animation, Phases};
        let swing = |from| vec![part(from, true, Vec::new())];
        let moves = Moves::new([
            (3000, swing(0.5)),
            (3001, swing(0.5)),
            (1_003_000, swing(1.5)),
            // This one is the same.
            (1_003_001, swing(0.5)),
        ]);
        let form = Form {
            moves: Some(moves),
            acts: BTreeMap::from([(7, vec![3000, 3001])]),
            ..Form::default()
        };
        let forms = HashMap::from([(MORGOTT.1[0], Arc::new(form))]);
        let plays = |at, first| {
            [
                (at, Pick(1, 7)),
                (at, Plays(1, first)),
                (at + 20, Plays(1, first + 1)),
                (at + 40, Plays(1, 0)),
            ]
        };
        let listed = |second: &[(Ticks, Does)], phase| {
            let changes = [(100, Does::Gets(1, CHANGED))];
            let fight = [&plays(10, 3000)[..], &changes, second].concat();
            let book = book_against(MORGOTT.0, MORGOTT.1, &[&fight]);
            let scope = Scope {
                phase,
                ..all_of(&[true])
            };
            let list = list(&book, &scope, &forms, &[]).0.remove(0);
            let singles = list.singles.attacks.iter();
            let singles = singles.map(|one| (one.number, one.version.clone(), one.tries.len()));
            let singles: Vec<(i32, Option<Version>, usize)> = singles.collect();
            let combos = list.combos.all.iter();
            let combos = combos.map(|one| one.attacks.iter().map(|came| came.number).collect());
            let combos: Vec<Vec<i32>> = combos.collect();
            let versions = [0, 1].map(|phase| list.singles.in_phase(3000, phase));
            let others = [3000, 3001, 1_003_000].map(|number| {
                let others = list.singles.others(number);
                others.map(|(number, _)| *number).collect::<Vec<_>>()
            });
            assert_eq!(others, [vec![1_003_000], vec![], vec![3000]]);
            (singles, combos, versions)
        };
        let later = &plays(110, 1_003_000);
        let first = || (3000, Some(Phases(vec![0])), 1);
        let second = || (1_003_000, Some(Phases(vec![1])), 1);
        let (all, combos, versions) = listed(later, None);
        assert_eq!(all, [first(), (3001, None, 2), second()]);
        assert_eq!(combos, [[3000, 3001], [1_003_000, 3001]]);
        assert_eq!(versions, [3000, 1_003_000]);
        // The other one never comes in the phase.
        assert_eq!(listed(later, Some(0)).0, [first(), (3001, None, 1)]);
        assert_eq!(listed(later, Some(1)).0, [(3001, None, 1), second()]);
        // Both came in the first phase.
        let (all, ..) = listed(&plays(60, 1_003_000), None);
        let own = |number| (number, Some(Animation), 1);
        assert_eq!(all, [own(3000), (3001, None, 2), own(1_003_000)]);
        // Only the second one ever came, so nothing else has its number.
        let only = plays(60, 1_003_000);
        let book = book_against(MORGOTT.0, MORGOTT.1, &[&only]);
        let list = list(&book, &all_of(&[true]), &forms, &[]).0.remove(0);
        let all = list.singles.attacks.iter();
        let all: Vec<_> = all.map(|one| (one.number, one.version.clone())).collect();
        assert_eq!(all, [(3001, None), (1_003_000, None)]);
    }

    #[test]
    fn phases_have_their_own_combos() {
        let mut fight = Vec::new();
        for (at, act) in (1..).map(|turn| turn * 20).zip([7, 7, 9, 7, 8, 8]) {
            if at == 80 {
                fight.push((at, Does::Gets(1, CHANGED)));
            }
            fight.extend([
                (at, Pick(1, act)),
                (at, Plays(1, 3000)),
                (at + 9, Plays(1, 0)),
            ]);
        }
        let book = book_against(MORGOTT.0, MORGOTT.1, &[&fight]);
        assert_eq!(book.phases, ["Phase 1", "Phase 2"]);
        assert_eq!(book.phase_forms(), None);
        let acts = |phase| -> Vec<u8> {
            let scope = Scope {
                phase,
                ..all_of(&[true])
            };
            let list = list(&book, &scope, &HashMap::new(), &[]).0.remove(0);
            list.combos.all.iter().filter_map(|one| one.act).collect()
        };
        assert_eq!(acts(None), [7, 7, 9, 7, 8, 8]);
        assert_eq!(acts(Some(0)), [7, 7, 9]);
        assert_eq!(acts(Some(1)), [7, 8, 8]);
    }

    /// What came of the first attack of each fight, when attack 3000 can hit in `window`.
    fn threats(fights: &[Vec<(Ticks, Does)>], window: Window) -> Vec<Threat> {
        let fights: Vec<&[(Ticks, Does)]> = fights.iter().map(Vec::as_slice).collect();
        let book = book_of(&fights);
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])])),
            ..Form::default()
        };
        let forms = HashMap::from([(ONE, Arc::new(form))]);
        let (_, outcomes) = list(&book, &Scope::default(), &forms, &[]);
        let entries = book.entries.iter();
        let first = entries.map(|entry| outcomes[&entry.id][0].tried.threats[0].clone());
        first.collect()
    }

    #[test]
    fn an_attack_reaches_as_far_as_it_hit_in_any_fight() {
        // Each time from another distance. The game's files say 4 m, but it hits
        // once at 5 m.
        let fights = [300, 460, 500, 520, 900].map(|away| {
            let mut fight = vec![(0, Away(1, away)), (10, Pick(1, 7)), (10, Plays(1, 3000))];
            if away == 500 {
                fight.push((20, Hits(1, 900)));
            }
            fight
        });
        let window = Window {
            from: 1.,
            until: 1.2,
            attacks: vec![1],
            reach: vec![4.; 6],
            is_melee: true,
        };
        let could_hit = threats(&fights, window).into_iter();
        let could_hit: Vec<bool> = could_hit.map(|threat| threat.could_hit()).collect();
        assert_eq!(could_hit, [true, true, true, false, false]);
    }

    #[test]
    fn what_was_shot_comes_when_it_landed_in_other_fights() {
        let shot = |hits: &[(Ticks, Does)]| {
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
        let fights = [shot(&[(45, Hits(1, 900))]), shot(&[])];
        let answer = |is_melee| {
            let window = Window {
                from: 0.,
                until: 0.1,
                attacks: vec![1],
                reach: vec![2.; 3],
                is_melee,
            };
            let threat = threats(&fights, window).remove(1);
            (threat.when() / TENTH, threat.answer.map(|did| did.doing))
        };
        assert_eq!(answer(false), (45, Some(Doing::Rolling)));
        // A weapon doesn't hit that late, so the hit was from something else.
        assert_eq!(answer(true).1, Some(Doing::Walking));
    }

    #[test]
    fn an_attack_counts_by_what_the_player_held_when_it_began() {
        let fight = [
            (0, Holds(100)),
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (15, Holds(200)),
            (20, Plays(1, 3001)),
            (30, Plays(1, 0)),
        ];
        let book = book_of(&[&fight]);
        assert_eq!(book.entries[0].story.weapons, [100, 200]);
        let came = |weapon| {
            let filters = Filters {
                weapon: Some(weapon),
                ..Filters::default()
            };
            let scope = Scope {
                filters,
                ..all_of(&[true])
            };
            let list = list(&book, &scope, &HashMap::new(), &[]).0.remove(0);
            let singles = list.singles.attacks.iter();
            singles.map(|one| one.tries.len()).collect::<Vec<_>>()
        };
        assert_eq!([came(100), came(200)], [[1, 0], [0, 1]]);
    }

    #[test]
    fn a_filter_for_a_weapon_only_has_attacks_with_it() {
        // An R1 with the dagger in their right hand, and one with the fist weapon in their
        // left hand once they hold that in both.
        const DAGGER: i64 = 100;
        const FIST: i64 = 200;
        let fight = |grip, attack| {
            vec![
                (0, Holds(DAGGER)),
                (0, Does::HoldsLeft(FIST)),
                (0, Does::Grips(grip)),
                (10, Pick(1, 7)),
                (10, Plays(1, 3000)),
                (20, Does::Moves(attack)),
                (25, Lands(1, 100)),
                (30, Does::Moves(27_100)),
            ]
        };
        let fights = [fight(1, 30_000), fight(2, 32_000)];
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
            let list = list(&book, &scope, &HashMap::new(), &[]).0.remove(0);
            let single = &list.singles.attacks[0];
            // They attacked each time, whatever it was with.
            assert!(single.unanswered().is_empty());
            let replies = single.replies.iter();
            replies.map(|one| one.moves.wielded).collect::<Vec<_>>()
        };
        let one = |weapon, two_handed| Wielded::One { weapon, two_handed };
        let (dagger, fist) = (one(DAGGER, false), one(FIST, true));
        assert_eq!(shown(None), [dagger, fist]);
        // Both were in a hand all the time, but only one of them attacked each time.
        assert_eq!(shown(Some(DAGGER)), [dagger]);
        assert_eq!(shown(Some(FIST)), [fist]);
    }
}
