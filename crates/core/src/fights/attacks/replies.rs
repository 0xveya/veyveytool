//! What the player does to a boss after its attacks, and how much time that leaves them.
use super::{
    Form, Fought,
    single::{Bad, Single, Try, is_shot},
};
use crate::fights::{
    book::{Book, Combo},
    choices::{Decided, What},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::{Range, RangeInclusive},
    sync::Arc,
};
use veyveytool_fights::{
    Ticks, attacks,
    gaps::Near,
    player::{Chain, End},
    rules::Rule,
    side::Side,
    uses::{Next, Played, Use, attack},
    weapons::Wielded,
};

const SECOND: f32 = 10_000_000.;
/// What comes later than this after something has nothing to do with it.
const LATER: Ticks = 50_000_000;

/// Attacks of the player in a row, with what they were done with.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Move {
    pub names: Vec<&'static str>,
    pub wielded: Wielded,
}

impl Move {
    pub fn name(&self) -> String {
        joined(&self.names)
    }
}

/// "R1 × 2" or "Jumping R2, R1".
pub fn joined(attacks: &[&str]) -> String {
    let same = attacks.chunk_by(|one, next| one == next);
    let names = same.map(|same| match same.len() {
        1 => same[0].to_owned(),
        count => format!("{} × {count}", same[0]),
    });
    names.collect::<Vec<_>>().join(", ")
}

/// One time that the player attacked during or after an attack of the boss.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub moves: Move,
    /// The attack that it began in or after.
    pub during: During,
    pub thing: u32,
    pub at: Ticks,
    /// From when the player could do anything else, as far as the rules allow it. That is how
    /// it usually is if they were hit before that.
    pub free: Ticks,
    /// Whether that is known. Otherwise they ended it in a way that tells nothing, and it is
    /// when they did.
    pub free_is_known: bool,
    /// How often it hit the boss, and what all of it did.
    pub hits: usize,
    pub damage: i64,
    pub stance: f32,
    /// Whether something hit the player before they were free.
    pub caught: bool,
    /// Whether they were hit after the attack began and before this, or did something
    /// forbidden until its last move.
    pub spoiled: bool,
    pub next: After,
    /// The first that could hit the player then. `None` when it isn't known when.
    pub threat: Option<Threat>,
    /// What was shot before the punish and got to the player before they were free.
    pub shots: Shots,
    /// While the boss could decide on its next attack, and what it decided on. `None` when it
    /// did something else than that.
    pub decided: Range<Ticks>,
    pub what: Option<What>,
    /// The phase it was in then.
    pub phase: usize,
}

/// Where a [`Single`] has an attack.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum During {
    /// The place in [`Single::tries`].
    Try(usize),
    /// The place in [`Single::broken`].
    Broken(usize),
}

/// How likely it was that the boss decided on something in a phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Likely {
    pub what: What,
    pub phase: usize,
    /// From 0 to 1, out of all phases.
    pub chance: f64,
}

/// What followed a punish.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum After {
    /// The attack that is told by this, see [`Single::number`].
    Attack(i32),
    /// Something that the boss had shot before. It is this one as well when that hit the player
    /// before they were free.
    Shot,
    /// Another boss of the fight, which hit the player before they were free.
    OtherBoss,
    /// The boss was staggered.
    Stagger,
    /// Nothing for a while, or the fight was over.
    Nothing,
}

/// What could hit the player next after a punish.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Threat {
    /// Seconds from when they were free until it could hit. Negative when it came before.
    pub spare: f32,
    pub passed: Passed,
}

/// How many shots got to where the player was, and how many of them hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shots {
    pub came: usize,
    pub hits: usize,
}

/// How it went by the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Passed {
    /// It didn't get to where they were. The side is the one they were on.
    Missed(Option<Side>),
    /// It hit them, went through them or isn't known.
    Other,
}

/// How long it takes from the beginning of an attack of the player until they can do
/// anything else that `rules` allow.
pub(super) struct Recovery<'a> {
    rules: &'a [Rule],
    /// By the animation as well. The attacks of a row can have the same name and take
    /// differently long, and a charged attack begins with the animation of one that isn't.
    exactly: HashMap<(i32, &'static str, Wielded), Ticks>,
    /// By the name, for animations that were hardly ever seen.
    named: HashMap<(&'static str, Wielded), Ticks>,
}

impl<'a> Recovery<'a> {
    /// From every fight of the book.
    pub fn new(book: &Book, rules: &'a [Rule]) -> Self {
        /// So many times tell how long an animation takes.
        const ENOUGH: usize = 4;
        let mut recovery = Self {
            rules,
            exactly: HashMap::new(),
            named: HashMap::new(),
        };
        let mut exactly: HashMap<_, Vec<Ticks>> = HashMap::new();
        let mut named: HashMap<_, Vec<Ticks>> = HashMap::new();
        for combo in book.entries.iter().flat_map(|entry| entry.story.combos()) {
            let chain = &combo.chain;
            // An attack can be given up for a dodge before it hits, and the fight can be over
            // before they do anything else.
            let whole = combo.hit.is_some_and(|hit| hit.last >= chain.last);
            let is_over = chain.until < Ticks::MAX;
            if whole && is_over && recovery.is_chosen(chain) {
                let takes = chain.until.saturating_sub(chain.last);
                let (name, wielded) = (last_move(chain), combo.wielded);
                let exact = (chain.animation, name, wielded);
                exactly.entry(exact).or_default().push(takes);
                named.entry((name, wielded)).or_default().push(takes);
            }
        }
        // They often wait longer, so it is what only a tenth of the times took less than.
        let soonest = |mut takes: Vec<Ticks>| {
            takes.sort_unstable();
            let place = match takes.len() {
                few @ 0..ENOUGH => few / 2,
                many => many / 10,
            };
            takes[place]
        };
        exactly.retain(|_, takes| takes.len() >= ENOUGH);
        let exactly = exactly.into_iter();
        recovery.exactly = exactly.map(|(key, takes)| (key, soonest(takes))).collect();
        let named = named.into_iter();
        recovery.named = named.map(|(key, takes)| (key, soonest(takes))).collect();
        recovery
    }

    /// Whether the player ended the attacks with something that is allowed.
    fn is_chosen(&self, chain: &Chain) -> bool {
        match chain.end {
            End::Dodge(way) => !self.rules.iter().any(|rule| rule.forbids(way, None)),
            End::Free => true,
            End::Cut => false,
        }
    }

    /// From when the player is free, and whether that is known.
    fn free(&self, combo: &Combo) -> (Ticks, bool) {
        let chain = &combo.chain;
        let (name, wielded) = (last_move(chain), combo.wielded);
        let exactly = self.exactly.get(&(chain.animation, name, wielded));
        let takes = exactly.or_else(|| self.named.get(&(name, wielded)));
        match takes.map(|takes| chain.last + takes) {
            Some(free) if self.is_chosen(chain) => (free.min(chain.until), true),
            Some(free) => (free, true),
            // They did nothing else before the fight was over.
            None if chain.until == Ticks::MAX => {
                let hit = combo.hit.map_or(0, |hit| hit.last);
                (hit.max(chain.last), true)
            }
            None => (chain.until, self.is_chosen(chain)),
        }
    }
}

fn last_move(chain: &Chain) -> &'static str {
    chain.moves.last().copied().unwrap_or_default()
}

/// An attack of a boss that can hit.
pub(super) struct Came {
    pub thing: u32,
    pub at: Ticks,
    /// The place of its use, and its own in there.
    pub place: usize,
    pub nth: usize,
    /// What it is told by, see [`Single::number`].
    pub number: i32,
    /// The NPC parameter that it is listed under, and where. `None` when it doesn't count.
    pub listed: Option<(u32, During)>,
}

/// An attack that the player answered.
pub(super) struct Answered {
    /// The NPC parameter and the [number](Single::number) that it is listed under, and where.
    pub param: u32,
    pub number: i32,
    pub during: During,
    /// `None` when that isn't in question.
    pub reply: Option<Reply>,
}

/// The replies in a fight. `came` are the attacks by time, and `counts` says which rows of
/// attacks of the player are in question. `forms` are those of the bosses, by the NPC
/// parameter.
pub(super) fn replies(
    (fight, forms): (&Fought, &HashMap<u32, Arc<Form>>),
    came: &[Came],
    recovery: &Recovery,
    bad: &Bad,
    counts: impl Fn(&Combo) -> bool,
) -> Vec<Answered> {
    let story = &fight.entry.story;
    let mut found = Vec::new();
    for combo in story.combos() {
        let chain = &combo.chain;
        let before = &came[..came.partition_point(|one| one.at <= chain.at)];
        // A miss was meant for whoever attacked last.
        let thing = combo.hit.map(|hit| hit.thing);
        let Some(thing) = thing.or(before.last().map(|one| one.thing)) else {
            continue;
        };
        let Some(during) = before.iter().rfind(|one| one.thing == thing) else {
            continue;
        };
        let Some((param, place)) = during.listed else {
            continue;
        };
        let since = story.uses[during.place..].iter();
        let since = since.take_while(|one| one.at <= chain.at);
        let since: Vec<&Use> = since.filter(|one| one.thing == thing).collect();
        // Whatever is done to a staggered boss doesn't answer an attack.
        let is_open = |one: &&Use| one.next == Next::Attack || chain.at < one.until;
        let is_soon = |last: &&Use| {
            let mut played = last.animations.iter().rev();
            let played = played.find(|one| one.at <= chain.at);
            let left = |one: &Played| ((one.length - one.from).max(0.) * SECOND) as Ticks;
            played.is_some_and(|one| chain.at <= one.at + left(one) + LATER)
        };
        if !since.iter().all(is_open) || !since.last().is_some_and(is_soon) {
            continue;
        }
        let mut answered = Answered {
            param,
            number: during.number,
            during: place,
            reply: None,
        };
        if !counts(&combo) {
            found.push(answered);
            continue;
        }
        let (free, free_is_known) = recovery.free(&combo);
        let caught = Bad::any(&bad.hit, chain.at, free + 1);
        let later = Later::new(fight, came, during);
        let shot = Shot::before(fight, before, thing);
        let landed = shot
            .iter()
            .filter(|shot| (chain.at..=free).contains(&shot.at));
        let (next, threat) = later.threat(fight, &shot, (chain.at, free));
        answered.reply = Some(Reply {
            during: place,
            thing,
            at: chain.at,
            free,
            free_is_known,
            hits: combo.hit.map_or(0, |hit| hit.hits),
            damage: combo.hit.map_or(0, |hit| hit.damage),
            stance: combo.hit.map_or(0., |hit| hit.stance),
            caught,
            spoiled: Bad::any(&bad.hit, during.at, chain.at)
                || Bad::any(&bad.forbidden, during.at, chain.last + 1),
            next,
            threat: threat.filter(|_| free_is_known),
            shots: Shots {
                came: landed.clone().count(),
                hits: landed.filter(|shot| shot.threat.hit.is_some()).count(),
            },
            decided: later.decided(free),
            what: later.what(fight, forms.get(&param).map(Arc::as_ref), free),
            phase: {
                let next = later.next().map_or(free, |next| next.at.min(free + LATER));
                fight.entry.phase(next)
            },
            moves: Move {
                names: combo.chain.moves,
                wielded: combo.wielded,
            },
        });
        found.push(answered);
    }
    found
}

/// What a boss did after an attack that the player punished. The other swings of that one
/// don't count, as they are what the player did about it.
struct Later<'a> {
    during: &'a Came,
    /// Those that got to a hit, until something stopped the boss.
    attacks: Vec<&'a Came>,
    /// What it did when something stopped it before any of them.
    broken: Option<&'a Use>,
}

/// Everything in an attack that could hit the player.
fn threats<'a>(fight: &'a Fought, one: &Came) -> impl Iterator<Item = &'a attacks::Threat> {
    let nth = one.nth;
    let threats = fight.tried[one.place].threats.iter();
    threats.filter(move |threat| threat.attack == nth)
}

/// Something that a boss shot and that got to where the player was.
struct Shot<'a> {
    at: Ticks,
    threat: &'a attacks::Threat,
}

impl<'a> Shot<'a> {
    /// What `thing` shot with the attacks that `came`.
    fn before(fight: &'a Fought, came: &[Came], thing: u32) -> Vec<Self> {
        let came = came.iter().filter(|one| one.thing == thing);
        let shots = came.flat_map(|one| threats(fight, one));
        let shots = shots.filter(|threat| is_shot(threat) && threat.could_hit());
        let shots = shots.map(|threat| Self {
            at: threat.when(),
            threat,
        });
        shots.collect()
    }
}

impl<'a> Later<'a> {
    fn new(fight: &'a Fought, came: &'a [Came], during: &'a Came) -> Self {
        let uses = fight.entry.story.uses.iter().enumerate();
        let mut uses = uses.skip(during.place);
        let broken = uses.find(|(_, one)| one.thing == during.thing && one.next != Next::Attack);
        // It often begins one that it never gets to hit with.
        let swings =
            |one: &&Came| one.thing == during.thing && threats(fight, one).next().is_some();
        let attacks = came.iter().filter(|one| one.at > during.at).filter(swings);
        let is_before = |one: &&Came| broken.is_none_or(|(place, _)| one.place <= place);
        let attacks: Vec<&Came> = attacks.take_while(is_before).collect();
        Self {
            during,
            broken: broken.map(|(_, one)| one).filter(|_| attacks.is_empty()),
            attacks,
        }
    }

    fn next(&self) -> Option<&'a Came> {
        self.attacks.first().copied()
    }

    /// While the boss could decide on its next attack, when the player was free at `free`.
    fn decided(&self, free: Ticks) -> Range<Ticks> {
        let latest = free + LATER;
        let over = match (self.next(), self.broken) {
            (Some(next), _) => next.at + 1,
            (None, Some(broken)) => broken.until,
            (None, None) => latest,
        };
        self.during.at + 1..over.min(latest)
    }

    /// What it decided on then. A boss can drop the act that it picked and react to the player
    /// with an attack of its own, which leaves nothing that tells what it was.
    fn what(&self, fight: &Fought, form: Option<&Form>, free: Ticks) -> Option<What> {
        let next = self.next().filter(|next| next.at < free + LATER)?;
        if next.place == self.during.place {
            return attack(next.number).map(What::Attack);
        }
        let used = &fight.entry.story.uses[next.place];
        let is_picked = form.is_none_or(|form| form.is_picked(used));
        used.act().filter(|_| is_picked).map(What::Act)
    }

    /// What came first after a punish from `at` until `free`. `shots` are from before it.
    fn threat(
        &self,
        fight: &Fought,
        shots: &[Shot],
        (at, free): (Ticks, Ticks),
    ) -> (After, Option<Threat>) {
        let latest = free + LATER;
        // The next one can leave something behind that goes off only after the one that follows.
        let swings = self.attacks.iter().flat_map(|one| threats(fight, one));
        let swings = swings.map(|threat| match (threat.came, threat.hit) {
            (attacks::Came::Unknown, Some(hit)) => (hit.at, threat),
            _ => (threat.span().0, threat),
        });
        let is_hit = |threat: &attacks::Threat| threat.hit.is_some_and(|hit| hit.at <= free);
        // What misses the player during the punish takes no time from them.
        let shots = shots.iter().filter(|shot| match shot.at <= free {
            true => shot.at >= at && is_hit(shot.threat),
            false => true,
        });
        let shot = shots.min_by_key(|shot| shot.at);
        let shot = shot.map(|shot| (After::Shot, shot.at, shot.threat));
        let other = self.other_boss(fight, at..=free);
        // They were hit by one of these, whatever else came before that.
        let is_struck = other.is_some() || shot.is_some_and(|(_, _, shot)| is_hit(shot));
        let swings = swings.filter(|(_, threat)| is_hit(threat) || !is_struck);
        let swing = swings.min_by_key(|(at, _)| *at).zip(self.next());
        let swing = swing.map(|((at, threat), next)| (After::Attack(next.number), at, threat));
        let spare = |at: Ticks| (at as f64 - free as f64) as f32 / SECOND;
        let all = swing.into_iter().chain(shot);
        let all = all.filter(|(_, at, _)| *at <= latest);
        if let Some(other) = other
            && all.clone().all(|(_, at, _)| other < at)
        {
            let threat = Threat {
                spare: spare(other),
                passed: Passed::Other,
            };
            return (After::OtherBoss, Some(threat));
        }
        let Some((after, at, threat)) = all.min_by_key(|(_, at, _)| *at) else {
            let is_stagger = |one: &&Use| one.next == Next::Stagger && one.until <= latest;
            return match self.broken.filter(is_stagger) {
                Some(_) => (After::Stagger, None),
                None => (After::Nothing, None),
            };
        };
        if threat.came == attacks::Came::Unknown && threat.hit.is_none() {
            return (after, None);
        }
        let near = threat.passing.map(|passing| (passing.near, passing.side));
        let passed = match near {
            _ if threat.hit.is_some() => Passed::Other,
            Some((Near::Missed(_), side)) => Passed::Missed(Some(side)),
            None if !threat.could_hit() => Passed::Missed(None),
            _ => Passed::Other,
        };
        let spare = spare(at);
        (after, Some(Threat { spare, passed }))
    }

    /// When another boss hit the player first.
    fn other_boss(&self, fight: &Fought, during: RangeInclusive<Ticks>) -> Option<Ticks> {
        let taken = fight.entry.story.taken();
        let mut others = taken.filter(|(at, contact)| {
            let is_other = |who| who != self.during.thing && fight.bosses.contains_key(&who);
            during.contains(at) && contact.attacker.is_some_and(is_other)
        });
        others.next().map(|(at, _)| at)
    }
}

/// Every time that the player did the same after an attack.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub moves: Move,
    /// The places of the replies.
    pub replies: Vec<usize>,
    /// How many of them hit the boss, and in how many the player was hit before they were
    /// free.
    pub landed: usize,
    pub caught: usize,
    /// What it did on average when it landed.
    pub did: Option<Done>,
    pub spare: Option<Spare>,
    pub missed: Option<Missed>,
    /// What came next, the most common first.
    pub next: Vec<Following>,
    /// Those of all replies.
    pub shots: Shots,
}

/// All that came before the player was free never got to where they were. Has the side that
/// they were mostly on, if that is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missed(pub Option<Side>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Done {
    pub damage: f32,
    pub stance: f32,
    /// Damage for each second from its beginning until the player was free. `None` when that
    /// isn't known.
    pub per_second: Option<f32>,
}

/// The seconds that a punish leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spare {
    /// The one in the middle.
    pub usual: f32,
    pub least: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Following {
    pub next: After,
    /// What the boss decided on when that is an attack, unless it did something else then.
    pub what: BTreeSet<What>,
    pub times: usize,
    pub caught: usize,
    pub spare: Option<Spare>,
    pub missed: Option<Missed>,
}

impl Done {
    fn new<'a>(landed: impl Iterator<Item = &'a Reply> + Clone) -> Option<Self> {
        let count = landed.clone().count();
        let damage: f32 = landed.clone().map(|one| one.damage as f32).sum();
        let stance: f32 = landed.clone().map(|one| one.stance).sum();
        let known = landed.filter(|one| one.free_is_known);
        let (dealt, took) = known.fold((0., 0.), |(dealt, took), one| {
            let takes = one.free.saturating_sub(one.at) as f32 / SECOND;
            (dealt + one.damage as f32, took + takes)
        });
        (count > 0).then(|| Self {
            damage: damage / count as f32,
            // An empty sum is -0.
            stance: stance / count as f32 + 0.,
            per_second: (took > 0.).then_some(dealt / took),
        })
    }
}

impl Spare {
    fn new(seconds: impl Iterator<Item = f32>) -> Option<Self> {
        let mut seconds: Vec<f32> = seconds.collect();
        seconds.sort_unstable_by(f32::total_cmp);
        Some(Self {
            usual: *seconds.get(seconds.len() / 2)?,
            least: *seconds.first()?,
        })
    }
}

impl Missed {
    fn new(replies: &[&Reply]) -> Option<Self> {
        let threats = replies.iter().filter_map(|one| one.threat);
        let early = threats.filter(|threat| threat.spare < 0.);
        let early: Vec<Passed> = early.map(|threat| threat.passed).collect();
        let is_missed = early.iter().all(|one| matches!(one, Passed::Missed(_)));
        if early.is_empty() || !is_missed || replies.iter().any(|one| one.caught) {
            return None;
        }
        let mut sides: BTreeMap<Side, usize> = BTreeMap::new();
        for passed in early {
            if let Passed::Missed(Some(side)) = passed {
                *sides.entry(side).or_default() += 1;
            }
        }
        let most = sides.into_iter().max_by_key(|(_, count)| *count);
        Some(Self(most.map(|(side, _)| side)))
    }
}

impl Following {
    fn new(next: After, replies: &[&Reply]) -> Self {
        let is_attack = matches!(next, After::Attack(_));
        let what = replies.iter().filter(|_| is_attack);
        Self {
            next,
            what: what.filter_map(|one| one.what).collect(),
            times: replies.len(),
            caught: replies.iter().filter(|one| one.caught).count(),
            spare: Spare::new(replies.iter().filter_map(|one| Some(one.threat?.spare))),
            missed: Missed::new(replies),
        }
    }
}

/// The rows of those that `counts` has, the most common first.
fn rows(replies: &[Reply], counts: impl Fn(&Reply) -> bool) -> Vec<Row> {
    let mut found: BTreeMap<&Move, Vec<usize>> = BTreeMap::new();
    for (place, reply) in replies.iter().enumerate() {
        if counts(reply) {
            found.entry(&reply.moves).or_default().push(place);
        }
    }
    let rows = found.into_iter().map(|(moves, places)| {
        let all: Vec<&Reply> = places.iter().map(|place| &replies[*place]).collect();
        let all = || all.iter().copied();
        let landed = || all().filter(|one| one.hits > 0);
        let mut next: BTreeMap<After, Vec<&Reply>> = BTreeMap::new();
        for reply in all() {
            next.entry(reply.next).or_default().push(reply);
        }
        let next = next
            .into_iter()
            .map(|(next, all)| Following::new(next, &all));
        let mut next: Vec<Following> = next.collect();
        next.sort_by_key(|one| Reverse(one.times));
        Row {
            moves: moves.clone(),
            landed: landed().count(),
            caught: all().filter(|one| one.caught).count(),
            did: Done::new(landed()),
            spare: Spare::new(all().filter_map(|one| Some(one.threat?.spare))),
            missed: Missed::new(&all().collect::<Vec<_>>()),
            next,
            shots: Shots {
                came: all().map(|one| one.shots.came).sum(),
                hits: all().map(|one| one.shots.hits).sum(),
            },
            replies: places,
        }
    });
    let mut rows: Vec<Row> = rows.collect();
    rows.sort_by_key(|row| Reverse(row.replies.len()));
    rows
}

impl Single {
    /// The attack that a reply began in or after.
    pub fn during(&self, during: During) -> &Try {
        match during {
            During::Try(place) => &self.tries[place],
            During::Broken(place) => &self.broken[place],
        }
    }

    /// Whether a reply tells how well something works that the rules allow.
    pub fn counts(&self, reply: &Reply) -> bool {
        !reply.spoiled && self.during(reply.during).fair.counts()
    }

    /// The rows of the replies that count, the most common first.
    pub fn punishes(&self) -> Vec<Row> {
        rows(&self.replies, |reply| self.counts(reply))
    }

    /// The places of the tries that count and went without any reply.
    pub fn unanswered(&self) -> Vec<usize> {
        let tries = self.tries.iter().enumerate();
        let tries = tries.filter(|(_, one)| one.fair.counts() && !one.answered);
        tries.map(|(place, _)| place).collect()
    }

    /// What the boss could have decided on after the attack for the punishes of a row, the
    /// most likely first, with how likely that was on average. `decided` goes by the IDs of
    /// the fights. Empty when nothing is known or it never decides anything then.
    pub fn chances(&self, row: &Row, decided: &HashMap<i64, Decided>) -> Vec<Likely> {
        let mut found: BTreeMap<(What, usize), f64> = BTreeMap::new();
        let mut times = 0;
        for reply in row.replies.iter().map(|place| &self.replies[*place]) {
            let known = decided.get(&self.during(reply.during).fight);
            let choices = known.and_then(|one| one.between(reply.thing, reply.decided.clone()));
            let choices = choices.unwrap_or_default();
            let mut choices = choices.iter().filter(|one| !one.options.is_empty());
            // It picks another act once it has decided against going on with this one.
            let mut left = 1.;
            let mut is_known = false;
            while left > 0.
                && let Some(choice) = choices.next()
            {
                is_known = true;
                let mut ends = 0.;
                for option in &choice.options {
                    if option.what == What::NoAttack {
                        ends = option.chance;
                        continue;
                    }
                    let same = found.entry((option.what, reply.phase));
                    *same.or_default() += left * option.chance;
                }
                left *= ends;
            }
            times += usize::from(is_known);
        }
        let found = found.into_iter().map(|((what, phase), chance)| Likely {
            what,
            phase,
            chance: chance / times as f64,
        });
        let mut found: Vec<Likely> = found.collect();
        found.sort_by(|a, b| b.chance.total_cmp(&a.chance));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            super::choices::{Chance, Choice},
            single::tests::{ROLL, WALK, attacked, singles, window},
            tests::Does::{self, Away, Hits, Lands, Moves, Pick, Plays},
        },
        *,
    };
    use veyveytool_fights::attacks::Window;

    const CHARGED_R2: i32 = 30_500;
    const R2_ENDS: i32 = 30_505;
    const JUMP: i32 = 202_020;
    const JUMPING_R2: i32 = 33_240;
    const HURT: i32 = 5000;
    const STAGGER: i32 = 8000;

    /// Attack 3000 hits 1 s into it and again after 2.2 s, and 3001 after 1 s. 3002 never
    /// gets that far.
    fn moves() -> Vec<(i32, Vec<Window>)> {
        vec![
            (3000, vec![window(1., 1.2), window(2.2, 2.4)]),
            (3001, vec![window(1., 1.2)]),
            (3002, vec![window(3., 3.2)]),
        ]
    }

    /// A charged R2 that hits half a second later, and what the player did when it was over.
    fn charged_r2(at: Ticks, until: Ticks, then: i32) -> Vec<(Ticks, Does)> {
        vec![
            (at, Moves(CHARGED_R2)),
            (at + 5, Lands(1, 300)),
            (until, Moves(then)),
        ]
    }

    /// Attack 3001 of another act.
    fn next(at: Ticks) -> [(Ticks, Does); 2] {
        [(at, Pick(1, 8)), (at, Plays(1, 3001))]
    }

    /// Left behind at `from` seconds, going off `waits` seconds later as far as 3 m away.
    fn erupts(from: f32, waits: f32) -> Window {
        let mut reach = vec![0.; (waits * attacks::REACH_RATE) as usize];
        reach.extend([3.; 6]);
        Window {
            is_melee: false,
            reach,
            ..window(from, from + 0.1)
        }
    }

    fn of(all: &[Single], number: i32) -> &Single {
        all.iter().find(|one| one.number == number).unwrap()
    }

    fn tenths(seconds: f32) -> i32 {
        (seconds * 10.).round() as i32
    }

    fn spare(row: &Row) -> Option<(i32, i32)> {
        let spare = row.spare?;
        Some((tenths(spare.usual), tenths(spare.least)))
    }

    #[test]
    fn a_punish_leaves_the_time_until_the_next_attack() {
        // It takes them 1 s, so they are free 3.5 s into the fight. The attack that it began in
        // can hit once more before that.
        let fights = [
            attacked(&[&charged_r2(25, 35, ROLL)[..], &next(60)].concat()),
            attacked(&[&charged_r2(25, 35, ROLL)[..], &next(35)].concat()),
            // They could have done something else long before.
            attacked(&[&charged_r2(25, 48, WALK)[..], &next(55)].concat()),
            // It winds up during the punish and hits too early.
            attacked(&[&charged_r2(25, 35, ROLL)[..], &next(27)].concat()),
            // Nothing for a while.
            attacked(&[&charged_r2(25, 35, ROLL)[..], &next(80)].concat()),
        ];
        let singles = singles(&fights, &moves(), &[]);
        let rows = of(&singles.attacks, 3000).punishes();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].moves.name(), "Charged R2");
        assert_eq!(spare(&rows[0]), Some((30, 2)));
        let next = rows[0].next.iter().map(|one| (one.next, one.times));
        let next: Vec<_> = next.collect();
        assert_eq!(next, [(After::Attack(3001), 4), (After::Nothing, 1)]);
    }

    #[test]
    fn a_forbidden_way_out_of_a_punish_does_not_count() {
        let mut moves = moves();
        moves[0].1.pop();
        // Rolls end it after half a second, anything else after a second.
        let rolls = attacked(&[&charged_r2(25, 30, ROLL)[..], &next(60)].concat());
        let walks = attacked(&[&charged_r2(25, 35, WALK)[..], &next(60)].concat());
        let fights = [rolls.clone(), rolls.clone(), rolls, walks];
        let spare = |rules: &[Rule]| {
            let singles = singles(&fights, &moves, rules);
            spare(&of(&singles.attacks, 3000).punishes()[0])
        };
        assert_eq!(spare(&[]), Some((40, 40)));
        assert_eq!(spare(&[Rule::NoRoll]), Some((35, 35)));
    }

    #[test]
    fn a_forbidden_way_out_does_not_tell_how_long_a_punish_takes() {
        let mut moves = moves();
        moves[0].1.pop();
        let fight = attacked(&[&charged_r2(25, 30, ROLL)[..], &next(60)].concat());
        let singles = singles(&[fight], &moves, &[Rule::NoRoll]);
        let row = &of(&singles.attacks, 3000).punishes()[0];
        assert_eq!(spare(row), None);
        let done = row.did.unwrap();
        assert_eq!((done.damage, done.per_second), (300., None));
    }

    #[test]
    fn attacks_with_the_same_name_can_take_differently_long() {
        const R1: i32 = 30_000;
        const SECOND_R1: i32 = 30_010;
        // The first one is over after half a second, the second one after a whole one.
        let once = [(25, Moves(R1)), (27, Lands(1, 100)), (30, Moves(WALK))];
        let twice = [
            (25, Moves(R1)),
            (27, Lands(1, 100)),
            (30, Moves(SECOND_R1)),
            (32, Lands(1, 100)),
            (40, Moves(WALK)),
        ];
        let spare_after = |punishes: [&[(Ticks, Does)]; 2]| {
            let fights = punishes.map(|one| attacked(&[one, &next(60)].concat()));
            let fights = fights.map(|fight| vec![fight; 4]).concat();
            let singles = singles(&fights, &moves(), &[]);
            let rows = of(&singles.attacks, 3000).punishes();
            let rows = rows.iter().map(|row| (row.moves.name(), spare(row)));
            rows.collect::<BTreeMap<_, _>>()
        };
        let expected = |all: [(&str, i32); 2]| {
            let all = all.map(|(name, spare)| (name.to_owned(), Some((spare, spare))));
            BTreeMap::from(all)
        };
        let spare = spare_after([&once, &twice]);
        assert_eq!(spare, expected([("R1", 40), ("R1 × 2", 30)]));
        // Both begin with the same animation, and the end of the first is one of its own.
        let released = [
            (25, Moves(CHARGED_R2)),
            (26, Moves(R2_ENDS)),
            (28, Lands(1, 200)),
            (30, Moves(WALK)),
        ];
        let spare = spare_after([&released, &charged_r2(25, 35, WALK)]);
        assert_eq!(spare, expected([("R2", 40), ("Charged R2", 35)]));
    }

    #[test]
    fn a_punish_that_ends_the_fight_ends_with_its_last_hit() {
        let fight = vec![
            (10, Pick(1, 7)),
            (10, Plays(1, 3000)),
            (25, Moves(CHARGED_R2)),
            (30, Lands(1, 300)),
        ];
        let singles = singles(&[fight], &moves(), &[]);
        let single = of(&singles.attacks, 3000);
        let done = single.punishes()[0].did.unwrap();
        // 300 in half a second.
        assert_eq!(done.per_second, Some(600.));
    }

    #[test]
    fn a_hit_counts_for_one_punish_only() {
        // What the first one shot lands in the moment that the second one begins.
        let fight = [
            (25, Moves(CHARGED_R2)),
            (30, Moves(WALK)),
            (35, Lands(1, 300)),
            (35, Moves(CHARGED_R2)),
            (45, Moves(WALK)),
        ];
        let singles = singles(&[attacked(&fight)], &moves(), &[]);
        let replies = of(&singles.attacks, 3000).replies.iter();
        let replies: Vec<_> = replies.map(|one| (one.hits, one.damage)).collect();
        assert_eq!(replies, [(1, 300), (0, 0)]);
    }

    #[test]
    fn a_hit_before_the_player_is_free_catches_them() {
        let caught = |hit| {
            let hurt = [
                (hit, Hits(1, 900)),
                (hit, Moves(HURT)),
                (hit + 9, Moves(WALK)),
            ];
            let punish = [&charged_r2(25, 35, WALK)[..2], &hurt, &next(60)].concat();
            // From these it is known how long it takes them.
            let whole = attacked(&charged_r2(25, 35, WALK));
            let fights = [whole.clone(), whole, attacked(&punish)];
            let singles = singles(&fights, &moves(), &[]);
            let row = &of(&singles.attacks, 3000).punishes()[0];
            (row.replies.len(), row.landed, row.caught)
        };
        assert_eq!(caught(33), (3, 3, 1));
        assert_eq!(caught(38), (3, 3, 0));
    }

    #[test]
    fn a_punish_belongs_to_what_the_boss_did_then() {
        // It goes on with something else before 3002 can hit.
        let mut fight = vec![
            (80, Pick(1, 7)),
            (80, Plays(1, 3002)),
            (100, Plays(1, 3001)),
        ];
        fight.extend(charged_r2(95, 105, WALK));
        // More than 5 s after everything.
        fight.extend(charged_r2(200, 210, WALK));
        fight.push((120, Plays(1, 0)));
        let singles = singles(&[attacked(&fight)], &moves(), &[]);
        let all = singles.attacks.iter();
        let all: Vec<_> = all
            .map(|one| {
                (
                    one.number,
                    one.tries.len(),
                    one.punishes().len(),
                    one.unanswered().len(),
                )
            })
            .collect();
        assert_eq!(all, [(3000, 1, 0, 1), (3001, 1, 0, 1), (3002, 0, 1, 0)]);
        let row = &of(&singles.attacks, 3002).punishes()[0];
        assert_eq!(row.next[0].next, After::Attack(3001));
        assert_eq!(spare(row), Some((5, 5)));
    }

    #[test]
    fn a_staggered_boss_is_not_punished_again() {
        let mut fight = charged_r2(25, 35, WALK);
        fight.push((30, Plays(1, STAGGER)));
        fight.extend(charged_r2(40, 50, WALK));
        fight.extend(next(60));
        let singles = singles(&[attacked(&fight)], &moves(), &[]);
        let rows = of(&singles.attacks, 3000).punishes();
        let next: Vec<_> = rows[0]
            .next
            .iter()
            .map(|one| (one.next, one.times))
            .collect();
        assert_eq!(next, [(After::Stagger, 1)]);
    }

    #[test]
    fn only_punishes_without_a_mistake_before_them_count() {
        let hit = [(21, Hits(1, 900)), (21, Moves(HURT)), (24, Moves(WALK))];
        let fights = [
            attacked(&charged_r2(25, 35, WALK)),
            attacked(&[&hit[..], &charged_r2(25, 35, WALK)].concat()),
            attacked(&[&[(22, Moves(ROLL))], &charged_r2(25, 35, WALK)[..]].concat()),
            attacked(&[]),
            // The punish itself is forbidden, or how it goes on.
            attacked(&[
                (35, Moves(JUMP)),
                (37, Moves(JUMPING_R2)),
                (45, Moves(WALK)),
            ]),
            attacked(&[&charged_r2(35, 45, JUMPING_R2)[..], &[(55, Moves(WALK))]].concat()),
            // A forbidden way out of it doesn't change what it did.
            attacked(&charged_r2(25, 35, ROLL)),
        ];
        let singles = singles(&fights, &moves(), &[Rule::NoRoll, Rule::NoJump]);
        let single = of(&singles.attacks, 3000);
        assert_eq!(single.replies.len(), 6);
        let punishes = single.punishes();
        assert_eq!(punishes.len(), 1);
        assert_eq!(punishes[0].replies, [0, 5]);
        assert_eq!(single.unanswered(), [3]);
    }

    #[test]
    fn what_was_shot_before_can_still_come() {
        let mut moves = moves();
        moves[0].1[1].is_melee = false;
        let fight = [
            &charged_r2(25, 35, WALK)[..],
            &[(39, Hits(1, 900))],
            &next(50),
        ]
        .concat();
        let singles = singles(&[attacked(&fight)], &moves, &[]);
        let row = &of(&singles.attacks, 3000).punishes()[0];
        assert_eq!(row.next[0].next, After::Shot);
        assert_eq!(spare(row), Some((4, 4)));
    }

    #[test]
    fn a_shot_only_matters_during_a_punish_when_it_hits() {
        let after = |with: &[(Ticks, Does)]| {
            let mut moves = moves();
            // It erupts 2.2 s after the attack began, which is before they are free.
            moves[0].1 = vec![window(0.5, 0.6), erupts(1., 1.2)];
            // Every hit is one of the other attack.
            moves[1].1 = vec![Window {
                attacks: vec![2],
                ..window(0.5, 0.7)
            }];
            let fight = [&charged_r2(25, 35, WALK)[..], &[(0, Away(1, 200))], with].concat();
            let singles = singles(&[attacked(&fight)], &moves, &[]);
            let row = &of(&singles.attacks, 3000).punishes()[0];
            let Shots { came, hits } = row.shots;
            (row.next[0].next, spare(row), (came, hits))
        };
        let attack = After::Attack(3001);
        assert_eq!(after(&next(50)), (attack, Some((20, 20)), (1, 0)));
        let hit = [(33, Hits(1, 900))];
        let both = [&hit[..], &next(50)].concat();
        assert_eq!(after(&both), (After::Shot, Some((-2, -2)), (1, 1)));
        // The next attack got to them before the shot, but didn't hit.
        let early = [(26, Pick(1, 8)), (26, Plays(1, 3001)), (33, Hits(1, 900))];
        assert_eq!(after(&early), (After::Shot, Some((-2, -2)), (1, 1)));
    }

    #[test]
    fn another_boss_only_matters_during_a_punish_when_it_hits() {
        let after = |with: &[(Ticks, Does)]| {
            let mut moves = moves();
            // The attack is over before the punish.
            moves[0].1.pop();
            moves[1].1 = vec![window(0.1, 0.2)];
            moves[2].1 = vec![window(0.2, 0.4)];
            let fight = [&charged_r2(25, 35, WALK)[..], with].concat();
            let singles = singles(&[attacked(&fight)], &moves, &[]);
            let row = &of(&singles.attacks, 3000).punishes()[0];
            (row.next[0].next, spare(row), row.caught)
        };
        let attack = After::Attack(3001);
        // An attack of its own, and a hit once they are free.
        for with in [
            &[(26, Pick(2, 8)), (26, Plays(2, 3001))][..],
            &[(45, Hits(2, 900))],
        ] {
            let both = [with, &next(50)].concat();
            assert_eq!(after(&both), (attack, Some((16, 16)), 0));
        }
        let hit = [(33, Hits(2, 900))];
        let both = [&hit[..], &next(50)].concat();
        assert_eq!(after(&both), (After::OtherBoss, Some((-2, -2)), 1));
        // Two attacks got to them before that. The first one never hits, and the second one
        // only in the last case.
        let early = [&hit[..], &next(26), &[(29, Plays(1, 3002))]].concat();
        assert_eq!(after(&early), (After::OtherBoss, Some((-2, -2)), 1));
        let first = [&[(32, Hits(1, 900))][..], &early].concat();
        assert_eq!(after(&first), (attack, Some((-4, -4)), 1));
    }

    #[test]
    fn the_first_danger_can_come_from_a_later_attack() {
        let mut moves = moves();
        // It leaves something behind that goes off after 3 s.
        moves[1].1 = vec![erupts(0.2, 2.8)];
        moves[2].1 = vec![window(0.5, 0.7)];
        let fight = [
            &charged_r2(25, 35, WALK)[..],
            &[(0, Away(1, 200)), (50, Plays(1, 3002))],
            &next(40),
        ]
        .concat();
        let singles = singles(&[attacked(&fight)], &moves, &[]);
        let row = &of(&singles.attacks, 3000).punishes()[0];
        assert_eq!(row.next[0].next, After::Attack(3001));
        assert_eq!(spare(row), Some((20, 20)));
    }

    #[test]
    fn nobody_knows_the_time_until_an_attack_without_hit_windows() {
        let spare_with = |with: &[(Ticks, Does)]| {
            let next = [(50, Pick(1, 8)), (50, Plays(1, 3009))];
            let fight = [&charged_r2(25, 35, WALK)[..], &next, with].concat();
            let singles = singles(&[attacked(&fight)], &moves(), &[]);
            let row = &of(&singles.attacks, 3000).punishes()[0];
            assert_eq!(row.next[0].next, After::Attack(3009));
            spare(row)
        };
        assert_eq!(spare_with(&[]), None);
        assert_eq!(spare_with(&[(57, Hits(1, 900))]), Some((22, 22)));
    }

    #[test]
    fn an_attack_that_came_too_early_can_have_missed() {
        let missed = |away, hits: bool| {
            let mut moves = moves();
            moves[1].1[0] = Window {
                reach: vec![3.; 3],
                ..window(0.8, 1.2)
            };
            let mut fight = [&charged_r2(25, 35, WALK)[..], &next(24)].concat();
            // The attack begins during the punish.
            fight[3].0 = 26;
            fight[4].0 = 26;
            fight.push((0, Away(1, away)));
            // It hits them once they are free.
            if hits {
                fight.push((37, Hits(1, 900)));
            }
            let singles = singles(&[attacked(&fight)], &moves, &[]);
            let row = &of(&singles.attacks, 3000).punishes()[0];
            assert_eq!(row.next[0].next, After::Attack(3001));
            row.next[0].missed
        };
        assert_eq!(missed(900, false), Some(Missed(None)));
        assert_eq!(missed(200, false), None, "nobody knows why it didn't hit");
        assert_eq!(missed(200, true), None);
    }

    #[test]
    fn an_attack_instead_of_the_picked_act_was_not_decided_on() {
        // Act 7 can begin with 3001, but not with 3009, and act 8 isn't known to attack.
        let what = |act, attack| {
            let next = [(60, Pick(1, act)), (60, Plays(1, attack))];
            let fight = [&charged_r2(25, 35, WALK)[..], &next].concat();
            let singles = singles(&[attacked(&fight)], &moves(), &[]);
            let next = &of(&singles.attacks, 3000).punishes()[0].next[0];
            assert_eq!(next.next, After::Attack(attack));
            next.what.clone()
        };
        assert_eq!(what(7, 3001), BTreeSet::from([What::Act(7)]));
        assert_eq!(what(7, 3009), BTreeSet::new());
        assert_eq!(what(8, 3001), BTreeSet::new());
    }

    #[test]
    fn chances_are_those_of_the_next_attack() {
        let fights = [
            attacked(&[&charged_r2(25, 35, WALK)[..], &next(60)].concat()),
            attacked(&[&charged_r2(25, 35, WALK)[..], &next(60)].concat()),
            attacked(&[&charged_r2(25, 35, WALK)[..], &next(60)].concat()),
        ];
        let singles = singles(&fights, &moves(), &[]);
        let single = of(&singles.attacks, 3000);
        let choice = |at: Ticks, options: &[(What, f64)]| Choice {
            thing: 1,
            at: at * 1_000_000,
            options: options
                .iter()
                .map(|&(what, chance)| Chance {
                    what,
                    chance,
                    walks: false,
                })
                .collect(),
        };
        let first = |chance| [(What::Act(8), chance), (What::Act(9), 1. - chance)];
        let decided = [
            // Whether to go on with this act, and then which one is next.
            Decided::by(
                1,
                vec![
                    choice(10, &[(What::Act(7), 1.)]),
                    choice(40, &[(What::Attack(3003), 0.5), (What::NoAttack, 0.5)]),
                    choice(60, &first(0.5)),
                    choice(75, &[(What::Act(1), 1.)]),
                ],
            ),
            Decided::by(1, vec![choice(60, &first(0.875))]),
            // Unknown.
            Decided::by(2, vec![]),
        ];
        let fights = single.tries.iter().map(|one| one.fight);
        let decided = fights.zip(decided).collect();
        let chances = single.chances(&single.punishes()[0], &decided);
        let chances: Vec<_> = chances.iter().map(|one| (one.what, one.chance)).collect();
        assert_eq!(
            chances,
            [
                (What::Act(8), 0.5625),
                (What::Attack(3003), 0.25),
                (What::Act(9), 0.1875)
            ]
        );
    }
}
