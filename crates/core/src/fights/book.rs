//! What the Boss stats page shows of the recorded fights.
use super::{
    attacks::{self, Form},
    behavior::{self, Spot},
    cast,
    course::Course,
    punishes::{Hands, Move, Once, Samples},
    summary::{self, Summary},
};
use crate::route::game_id;
use anyhow::Result;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks,
    attempt::{self, Cause, Mark, Noted, Outcome, Phase},
    contact::{Contact, PLAYER},
    gaps::{self, Stroke},
    player::History,
    record::{self, Category, Event, Kind, Mode, Timed, Tool, Value},
    rules::{self, Broken, FLASK, PHYSICK, Rule},
    track::Track,
    uses::{self, Next, Use},
};
use veyveytool_games::{
    Game,
    eldenring::{self, casts::Cast, resources::buffs},
};
use veyveytool_storage::{Fights, FoughtBoss};

const SECOND: Ticks = 10_000_000;

/// Several bosses can have acts with the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BossAct {
    /// The NPC parameter of the boss.
    pub param: u32,
    pub act: u8,
}

/// What made an attempt fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fatal {
    Act(BossAct),
    /// An attack of a character whose act isn't known, by the game's ID.
    Attack(u32),
    /// Something nobody owned, such as fire on the ground.
    Hazard,
    /// A death that nobody else caused, such as a fall.
    Death,
}

/// What everyone did to each other in a fight.
#[derive(Debug, Default, PartialEq)]
pub struct Story {
    /// By time, see [`Fights::outline`].
    pub events: Vec<Timed>,
    /// What bosses did, in order.
    pub uses: Vec<Use>,
    pub player: History,
    pub distances: Track,
    /// Of the bosses, and of the player.
    pub stance: Track,
    pub stamina: Track,
    /// What the player held from some moment on.
    hands: Vec<(Ticks, Hands)>,
    /// What they held when bosses attacked, without anything twice.
    pub weapons: Vec<Hands>,
    /// Which act a practice tool made someone pick from some moment on, 0 for none.
    forced: Vec<(Ticks, u32, i64)>,
    /// The moves of the player that hit a boss.
    pub(super) samples: HashMap<Move, Samples>,
    pub(super) broken: Broken,
    /// Each boss with a time from when until when it was alive, in order.
    alive: Vec<(u32, Ticks, Ticks)>,
    /// When each phase was first noticed, see [`cast::begins`].
    begins: Vec<(usize, Ticks)>,
    /// Whether the player had No Death on at any time.
    pub no_death: bool,
    /// Whether hits happened that weren't read.
    pub missing: bool,
    pub marks: Vec<Noted>,
}

/// Hits of the same attack this close together, outside of any act, are ticks of
/// one hit.
const SAME_HIT: Ticks = SECOND;

/// Stance is only noted every tenth of a second or so.
const NOTED: Ticks = 2_000_000;

/// How many fights against other bosses to look for moves in.
const OTHERS: usize = 20;

impl Story {
    /// `cast` is who can belong to the boss.
    fn new(mut events: Vec<Timed>, cast: &Cast) -> Self {
        cast::join(cast, &mut events);
        let begins = cast::begins(cast, &events);
        let alive = alive(&events, cast);
        let [distances, stance, stamina] = [Value::Distance, Value::Stance, Value::Stamina]
            .map(|value| Track::new(&events, value));
        let hands = hands(&events);
        let forced = events.iter().filter_map(|timed| match timed.event {
            Event::Changed {
                thing,
                value: Value::Tool,
                detail,
                now,
            } if detail == Tool::ForcedAct as i64 => Some((timed.at, thing, now)),
            _ => None,
        });
        let forced = forced.collect();
        let no_death = events.iter().any(|timed| {
            matches!(timed.event, Event::Changed {
                thing: PLAYER,
                value: Value::Tool,
                detail,
                now,
                ..
            } if detail == Tool::NoDeath as i64 && now != 0)
        });
        let missed = |timed: &Timed| matches!(timed.event, Event::Missed { hits: 1.., .. });
        let missing = events.iter().any(missed);
        let player = History::new(&events, eldenring::motion::motion);
        let broken = rules::broken(&events, &player, buffs::is_buff);
        // They are most of the events, and take far less room there.
        events.retain(|timed| !matches!(timed.event, Event::Changed { .. }));
        let marks = record::for_judging(&events).0;
        let bosses: HashSet<u32> = bosses(&events).map(|(thing, _)| thing).collect();
        let mut uses = uses::uses(&events);
        // What spirit ashes and lesser enemies do isn't an attack of the boss.
        uses.retain(|one| bosses.contains(&one.thing));
        let mut story = Self {
            uses,
            player,
            distances,
            stance,
            stamina,
            hands,
            weapons: Vec::new(),
            forced,
            samples: HashMap::new(),
            broken,
            alive,
            begins,
            no_death,
            missing,
            marks,
            events,
        };
        story.samples = story.measure();
        for one in &story.uses {
            let held = story.held(one.at);
            if !story.weapons.contains(&held) {
                story.weapons.push(held);
            }
        }
        story
    }

    /// What the player held at a moment.
    pub fn held(&self, at: Ticks) -> Hands {
        let changed = self.hands.partition_point(|(from, _)| *from <= at);
        let held = self.hands[..changed].last().or(self.hands.first());
        held.map_or([0; 2], |(_, hands)| *hands)
    }

    /// Whether another boss was alive when one of them began this.
    pub(super) fn has_company(&self, one: &Use) -> bool {
        let mut others = self.alive.iter().filter(|(thing, ..)| *thing != one.thing);
        others.any(|(_, from, until)| (*from..*until).contains(&one.at))
    }

    /// The bosses that are alive at a moment.
    pub(super) fn alive_at(&self, at: Ticks) -> impl Iterator<Item = u32> {
        let alive = self.alive.iter();
        let alive = alive.filter(move |(_, from, until)| (*from..*until).contains(&at));
        alive.map(|(thing, ..)| *thing)
    }

    /// How many bosses were alive at the same time, at most.
    fn most_alive(&self) -> usize {
        let began = self.alive.iter().map(|(_, from, _)| *from);
        let counts = began.map(|at| self.alive_at(at).count());
        counts.max().unwrap_or(0)
    }

    /// Whether a practice tool made the boss pick this.
    pub fn is_forced(&self, one: &Use) -> bool {
        let earlier = self.forced.iter().rev();
        let mut mine = earlier.filter(|(at, thing, _)| *at <= one.picked && *thing == one.thing);
        mine.next()
            .is_some_and(|(_, _, act)| *act == i64::from(one.act))
    }

    /// What the boss picked itself after one of the uses, unless something else came
    /// in between.
    pub fn next(&self, place: usize) -> Option<behavior::Next> {
        let one = self.uses.get(place)?;
        let mut later = self.uses[place + 1..].iter();
        let next = later.find(|later| later.thing == one.thing)?;
        (one.next == Next::Attack && !self.is_forced(next)).then(|| behavior::Next {
            act: next.act,
            spot: Spot::new(next.distance, next.angle),
            drank: [FLASK, PHYSICK]
                .iter()
                .any(|name| self.player.began(name, one.at, next.picked)),
        })
    }

    fn measure(&self) -> HashMap<Move, Samples> {
        let bosses: HashSet<u32> = self.bosses().map(|(thing, _)| thing).collect();
        let mut all: HashMap<Move, Samples> = HashMap::new();
        let mut later = &self.events[..];
        for chain in self.player.chains() {
            later = &later[later.partition_point(|timed| timed.at < chain.at)..];
            let during = later.iter().take_while(|timed| timed.at <= chain.lands);
            let last = during
                .filter_map(|timed| match &timed.event {
                    Event::Contact(contact)
                        if contact.attacker == Some(PLAYER)
                            && bosses.contains(&contact.victim)
                            && contact.damage > 0 =>
                    {
                        Some((timed.at, contact.victim))
                    }
                    _ => None,
                })
                .last();
            if let Some((last, victim)) = last {
                let once = Once {
                    last_hit: last,
                    distance: self.distances.at(victim, chain.at),
                    stamina: self.stamina.lost(PLAYER, chain.at, chain.until),
                    damage: self.landed(victim, chain.at, last + 1) as f32,
                    stance: self.stance.lost(victim, chain.at, last + NOTED),
                };
                let key = Move {
                    names: chain.moves.clone(),
                    hands: self.held(chain.at),
                };
                all.entry(key).or_default().add(&chain, once);
            }
        }
        all
    }

    /// The number of each boss that took part, with its NPC parameter.
    pub fn bosses(&self) -> impl Iterator<Item = (u32, u32)> {
        bosses(&self.events)
    }

    /// The damage that the player did to someone from one moment until another.
    pub fn landed(&self, thing: u32, from: Ticks, until: Ticks) -> i64 {
        let from = self.events.partition_point(|timed| timed.at < from);
        let during = self.events[from..]
            .iter()
            .take_while(|timed| timed.at < until);
        during
            .filter_map(|timed| match &timed.event {
                Event::Contact(contact)
                    if contact.attacker == Some(PLAYER) && contact.victim == thing =>
                {
                    Some(i64::from(contact.damage.max(0)))
                }
                _ => None,
            })
            .sum()
    }

    /// How often the player was hit. Several hits of one attack use count once. `by`
    /// is [`Blame::by`].
    fn hits(&self, by: &[Option<usize>]) -> usize {
        let mut by_use = HashSet::new();
        let mut others = 0;
        let mut last: HashMap<(Option<u32>, u32), Ticks> = HashMap::new();
        for ((at, contact), by) in self.taken().zip(by) {
            if let Some(place) = by {
                by_use.insert(place);
                continue;
            }
            let before = last.insert((contact.attacker, contact.attack), at);
            if before.is_none_or(|before| at - before > SAME_HIT) {
                others += 1;
            }
        }
        by_use.len() + others
    }

    /// Contacts that count as the player being hit.
    pub(super) fn taken(&self) -> impl Iterator<Item = (Ticks, &Contact)> {
        self.events.iter().filter_map(|timed| match &timed.event {
            Event::Contact(contact) if contact.hits_player() => Some((timed.at, contact)),
            _ => None,
        })
    }

    pub fn act(&self, one: &Use) -> BossAct {
        let mut bosses = self.bosses();
        BossAct {
            param: bosses
                .find(|(thing, _)| *thing == one.thing)
                .map_or(0, |(_, param)| param),
            act: one.act,
        }
    }

    /// Adds how often the boss with these NPC parameters picked each act itself.
    fn count_acts(&self, param: u32, acts: &mut HashMap<u8, usize>) {
        for one in self.uses.iter().filter(|one| !self.is_forced(one)) {
            let BossAct { param: whose, act } = self.act(one);
            if whose == param {
                *acts.entry(act).or_default() += 1;
            }
        }
    }
}

fn bosses(events: &[Timed]) -> impl Iterator<Item = (u32, u32)> {
    events.iter().filter_map(|timed| match &timed.event {
        Event::Thing(thing) if thing.kind == Kind::Boss => Some((thing.number, thing.param)),
        _ => None,
    })
}

/// When each boss was alive. A form can go away with health left when the next one
/// comes, and then it does nothing anymore.
///
/// A boss comes when its health bar does. Where somebody fights without having one, the
/// bars don't tell who is there, and it comes when it first does something.
fn alive(events: &[Timed], cast: &Cast) -> Vec<(u32, Ticks, Ticks)> {
    let mut acted: HashMap<u32, Ticks> = HashMap::new();
    let mut barred: HashSet<u32> = HashSet::new();
    for timed in events {
        match timed.event {
            Event::Act { thing, .. } | Event::Animation { thing, .. } => {
                acted.insert(thing, timed.at);
            }
            Event::Mark(Mark::Bar { thing, .. }) => {
                barred.insert(thing);
            }
            _ => {}
        }
    }
    let bodies = bosses(events).filter(|(_, param)| cast.is_body(*param));
    let bodies: HashSet<u32> = bodies.map(|(thing, _)| thing).collect();
    let by_acts = !bodies.is_subset(&barred);
    let mut came: Vec<(u32, Ticks)> = Vec::new();
    let mut alive: Vec<(u32, Ticks, Ticks)> = Vec::new();
    for timed in events {
        let (thing, down) = match timed.event {
            Event::Mark(Mark::Bar { thing, .. }) if !by_acts => (thing, None),
            Event::Act { thing, .. } if by_acts && bodies.contains(&thing) => (thing, None),
            Event::Mark(Mark::Down { thing, down }) => (thing, Some(down)),
            Event::Changed {
                thing,
                value: Value::Hp,
                now,
                ..
            } if bodies.contains(&thing) && !barred.contains(&thing) => (thing, Some(now <= 0)),
            _ => continue,
        };
        let Some(down) = down else {
            if came.iter().all(|(other, _)| *other != thing) {
                came.push((thing, timed.at));
                alive.push((thing, timed.at, Ticks::MAX));
            }
            continue;
        };
        let last = alive.iter_mut().rfind(|(other, ..)| *other == thing);
        match last {
            Some((_, _, until)) if down => *until = timed.at.min(*until),
            Some((_, _, Ticks::MAX)) | None => {}
            Some(_) => alive.push((thing, timed.at, Ticks::MAX)),
        }
    }
    for (thing, from, until) in &mut alive {
        let last = acted.get(thing).copied().unwrap_or(*from).max(*from);
        let next = came.iter().find(|(other, at)| other != thing && *at > last);
        if let Some((_, next)) = next {
            *until = next.min(until).to_owned();
        }
    }
    alive
}

/// What hit the player in a fight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Blame {
    /// For each time that the player was hit, the place of the use that did it.
    by: Vec<Option<usize>>,
    /// The contact that made it fail, with its place among those times.
    failed: Option<(Option<usize>, Contact)>,
}

impl Blame {
    /// Which of the times that the player was hit made it fail.
    pub(super) fn failed(&self) -> Option<usize> {
        self.failed.as_ref()?.0
    }
}

/// One recorded fight in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: i64,
    /// Counts the fights against this boss.
    pub number: i64,
    pub mode: Mode,
    pub category: i64,
    /// Unix time in milliseconds.
    pub began_at: i64,
    pub summary: Summary,
    /// The phases it got to. One when they aren't known.
    pub phases: Vec<Phase>,
    pub fatal: Option<Fatal>,
    /// How often the player was hit, several hits of one attack counted once.
    pub hits: usize,
    pub blame: Blame,
    pub story: Arc<Story>,
    /// How close the swings of the bosses came. Empty when that wasn't worked out.
    pub strokes: Arc<Vec<Stroke>>,
    /// Whether that can still be worked out, or better than it was.
    pub is_unmeasured: bool,
    /// Bytes of its movement file, `None` when it is gone.
    pub movement: Option<u64>,
}

impl Entry {
    /// Finds out which attacks hit the player. `forms` has what the game's files say
    /// about each form of the boss: something that was shot can land when the boss
    /// already does something else.
    fn find_blame(&mut self, forms: &HashMap<u32, Arc<Form>>) {
        self.blame.by = attacks::hits_by(&self.story, forms);
        self.hits = self.story.hits(&self.blame.by);
        self.fatal = self
            .summary
            .verdict
            .failed
            .map(|_| match &self.blame.failed {
                None => Fatal::Death,
                Some((nth, contact)) => {
                    let by = nth.and_then(|nth| self.blame.by[nth]);
                    match (by, contact.attacker) {
                        (Some(place), _) => Fatal::Act(self.story.act(&self.story.uses[place])),
                        (None, None) => Fatal::Hazard,
                        (None, Some(PLAYER)) => Fatal::Death,
                        (None, Some(_)) => Fatal::Attack(contact.attack),
                    }
                }
            });
    }

    /// The kill time, or how long the fight went on without a kill.
    pub fn time(&self) -> Ticks {
        self.summary
            .verdict
            .kill_time
            .unwrap_or(self.summary.length)
    }

    /// How far into the fight something is, counted from the first health bar
    /// without cutscenes.
    pub fn played(&self, at: Ticks) -> Ticks {
        attempt::played(&self.story.marks, self.summary.start, at)
    }

    /// The place of the phase that was going on at some moment, see [`Book::phases`].
    pub fn phase(&self, at: Ticks) -> usize {
        let begun = self.phases.partition_point(|phase| phase.began <= at);
        let phase = self.phases.get(begun.max(1) - 1);
        phase.map_or(0, |phase| phase.place)
    }

    /// Every time that one of `rules` was broken, in order.
    pub fn broken(&self, rules: &[Rule]) -> Vec<(Rule, Ticks)> {
        let broken = self.story.broken.iter();
        let mut broken: Vec<(Rule, Ticks)> = broken
            .filter(|(rule, _)| rules.contains(rule))
            .flat_map(|(rule, times)| times.iter().map(|at| (*rule, *at)))
            .collect();
        broken.sort_by_key(|(rule, at)| (*at, *rule));
        broken
    }
}

/// The fights against one boss.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    /// Everyone who was fought, the last one first.
    pub bosses: Vec<FoughtBoss>,
    pub boss: Option<FoughtBoss>,
    /// The NPC parameters of its forms: those that were met, or all known ones
    /// when it was never fought.
    pub params: Vec<u32>,
    pub categories: Vec<Category>,
    /// How many fights each of those has, against anyone. Those without any aren't
    /// there.
    pub category_sizes: HashMap<i64, i64>,
    /// Oldest first.
    pub entries: Vec<Entry>,
    /// What the phases of the boss are called, as far as anyone got. Fewer than two when
    /// they can't be told apart.
    pub phases: Vec<String>,
    /// The NPC parameters of the forms that attacked in each of them.
    pub forms_in: Vec<BTreeSet<u32>>,
    /// How many bosses were alive at the same time in any of the fights, at most.
    pub together: usize,
    /// What the game's files say about each form, see [`Self::learn`].
    pub forms: HashMap<u32, Arc<Form>>,
    /// The moves of the player in the last fights against others, apart for each of
    /// those bosses.
    pub others: Arc<HashMap<Move, Vec<Samples>>>,
    /// Bytes that all recorded fights take, and how much of it is movement.
    pub size: (u64, u64),
}

impl Book {
    /// Takes in what the game's files say about each form, by its NPC parameter. Says
    /// whether that is new.
    pub fn learn(&mut self, forms: &HashMap<u32, Arc<Form>>) -> bool {
        let new = self.forms != *forms;
        if new {
            self.forms.clone_from(forms);
            self.entries
                .iter_mut()
                .for_each(|entry| entry.find_blame(forms));
        }
        new
    }

    /// What all of these categories forbid.
    pub fn rules(&self, categories: &[i64]) -> Vec<Rule> {
        let chosen = self.categories.iter();
        let mut chosen = chosen.filter(|category| categories.contains(&category.id));
        let mut rules = chosen.next().map_or(Vec::new(), |one| one.rules.clone());
        for category in chosen {
            rules.retain(|rule| category.rules.contains(rule));
        }
        rules
    }

    /// The one form that attacked in each phase, when there is one and no other phase
    /// has it too.
    pub fn phase_forms(&self) -> Option<Vec<u32>> {
        let only = |forms: &BTreeSet<u32>| forms.first().copied().filter(|_| forms.len() == 1);
        let forms: Vec<u32> = self.forms_in.iter().map(only).collect::<Option<_>>()?;
        let different: HashSet<&u32> = forms.iter().collect();
        (forms.len() > 1 && different.len() == forms.len()).then_some(forms)
    }
}

/// The forms that attacked in each phase.
fn forms_in(entries: &[Entry], phases: usize) -> Vec<BTreeSet<u32>> {
    let mut forms = vec![BTreeSet::new(); phases];
    for entry in entries {
        let bosses: HashMap<u32, u32> = entry.story.bosses().collect();
        for one in &entry.story.uses {
            if let Some(param) = bosses.get(&one.thing) {
                forms[entry.phase(one.at)].insert(*param);
            }
        }
    }
    forms
}

/// Reads the fights against `boss`, or against the last boss that was fought.
/// `boss` can be one that never was.
/// Leaves out `current`, which is still being recorded. What didn't change since
/// `before` isn't read again, and what that learned is kept.
pub fn load(
    fights: &Fights,
    game: &str,
    boss: Option<&str>,
    current: Option<i64>,
    before: Option<&Book>,
) -> Result<Book> {
    let bosses = fights.bosses(game)?;
    let fought = bosses.iter().find(|fought| Some(&*fought.key) == boss);
    let mut known = eldenring::fight::bosses().filter(|_| game == game_id(Game::EldenRing));
    let new = match (fought, boss) {
        (None, Some(key)) => known.find(|known| known.key() == key),
        _ => None,
    };
    let boss = match &new {
        Some(new) => Some(FoughtBoss {
            key: new.key(),
            name: new.name.into(),
            attempts: 0,
            last: 0,
        }),
        None => fought.or(bosses.first()).cloned(),
    };
    let categories = fights.categories()?;
    let mut attempts = match &boss {
        Some(boss) => fights.attempts(game, &boss.key)?,
        None => Vec::new(),
    };
    attempts.retain(|attempt| Some(attempt.id) != current);
    let summaries = summary::summarize(&attempts, &categories)?;
    let known: HashMap<i64, &Arc<Story>> = before
        .iter()
        .flat_map(|book| &book.entries)
        .map(|entry| (entry.id, &entry.story))
        .collect();
    let same = before.filter(|before| {
        let key = |boss: &Option<FoughtBoss>| boss.as_ref().map(|boss| boss.key.clone());
        key(&before.boss) == key(&boss)
    });
    let forms = same.map_or(HashMap::new(), |before| before.forms.clone());
    let cast = (boss.as_ref()).map_or_else(Cast::default, |boss| cast::of(game, &boss.key));
    let signs = cast.effects();
    let entries = attempts
        .into_iter()
        .zip(summaries)
        .map(|(attempt, summary)| {
            // One that isn't complete can still grow, in another window.
            let story = match known.get(&attempt.id) {
                Some(story) if attempt.complete => Arc::clone(story),
                _ => Arc::new(Story::new(fights.outline(attempt.id, &signs)?, &cast)),
            };
            let failed = match summary.verdict.failed {
                Some((_, Cause::Contact(place))) => {
                    let (at, contact) = &attempt.contacts[place];
                    let same = |one: (Ticks, &Contact)| one == (*at, contact);
                    Some((story.taken().position(same), contact.clone()))
                }
                _ => None,
            };
            let mut entry = Entry {
                id: attempt.id,
                number: attempt.number,
                mode: attempt.header.mode,
                category: attempt.header.category,
                began_at: attempt.header.began_at,
                phases: attempt::phases(&attempt.marks, &story.begins, summary.verdict.over),
                summary,
                fatal: None,
                hits: 0,
                blame: Blame {
                    by: Vec::new(),
                    failed,
                },
                strokes: Arc::new(Stroke::all(&attempt.passed, &story.events)),
                is_unmeasured: attempt.movement.is_some()
                    && attempt.passed_by != Some(gaps::VERSION),
                story,
                movement: attempt.movement,
            };
            entry.find_blame(&forms);
            Ok(entry)
        })
        .collect::<Result<Vec<Entry>>>()?;
    let mut params: Vec<u32> = match new {
        Some(new) => new.params().collect(),
        None => entries
            .iter()
            .flat_map(|entry| entry.story.bosses())
            .map(|(_, param)| param)
            .collect(),
    };
    params.sort_unstable();
    params.dedup();
    let others = match same {
        Some(before) => Arc::clone(&before.others),
        None => Arc::new(others(fights, game, &bosses, boss.as_ref(), current)?),
    };
    let reached = entries.iter().flat_map(|one| &one.phases);
    let reached = reached.map(|phase| phase.place + 1).max().unwrap_or(0);
    let mut phases = cast.phases();
    phases.truncate(reached);
    let forms_in = forms_in(&entries, reached.max(1));
    let (database, movement) = fights.size()?;
    Ok(Book {
        bosses,
        boss,
        params,
        categories,
        category_sizes: fights.category_sizes()?,
        phases,
        forms_in,
        together: (entries.iter().map(|entry| entry.story.most_alive()))
            .max()
            .unwrap_or(0),
        forms,
        entries,
        others,
        size: (database + movement, movement),
    })
}

/// The moves of the player in the last fights against anyone but `boss`.
fn others(
    fights: &Fights,
    game: &str,
    bosses: &[FoughtBoss],
    boss: Option<&FoughtBoss>,
    current: Option<i64>,
) -> Result<HashMap<Move, Vec<Samples>>> {
    let mut all: HashMap<Move, Vec<Samples>> = HashMap::new();
    let mut left = OTHERS;
    let others = bosses
        .iter()
        .filter(|other| Some(&other.key) != boss.map(|boss| &boss.key));
    for other in others {
        let cast = cast::of(game, &other.key);
        let signs = cast.effects();
        let attempts = fights.attempts(game, &other.key)?;
        let attempts = attempts.iter().rev().filter(|one| Some(one.id) != current);
        let mut against: HashMap<Move, Samples> = HashMap::new();
        for attempt in attempts.take(left) {
            left -= 1;
            let story = Story::new(fights.outline(attempt.id, &signs)?, &cast);
            for (one, samples) in story.samples {
                against.entry(one).or_default().join(&samples);
            }
        }
        for (one, samples) in against {
            all.entry(one).or_default().push(samples);
        }
        if left == 0 {
            break;
        }
    }
    Ok(all)
}

/// What is known from all recorded fights about the acts of one NPC.
#[derive(Clone, Debug, PartialEq)]
pub struct Met {
    /// The key of the boss that it is, or is a part of.
    pub boss: String,
    /// How often it used each act, without those that a practice tool picked.
    pub acts: HashMap<u8, usize>,
}

/// How often the boss with these NPC parameters and one of these names used its acts,
/// if it is one that can be recorded. `book` has fights that were read already.
pub fn met(
    fights: &Fights,
    game: &str,
    (param, names): (u32, &[String]),
    book: Option<&Book>,
) -> Result<Option<Met>> {
    // The known parameters lack some, and some of them are of another boss.
    let likely = |boss: &eldenring::fight::Known| {
        let has_param = boss.params().any(|one| one == param);
        let has_name = names.iter().any(|name| name == boss.name);
        (has_param || has_name).then_some((has_param && has_name, has_param))
    };
    let known = eldenring::fight::bosses().filter(|_| game == game_id(Game::EldenRing));
    let known = known.filter_map(|boss| Some((likely(&boss)?, boss)));
    let Some((_, boss)) = known.max_by_key(|(likely, _)| *likely) else {
        return Ok(None);
    };
    let entries = book.iter().flat_map(|book| &book.entries);
    let read: HashMap<i64, &Arc<Story>> = entries.map(|one| (one.id, &one.story)).collect();
    let boss = boss.key();
    let cast = cast::of(game, &boss);
    let signs = cast.effects();
    let mut acts = HashMap::new();
    for attempt in fights.attempts(game, &boss)? {
        match read.get(&attempt.id) {
            Some(story) if attempt.complete => story.count_acts(param, &mut acts),
            _ => {
                Story::new(fights.outline(attempt.id, &signs)?, &cast).count_acts(param, &mut acts)
            }
        }
    }
    Ok(Some(Met { boss, acts }))
}

/// The key and the name of every boss, those who were fought first.
pub fn choices(book: &Book) -> Vec<(String, String)> {
    let fought = book.bosses.iter().map(|boss| {
        let name = format!("{} · {}", boss.name, boss.attempts);
        (boss.key.clone(), name)
    });
    let all: Vec<_> = eldenring::fight::bosses().collect();
    let new = all.iter().filter_map(|boss| {
        let key = boss.key();
        if book.bosses.iter().any(|fought| fought.key == key) {
            return None;
        }
        let same = all.iter().filter(|other| other.name == boss.name).count();
        let name = match same {
            1 => boss.name.to_owned(),
            _ => format!("{} · {}", boss.name, boss.area),
        };
        Some((key, name))
    });
    fought.chain(new).collect()
}

/// How many fights ended in which way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub killed: usize,
    /// Including bosses that were beaten after failing.
    pub failed: usize,
    pub left: usize,
    pub practice: usize,
    /// The time and the ID of the fastest attempt that was a kill.
    pub best: Option<(Ticks, i64)>,
}

impl Tally {
    pub fn attempts(&self) -> usize {
        self.killed + self.failed + self.left
    }
}

pub fn tally<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Tally {
    let mut tally = Tally::default();
    for entry in entries {
        if entry.mode == Mode::Practice {
            tally.practice += 1;
            continue;
        }
        match entry.summary.outcome {
            Outcome::Killed => {
                tally.killed += 1;
                let time = entry.summary.verdict.kill_time;
                let time = time.map(|time| (time, entry.id));
                tally.best = tally.best.into_iter().chain(time).min();
            }
            Outcome::KilledAfterFailing | Outcome::Failed => tally.failed += 1,
            Outcome::Abandoned => tally.left += 1,
        }
    }
    tally
}

/// What the player fought with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Setup {
    /// 0 when it isn't known.
    pub level: i64,
    /// How often the game was beaten before.
    pub cycle: i64,
    /// The weapons in the right and the left hand, with their upgrades.
    pub weapons: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// A boss used an act.
    Act(BossAct),
    /// The boss was staggered and couldn't do anything, after the use at this place in
    /// the fight.
    Stagger(usize),
    /// The boss didn't attack.
    Pause,
    /// A phase began, by its place in [`Book::phases`].
    Phase(usize),
    Failed(Fatal),
    Died,
    Killed,
    /// The player went away, or recording stopped.
    Left,
}

/// One line of a fight, in the order in which it happened.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    /// Counted from the first health bar, without cutscenes.
    pub at: Ticks,
    pub what: What,
    /// The damage of each hit on the player.
    pub taken: Vec<i32>,
    /// How often the player hit, and the damage of it all.
    pub landed: usize,
    pub damage: i64,
    /// The place of an act in the uses of the story.
    pub used: Option<usize>,
}

/// One fight from start to end.
#[derive(Clone, Debug, PartialEq)]
pub struct Fight {
    pub id: i64,
    pub setup: Setup,
    pub course: Course,
    pub moments: Vec<Moment>,
}

pub fn open(fights: &Fights, entry: &Entry) -> Result<Fight> {
    let events = fights.events(entry.id)?;
    Ok(Fight {
        id: entry.id,
        setup: setup(&events),
        course: entry.course(),
        moments: moments(&events, entry),
    })
}

fn setup(events: &[Timed]) -> Setup {
    let mut setup = Setup::default();
    // What changes later isn't what the fight began with.
    for Timed { event, .. } in events.iter().take_while(|timed| timed.at < SECOND) {
        let Event::Changed {
            thing: PLAYER,
            value,
            detail,
            now,
        } = *event
        else {
            continue;
        };
        let is = |what: record::Setup| value == Value::Setup && detail == what as i64;
        if is(record::Setup::Level) {
            setup.level = now;
        } else if is(record::Setup::Cycle) {
            setup.cycle = now;
        }
    }
    let first = hands(events);
    let first = first.iter().rfind(|(at, _)| *at < SECOND);
    let held = first.into_iter().flat_map(|(_, hands)| hands);
    let names = held.filter_map(|weapon| eldenring::fight::weapon_name(*weapon));
    setup.weapons.extend(names);
    setup
}

/// "Iron Ball, Flail +3", or "2 Iron Ball" for the same in both hands.
pub fn weapons_name(hands: Hands) -> String {
    let names = hands.map(eldenring::fight::weapon_name);
    match names {
        [Some(right), Some(left)] if right == left => format!("2 {right}"),
        names => {
            let names: Vec<String> = names.into_iter().flatten().collect();
            names.join(", ")
        }
    }
}

/// What the player held each time that it changed.
fn hands(events: &[Timed]) -> Vec<(Ticks, Hands)> {
    let mut weapons = [0; 6];
    let mut chosen = [0, 0];
    let mut held: Vec<(Ticks, Hands)> = Vec::new();
    for Timed { at, event } in events {
        let Event::Changed {
            thing: PLAYER,
            value,
            detail,
            now,
        } = *event
        else {
            continue;
        };
        let is = |what: record::Setup| value == Value::Setup && detail == what as i64;
        let slot = usize::try_from(detail).ok();
        if is(record::Setup::RightWeapon) {
            chosen[0] = now;
        } else if is(record::Setup::LeftWeapon) {
            chosen[1] = now;
        } else if value == Value::Equipment
            && let Some(slot) = slot.and_then(|slot| weapons.get_mut(slot))
        {
            *slot = now;
        } else {
            continue;
        }
        // The game keeps the first left weapon, the first right one, and so on.
        let hand =
            |hand: usize, first: usize| weapons.get(chosen[hand].clamp(0, 2) as usize * 2 + first);
        let now = [hand(0, 1), hand(1, 0)].map(|weapon| weapon.copied().unwrap_or(0));
        match held.last_mut() {
            Some((last, hands)) if *last == *at => *hands = now,
            Some((_, hands)) if *hands == now => {}
            _ => held.push((*at, now)),
        }
    }
    held
}

/// Whether the player hit one of `bosses`.
pub(super) fn lands(contact: &Contact, bosses: &HashSet<u32>) -> bool {
    contact.attacker == Some(PLAYER) && bosses.contains(&contact.victim) && contact.damage > 0
}

/// `events` in the lines that a reader follows.
pub(super) fn moments(events: &[Timed], entry: &Entry) -> Vec<Moment> {
    let bosses: HashSet<u32> = entry.story.bosses().map(|(thing, _)| thing).collect();
    let line = |at, what| Moment {
        at,
        what,
        taken: Vec::new(),
        landed: 0,
        damage: 0,
        used: None,
    };
    let uses = &entry.story.uses;
    let mut moments: Vec<Moment> = uses
        .iter()
        .enumerate()
        .map(|(place, one)| Moment {
            used: Some(place),
            ..line(one.at, What::Act(entry.story.act(one)))
        })
        .collect();
    // What happened after each use and before the next one, by its place.
    let mut between: BTreeMap<usize, Moment> = BTreeMap::new();
    let mut by = entry.blame.by.iter();
    for Timed { at, event } in events {
        let Event::Contact(contact) = event else {
            continue;
        };
        let taken = contact.hits_player();
        let landed = lands(contact, &bosses);
        if !taken && !landed {
            continue;
        }
        let boss = if taken {
            contact.attacker
        } else {
            Some(contact.victim)
        };
        let begun = uses.partition_point(|one| one.at <= *at);
        let by = if taken { by.next() } else { None };
        let by = by.copied().flatten();
        // The last use of that boss, or of any of them for a hazard.
        let last = by.or_else(|| {
            uses[..begun]
                .iter()
                .rposition(|one| boss.is_none_or(|boss| one.thing == boss))
        });
        let moment = match last {
            Some(last) if by.is_some() || *at <= uses[last].until => &mut moments[last],
            _ => between.entry(begun).or_insert_with(|| {
                let staggered = last.filter(|last| uses[*last].next == Next::Stagger);
                line(*at, staggered.map_or(What::Pause, What::Stagger))
            }),
        };
        if taken {
            moment.taken.push(contact.damage);
        } else {
            moment.landed += 1;
            moment.damage += i64::from(contact.damage);
        }
    }
    moments.extend(between.into_values());
    let verdict = &entry.summary.verdict;
    moments.extend(
        (entry.phases.iter().skip(1)).map(|phase| line(phase.began, What::Phase(phase.place))),
    );
    if let (Some((at, _)), Some(fatal)) = (verdict.failed, entry.fatal) {
        moments.push(line(at, What::Failed(fatal)));
    }
    let died = events
        .iter()
        .find(|timed| timed.event == Event::Mark(Mark::PlayerDied));
    if let Some(died) = died {
        moments.push(line(died.at, What::Died));
    }
    let end = events.last().map_or(0, |last| last.at);
    if verdict.killed {
        let last_down = events
            .iter()
            .rfind(|timed| matches!(timed.event, Event::Mark(Mark::Down { down: true, .. })));
        moments.push(line(last_down.map_or(end, |down| down.at), What::Killed));
    } else if died.is_none() {
        moments.push(line(end, What::Left));
    }
    moments.sort_by_key(|moment| moment.at);
    for moment in &mut moments {
        moment.at = entry.played(moment.at);
    }
    moments
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fights::{
        attacks::{self, Form},
        scope::Scope,
    };
    use veyveytool_fights::attacks::{Moves, Window};

    /// An invented week of fights has to read like a real one.
    #[test]
    fn a_page_tells_how_every_fight_went() {
        let folder = tempfile::tempdir().unwrap();
        let fights = Fights::open(folder.path()).unwrap();
        super::super::sample::invent(&fights, 1_800_000_000_000).unwrap();
        let book = load(&fights, "elden-ring", None, None, None).unwrap();
        assert_eq!(book.boss.as_ref().unwrap().name, "Morgott, the Omen King");
        let tally = tally(&book.entries);
        assert_eq!(tally.attempts() + tally.practice, book.entries.len());
        assert!(tally.killed > 0 && tally.failed > 0 && tally.left > 0 && tally.practice > 0);
        for entry in &book.entries {
            let left = entry.summary.boss_left.unwrap();
            let fight = open(&fights, entry).unwrap();
            let last = fight.moments.last().unwrap();
            match entry.summary.outcome {
                Outcome::Killed | Outcome::KilledAfterFailing => {
                    assert_eq!((last.what, left), (What::Killed, 0.));
                }
                Outcome::Failed => {
                    // Others fail at the first hit, and the player can go on.
                    let normal = entry.category == crate::fights::NORMAL;
                    assert!(last.what == What::Died || !normal && last.what == What::Left);
                    let Some(Fatal::Act(fatal)) = entry.fatal else {
                        panic!("{:?}", entry.fatal);
                    };
                    // That hit is in the line of what it was blamed on.
                    let mut hits = fight.moments.iter().filter(|one| !one.taken.is_empty());
                    let hit = if normal {
                        hits.next_back()
                    } else {
                        hits.next()
                    };
                    assert_eq!(hit.unwrap().what, What::Act(fatal));
                }
                Outcome::Abandoned => assert_eq!(last.what, What::Left),
            }
            // Every hit is in exactly one line.
            let taken: usize = fight.moments.iter().map(|moment| moment.taken.len()).sum();
            assert_eq!(taken, entry.summary.hits);
            let lines = fight.moments.iter().filter(|one| !one.taken.is_empty());
            assert_eq!(entry.hits, lines.count(), "each attack hits once");
            let damage: i64 = fight.moments.iter().map(|moment| moment.damage).sum();
            assert!(damage as f32 >= 18_242. * (1. - left) - 1.);
        }
        // Everyone rolls, but only some aren't meant to.
        let rolled = |entry: &&Entry| !entry.broken(&[Rule::NoRoll]).is_empty();
        let breaks = |entry: &&Entry| !entry.broken(&book.rules(&[entry.category])).is_empty();
        let [rolled, broken] = [
            book.entries.iter().filter(rolled).count(),
            book.entries.iter().filter(breaks).count(),
        ];
        assert!(broken > 0 && broken < rolled, "{broken} of {rolled}");
        let all: Vec<i64> = book.categories.iter().map(|one| one.id).collect();
        assert_eq!(book.rules(&all[1..]), [Rule::NoRoll]);
        assert_eq!(book.rules(&all), [], "one of them allows it");
        // While it is recorded, a fight hasn't gone any way yet.
        let last = book.entries.last().unwrap().id;
        let without = load(&fights, "elden-ring", None, Some(last), Some(&book)).unwrap();
        assert_eq!(without.entries, book.entries[..book.entries.len() - 1]);
    }

    #[test]
    fn acts_count_for_the_boss_that_picked_them_itself() {
        use crate::fights::attacks::tests::{Does, ONE, TENTH, book_of};
        let act = |at, thing, act| [(at, Does::Pick(thing, act)), (at, Does::Plays(thing, 3000))];
        let fight = [
            act(10, 1, 7),
            act(20, 2, 7),
            [(30, Does::Forces(1, 7)), (35, Does::Moves(27_100))],
            act(40, 1, 7),
            [(50, Does::Forces(1, 0)), (55, Does::Moves(27_100))],
            act(60, 1, 8),
            act(70, 1, 7),
        ];
        let book = book_of(&[&fight.concat()]);
        assert_eq!(book.entries[0].story.uses[1].at, 20 * TENTH);
        let mut acts = HashMap::new();
        book.entries[0].story.count_acts(ONE, &mut acts);
        assert_eq!(acts, HashMap::from([(7, 2), (8, 1)]));
    }

    #[test]
    fn a_boss_that_was_never_fought_can_be_looked_at() {
        let folder = tempfile::tempdir().unwrap();
        let fights = Fights::open(folder.path()).unwrap();
        super::super::sample::invent(&fights, 1_800_000_000_000).unwrap();
        let book = load(&fights, "elden-ring", Some("10000850"), None, None).unwrap();
        assert_eq!(book.boss.as_ref().unwrap().name, "Margit, the Fell Omen");
        assert!(book.entries.is_empty());
        assert_eq!(book.params, [21_300_014]);
        // What worked against Morgott should fit here too.
        let window = Window {
            from: 0.5,
            until: 0.7,
            attacks: Vec::new(),
            reach: Vec::new(),
            is_melee: true,
        };
        let form = Form {
            moves: Some(Moves::new([(3000, vec![window])]).with_ends([(3000, 4.)])),
            acts: [(1, vec![3000])].into(),
            ..Form::default()
        };
        let forms = HashMap::from([(21_300_014, Arc::new(form))]);
        let list = attacks::list(&book, &Scope::default(), &forms, &[])
            .0
            .remove(0);
        let rows = list.unseen[0].should_fit(attacks::Which::All, &list.measured);
        let charged = rows.iter().find(|row| row.key.moves.name() == "Charged R2");
        assert!(charged.unwrap().measured.elsewhere);
        // Morgott comes first, once, and everyone has a name of their own.
        let choices = choices(&book);
        assert_eq!(choices[0].0, "11000800");
        let count = |part: fn(&(String, String)) -> &String| {
            choices.iter().map(part).collect::<HashSet<_>>().len()
        };
        assert_eq!(count(|(key, _)| key), choices.len());
        assert_eq!(count(|(_, name)| name), choices.len());
    }

    /// `events` with the times in seconds, as a fight that was recorded.
    fn recorded(events: Vec<(f64, Event)>) -> Fight {
        let folder = tempfile::tempdir().unwrap();
        let fights = Fights::open(folder.path()).unwrap();
        let header = record::Header {
            game: "elden-ring".into(),
            boss: "1".into(),
            boss_name: "Someone".into(),
            category: super::super::NORMAL,
            mode: Mode::Attempt,
            began_at: 0,
            game_version: String::new(),
        };
        let (id, _) = fights.begin(&header).unwrap();
        let events: Vec<Timed> = events
            .into_iter()
            .map(|(at, event)| Timed {
                at: (at * SECOND as f64) as Ticks,
                event,
            })
            .collect();
        fights.add(id, 0, events).unwrap();
        let book = load(&fights, "elden-ring", None, None, None).unwrap();
        open(&fights, &book.entries[0]).unwrap()
    }

    #[test]
    fn a_line_has_what_the_player_landed_and_not_what_others_did() {
        const BOSS: u32 = 1;
        const SUMMON: u32 = 2;
        let thing = |number, kind| {
            Event::Thing(record::Thing {
                number,
                kind,
                model: 0,
                param: 1,
                owner: None,
            })
        };
        let plays = |id| Event::Animation {
            thing: BOSS,
            id,
            from: 0.,
            length: 2.,
            over: false,
        };
        let hit = |attacker, victim, damage| {
            Event::Contact(Contact {
                attacker: Some(attacker),
                victim,
                attack: 1,
                player_table: attacker == PLAYER,
                landed: true,
                damage,
                stamina_damage: 0,
                stagger: 0,
                hp_before: Some(1000),
                caller: 0,
                switches: 0,
                record: Vec::new(),
            })
        };
        let fight = recorded(vec![
            (0., Event::Mark(Mark::Began)),
            (0., thing(BOSS, Kind::Boss)),
            (0., thing(SUMMON, Kind::Other)),
            (
                0.,
                Event::Mark(Mark::Bar {
                    thing: BOSS,
                    name: 1,
                }),
            ),
            // The clock stands still for three seconds.
            (1., Event::Mark(Mark::Cutscene { on: true })),
            (4., Event::Mark(Mark::Cutscene { on: false })),
            (
                5.,
                Event::Act {
                    thing: BOSS,
                    act: 7,
                    distance: 1.,
                    angle: 0.,
                    memory: Vec::new(),
                },
            ),
            (5., plays(3000)),
            (6., hit(BOSS, SUMMON, 300)),
            (6., hit(SUMMON, BOSS, 40)),
            (6., hit(PLAYER, BOSS, 100)),
            (6., hit(PLAYER, SUMMON, 9)),
            (6.5, plays(8000)),
            (7., hit(PLAYER, BOSS, 500)),
            (9., Event::Mark(Mark::PlayerLeft)),
        ]);
        let lines: Vec<_> = fight
            .moments
            .iter()
            .map(|one| (one.at / SECOND, one.what, one.landed, one.damage))
            .collect();
        assert_eq!(
            lines,
            [
                (2, What::Act(BossAct { param: 1, act: 7 }), 1, 100),
                (4, What::Stagger(0), 1, 500),
                (6, What::Left, 0, 0),
            ]
        );
        assert!(fight.moments.iter().all(|one| one.taken.is_empty()));
    }
}
