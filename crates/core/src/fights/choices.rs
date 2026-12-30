//! What bosses decided on in recorded fights, and what else they could have.
use super::book::Story;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ops::Range,
};
use veyveytool_fight::{Clocks, Fight, Outcome, PLAYER_RADIUS, Situation, Step};
use veyveytool_fights::{
    Ticks,
    contact::PLAYER,
    record::{Event, Timed, Value},
    uses::{Pick, Use, attack},
};
use veyveytool_games::eldenring::fight::{Kept, kept};

const SECOND: f64 = 1e7;

/// From this chance on, a boss couldn't have done anything else.
const CERTAIN: f64 = 0.99;

/// What decides what a boss does next, from the game's files.
pub struct Mind {
    pub script: Fight,
    /// How far its body reaches around its middle, in metres.
    pub radius: Option<f32>,
    /// The special effects that it has from the start.
    pub effects: BTreeSet<i64>,
    /// The numbers of the attacks that only link others.
    pub links: BTreeSet<i32>,
}

/// Something that a boss can decide on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum What {
    Act(u8),
    /// Another attack in the same act, by its number.
    Attack(i32),
    /// No other attack in the same act.
    NoAttack,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chance {
    pub what: What,
    /// From 0 to 1.
    pub chance: f64,
    /// Whether the boss walks up to the player before it attacks.
    pub walks: bool,
}

/// A moment at which a boss could have gone on in more than one way.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub thing: u32,
    /// When it began to do what it decided on. A boss can decide while it is staggered or
    /// still attacks.
    pub at: Ticks,
    /// The most likely first. Empty when the script doesn't have what the boss did.
    pub options: Vec<Chance>,
}

/// Everything that the bosses of a fight decided.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Decided {
    /// Who has a script that could be read.
    known: HashSet<u32>,
    /// By time.
    choices: Vec<Choice>,
}

impl Decided {
    /// `events` are all that were recorded, and `minds` go by the NPC parameters.
    pub fn new<'a>(
        story: &Story,
        events: &[Timed],
        mut mind: impl FnMut(u32) -> Option<&'a Mind>,
    ) -> Self {
        let bosses: BTreeMap<u32, u32> = story.bosses().collect();
        let mut decided = Self::default();
        for (thing, param) in bosses {
            if let Some(mind) = mind(param) {
                decided.known.insert(thing);
                decided.choices.extend(mind.choices(story, events, thing));
            }
        }
        decided.choices.sort_by_key(|choice| choice.at);
        decided
    }

    #[cfg(test)]
    pub fn by(thing: u32, choices: Vec<Choice>) -> Self {
        Self {
            known: [thing].into(),
            choices,
        }
    }

    /// What a boss decided from one moment until another. `None` when that isn't known.
    pub fn between(&self, thing: u32, during: Range<Ticks>) -> Option<Vec<&Choice>> {
        self.known.contains(&thing).then(|| {
            let later = self
                .choices
                .partition_point(|choice| choice.at < during.start);
            let choices = self.choices[later..].iter();
            let choices = choices.take_while(|choice| choice.at < during.end);
            choices.filter(|choice| choice.thing == thing).collect()
        })
    }
}

/// What a script can ask about, as it was in the fight.
struct Now<'a> {
    mind: &'a Mind,
    thing: u32,
    hp: [i64; 2],
    /// `None` until an effect was seen.
    effects: Option<BTreeSet<i64>>,
    player_effects: BTreeSet<i64>,
    /// When each attack last began, by its animation and by its number.
    began: BTreeMap<i64, Ticks>,
    /// When each of the script's timers runs out.
    timers: BTreeMap<i64, Ticks>,
    kept: Kept,
    /// Where the player was when the boss last picked an act, in radians.
    angle: f32,
}

impl<'a> Now<'a> {
    fn new(mind: &'a Mind, thing: u32) -> Self {
        Self {
            mind,
            thing,
            hp: [1; 2],
            effects: None,
            player_effects: BTreeSet::new(),
            began: BTreeMap::new(),
            timers: BTreeMap::new(),
            kept: Kept::default(),
            angle: 0.,
        }
    }

    fn see(&mut self, timed: &Timed) {
        match timed.event {
            Event::Animation { thing, id, .. } if thing == self.thing => {
                if let Some(number) = attack(id) {
                    self.began.insert(id.into(), timed.at);
                    self.began.insert(number.into(), timed.at);
                }
            }
            Event::Changed {
                thing,
                value,
                detail,
                now,
            } => match value {
                Value::Hp if thing == self.thing => self.hp[0] = now,
                Value::MaxHp if thing == self.thing => self.hp[1] = now,
                Value::Effect => {
                    let effects = match thing {
                        PLAYER => &mut self.player_effects,
                        _ if thing == self.thing => self.effects.get_or_insert_default(),
                        _ => return,
                    };
                    match now {
                        0 => effects.remove(&detail),
                        _ => effects.insert(detail),
                    };
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// How things are, with the player `away` from the middle of the boss, in metres.
    fn situation(&self, at: Ticks, away: f32) -> Situation {
        let Self { mind, .. } = self;
        let ago = |then: Ticks| at.saturating_sub(then) as f64 / SECOND;
        let since = self
            .began
            .iter()
            .map(|(attack, then)| (*attack, ago(*then)));
        let timers = self.timers.iter().filter(|(_, ends)| **ends > at);
        let timers = timers.map(|(timer, ends)| (*timer, (ends - at) as f64 / SECOND));
        Situation {
            distance: away - mind.radius.map_or(0., |radius| radius + PLAYER_RADIUS),
            radius: mind.radius,
            angle: self.angle.to_degrees().rem_euclid(360.),
            hp: self.hp[0] as f32 / self.hp[1].max(1) as f32,
            numbers: self.kept.numbers.clone(),
            named: self.kept.named.clone(),
            clocks: Some(Clocks {
                since: since.collect(),
                timers: timers.collect(),
            }),
            effects: self.effects.as_ref().unwrap_or(&mind.effects).clone(),
            player_effects: Some(self.player_effects.clone()),
            ..Situation::default()
        }
    }

    /// Notes what the boss's AI remembers once it picked an act.
    fn pick(&mut self, at: Ticks, act: u8, memory: &[u8], situation: &Situation) {
        let timers = self.mind.script.timers(act.into(), situation).into_iter();
        let timers = timers.map(|(timer, lasts)| (timer, at + (lasts.max(0.) * SECOND) as Ticks));
        self.timers.extend(timers);
        self.kept = kept(memory);
    }
}

impl Mind {
    fn choices(&self, story: &Story, events: &[Timed], thing: u32) -> Vec<Choice> {
        let played: Vec<(Ticks, i32)> = events
            .iter()
            .filter_map(|timed| match timed.event {
                Event::Animation {
                    thing: who,
                    id,
                    over: false,
                    ..
                } if who == thing => Some((timed.at, id)),
                _ => None,
            })
            .collect();
        let uses: Vec<&Use> = story.uses.iter().filter(|one| one.thing == thing).collect();
        let mut now = Now::new(self, thing);
        let mut choices = Vec::new();
        for group in events.chunk_by(|a, b| a.at == b.at) {
            group.iter().for_each(|timed| now.see(timed));
            for Timed { at, event } in group {
                match event {
                    Event::Act {
                        thing: who,
                        act,
                        distance,
                        angle,
                        memory,
                    } if *who == thing => {
                        now.angle = *angle;
                        let situation = now.situation(*at, *distance);
                        // Picks that nothing came of were replaced by the next one.
                        let is_it = |pick: &Pick| (pick.at, pick.act) == (*at, *act);
                        let mut used = uses.iter().filter(|one| !story.is_forced(one));
                        let used = used.find_map(|one| Some((*one, one.pick.filter(is_it)?)));
                        if let Some(used) = used {
                            choices.extend(self.picked(used, &played, &situation));
                        }
                        now.pick(*at, *act, memory, &situation);
                    }
                    Event::Changed {
                        thing: who,
                        value: Value::Effect,
                        detail,
                        now: 1..,
                    } if *who == thing => {
                        let used = uses.iter().find(|one| (one.at..one.until).contains(at));
                        let picked = |used: &&Use| used.pick.map(|pick| pick.distance);
                        if let Some(used) = used
                            && let Some(away) =
                                story.distances.at(thing, *at).or_else(|| picked(used))
                        {
                            let situation = now.situation(*at, away);
                            choices.extend(self.followed(used, *at, *detail, &played, &situation));
                        }
                    }
                    _ => {}
                }
            }
        }
        choices
    }

    /// What it could have picked instead of an act, unless that was certain.
    fn picked(
        &self,
        (used, pick): (&Use, Pick),
        played: &[(Ticks, i32)],
        situation: &Situation,
    ) -> Option<Choice> {
        let odds = self.script.odds(situation).acts.into_iter();
        let options = odds.filter_map(|one| {
            let plans = self.script.plan(one.act, situation);
            let walks = plans.iter().filter(|plan| walks(plan, situation.distance));
            Some(Chance {
                what: What::Act(u8::try_from(one.act).ok()?),
                chance: one.chance,
                walks: walks.map(|plan| plan.chance).sum::<f64>() > 0.5,
            })
        });
        let mut options: Vec<Chance> = options.collect();
        if !(options.iter()).any(|one| one.what == What::Act(pick.act)) {
            options.clear();
        }
        // While it stands or walks, it can begin at any time.
        let earlier = &played[..played.partition_point(|(at, _)| *at < used.at)];
        let mut at = used.at;
        for (began, animation) in earlier.iter().rev() {
            if at <= pick.at || !is_idle(*animation) {
                break;
            }
            at = (*began).max(pick.at);
        }
        Choice::new(used.thing, at, options)
    }

    /// The number of an attack, unless it only links others.
    fn hits(&self, animation: i32) -> Option<i32> {
        attack(animation).filter(|number| !self.links.contains(number))
    }

    /// The first attack of an outcome that begins with one.
    fn first_attack(&self, outcome: &Outcome) -> Option<i32> {
        let steps = outcome.steps.iter().filter(|step| !step.is_bookkeeping());
        let mut attacks = steps.map_while(|step| match step {
            Step::Attack { anim, .. } => i32::try_from(*anim).ok(),
            _ => None,
        });
        attacks.find_map(|animation| self.hits(animation))
    }

    /// What it could have gone on with within an act once `effect` began.
    fn followed(
        &self,
        used: &Use,
        at: Ticks,
        effect: i64,
        played: &[(Ticks, i32)],
        situation: &Situation,
    ) -> Option<Choice> {
        let mut attacks: BTreeMap<i32, f64> = BTreeMap::new();
        for outcome in self.script.combo(effect, situation) {
            if let Some(animation) = self.first_attack(&outcome) {
                *attacks.entry(animation).or_default() += outcome.chance;
            }
        }
        let next = played.get(played.partition_point(|(began, _)| *began <= at));
        // Whatever it was, it never came.
        if next.is_some_and(|(_, animation)| is_staggered(*animation)) {
            return None;
        }
        let mut later = used.attacks().filter(|one| one.at > at);
        let follows = later.find_map(|one| self.hits(one.id));
        if attacks.is_empty() {
            return None;
        }
        // It ends the act, or waits for another effect.
        let none = 1. - attacks.values().sum::<f64>();
        let can_end = none > 1. - CERTAIN;
        if !can_end && !follows.is_some_and(|number| attacks.contains_key(&number)) {
            return None;
        }
        let options = attacks
            .into_iter()
            .map(|(n, chance)| (What::Attack(n), chance));
        let options = options.chain(can_end.then_some((What::NoAttack, none)));
        let options = options.map(|(what, chance)| Chance {
            what,
            chance,
            walks: false,
        });
        let at = next.map_or(at, |(began, _)| *began);
        Choice::new(used.thing, at, options.collect())
    }
}

impl Choice {
    /// `None` when there was only one thing to do.
    fn new(thing: u32, at: Ticks, mut options: Vec<Chance>) -> Option<Self> {
        options.sort_by(|a, b| b.chance.total_cmp(&a.chance).then(a.what.cmp(&b.what)));
        let is_certain = options.first().is_some_and(|one| one.chance >= CERTAIN);
        (!is_certain).then_some(Self { thing, at, options })
    }
}

/// The first thing that can be seen of what a boss does.
fn begins(outcome: &Outcome) -> Option<&Step> {
    outcome.steps.iter().find(|step| !step.is_bookkeeping())
}

/// Whether the boss walks up to a player who is so far away.
fn walks(outcome: &Outcome, distance: f32) -> bool {
    /// It doesn't take a step for less, in metres.
    const NEAR: f64 = 0.1;
    let Some(Step::Approach { stop, .. }) = begins(outcome) else {
        return false;
    };
    stop.is_some_and(|stop| f64::from(distance) > stop + NEAR)
}

/// The number of an animation without the phase it belongs to.
fn number(animation: i32) -> i32 {
    animation.rem_euclid(1_000_000)
}

fn is_idle(animation: i32) -> bool {
    number(animation) < 3000
}

fn is_staggered(animation: i32) -> bool {
    (8000..10_000).contains(&number(animation))
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_fights::{
        attempt::Mark,
        record::{Kind, Thing, Tool},
    };
    use veyveytool_games::eldenring::casts::Cast;
    use veyveytool_luadec::{Block, Exit, FunctionView, Graph, Stmt};

    const BOSS: u32 = 1;
    const PARAM: u32 = 7;
    const TENTH: Ticks = 1_000_000;

    /// A function of these blocks: their statements and where they lead.
    fn function(name: &str, blocks: &[(&[&str], Exit)]) -> FunctionView {
        let blocks = blocks.iter().enumerate().map(|(id, (stmts, exit))| Block {
            id,
            start: id,
            end: id + 1,
            stmts: (stmts.iter())
                .map(|text| Stmt {
                    text: (*text).to_owned(),
                    attacks: Vec::new(),
                })
                .collect(),
            exit: exit.clone(),
        });
        FunctionView {
            name: name.into(),
            params: Vec::new(),
            line: 0,
            depth: 1,
            graph: Graph {
                blocks: blocks.collect(),
            },
            attacks: Vec::new(),
        }
    }

    /// A boss that picks act 1 three times as often as act 2 within 10 m. Further away it
    /// picks act 3, or as often act 4 in the 3 s after that. After effect 50 in an act, it
    /// attacks again in two of five times, with 20005 as a link before that.
    fn mind() -> Mind {
        let when = |cond: &str, yes, no| Exit::Branch {
            cond: cond.into(),
            yes,
            no,
        };
        let activate = [
            (
                &[
                    "f[1] = REGIST_FUNC(ai, goal, Boss_Act01)",
                    "f[2] = REGIST_FUNC(ai, goal, Boss_Act02)",
                    "f[3] = REGIST_FUNC(ai, goal, Boss_Act03)",
                    "f[4] = REGIST_FUNC(ai, goal, Boss_Act04)",
                ][..],
                when("ai:GetDist(TARGET_ENE_0) <= 10", 1, 2),
            ),
            (&["w[1] = 75", "w[2] = 25"], Exit::Goto(5)),
            (&[], when("ai:IsFinishTimer(1)", 3, 4)),
            (&["w[3] = 100"], Exit::Goto(5)),
            (&["w[3] = 50", "w[4] = 50"], Exit::Goto(5)),
            (
                &["Common_Battle_Activate(ai, goal, w, f, Boss_After, args)"],
                Exit::Return,
            ),
        ];
        let attacks = |animation: &str| {
            format!("goal:AddSubGoal(GOAL_COMMON_AttackTunableSpin, 10, {animation}, TARGET_ENE_0)")
        };
        let act = |name, stmts: &[&str]| function(name, &[(stmts, Exit::Return)]);
        let walk = "goal:AddSubGoal(GOAL_COMMON_ApproachTarget, 10, TARGET_ENE_0, 2, TARGET_SELF, false, -1)";
        let (link, another) = (attacks("20005"), attacks("3005"));
        let interrupt = [
            (
                &["fate = ai:GetRandam_Int(1, 100)"][..],
                when("ai:GetSpecialEffectActivateInterruptId(50)", 1, 3),
            ),
            (&[][..], when("fate <= 40", 2, 3)),
            (&[&*link, &*another][..], Exit::Return),
            (&[][..], Exit::Return),
        ];
        let functions = [
            function("Boss_Activate", &activate),
            act("Boss_Act01", &[&attacks("3001")]),
            act("Boss_Act02", &[walk, &attacks("3002")]),
            act("Boss_Act03", &["ai:SetTimer(1, 3)", &attacks("3003")]),
            act("Boss_Act04", &[&attacks("3004")]),
            function("Boss_Interrupt", &interrupt),
        ];
        Mind {
            script: Fight::new(&functions),
            radius: None,
            effects: BTreeSet::new(),
            links: BTreeSet::from([20_005]),
        }
    }

    fn picks(at: Ticks, act: u8, distance: f32) -> (Ticks, Event) {
        let event = Event::Act {
            thing: BOSS,
            act,
            distance,
            angle: 0.,
            memory: Vec::new(),
        };
        (at, event)
    }

    fn plays(at: Ticks, id: i32) -> (Ticks, Event) {
        let event = Event::Animation {
            thing: BOSS,
            id,
            from: 0.,
            length: 1.,
            over: false,
        };
        (at, event)
    }

    fn changes(at: Ticks, value: Value, detail: i64, now: i64) -> (Ticks, Event) {
        let event = Event::Changed {
            thing: BOSS,
            value,
            detail,
            now,
        };
        (at, event)
    }

    /// What the boss decided in a fight in which this happened, with the times in tenths
    /// of a second.
    fn decided(happened: &[(Ticks, Event)]) -> Vec<Choice> {
        let boss = Event::Thing(Thing {
            number: BOSS,
            kind: Kind::Boss,
            model: 0,
            param: PARAM,
            owner: None,
        });
        let begins = [(0, Event::Mark(Mark::Began)), (0, boss)];
        let events = begins.iter().chain(happened).map(|(at, event)| Timed {
            at: at * TENTH,
            event: event.clone(),
        });
        let events: Vec<Timed> = events.collect();
        let story = Story::new(events.clone(), &Cast::default());
        let mind = mind();
        let decided = Decided::new(&story, &events, |param| (param == PARAM).then_some(&mind));
        assert_eq!(decided.between(BOSS + 1, 0..Ticks::MAX), None);
        let choices = decided.between(BOSS, 0..Ticks::MAX).unwrap();
        choices.into_iter().cloned().collect()
    }

    #[test]
    fn a_boss_could_have_picked_what_its_script_allowed_there() {
        let choices = decided(&[
            picks(10, 1, 4.),
            plays(10, 3001),
            // Only one act is possible.
            picks(30, 3, 12.),
            plays(30, 3003),
            // The script says that it can't.
            picks(50, 3, 4.),
            plays(50, 3003),
            // A practice tool picks.
            changes(60, Value::Tool, Tool::ForcedAct as i64, 1),
            picks(70, 1, 4.),
            plays(70, 3001),
        ]);
        let at: Vec<Ticks> = choices.iter().map(|one| one.at / TENTH).collect();
        assert_eq!(at, [10, 50]);
        let options: Vec<_> = (choices[0].options.iter())
            .map(|one| (one.what, (one.chance * 100.).round(), one.walks))
            .collect();
        assert_eq!(
            options,
            [(What::Act(1), 75., false), (What::Act(2), 25., true)]
        );
        assert_eq!(choices[1].options, []);
    }

    #[test]
    fn what_a_boss_picks_begins_once_it_can() {
        let at = |happened: &[(Ticks, Event)]| {
            let choices = decided(happened);
            assert_eq!(choices.len(), 1);
            choices[0].at / TENTH
        };
        // It picks as soon as it is staggered, for 0.8 s.
        assert_eq!(
            at(&[plays(10, 8000), picks(10, 1, 4.), plays(18, 3001)]),
            18
        );
        // Once the stagger is over, it could attack, but walks for a second.
        let walks = [
            plays(10, 8000),
            picks(10, 1, 4.),
            plays(18, 0),
            plays(20, 2001),
            plays(28, 3001),
        ];
        assert_eq!(at(&walks), 18);
        // It stands there before it picks.
        assert_eq!(at(&[plays(5, 0), picks(10, 1, 4.), plays(12, 3001)]), 10);
    }

    #[test]
    fn a_timer_that_an_act_set_opens_another_one() {
        let choices = decided(&[
            picks(10, 3, 12.),
            plays(10, 3003),
            // 2.9 s later, and 3.1 s after that.
            picks(39, 3, 12.),
            plays(39, 3003),
            picks(70, 3, 12.),
            plays(70, 3003),
        ]);
        let found: Vec<_> = (choices.iter())
            .map(|one| (one.at / TENTH, one.options.len()))
            .collect();
        assert_eq!(found, [(39, 2)]);
    }

    #[test]
    fn an_act_can_go_on_in_another_way() {
        let first = [plays(10, 3003), changes(15, Value::Effect, 50, 1)];
        let then = |animations: &[i32]| {
            let mut happened = vec![picks(10, 3, 12.)];
            happened.extend(first.clone());
            happened.extend(animations.iter().map(|animation| plays(20, *animation)));
            decided(&happened)
        };
        for animations in [&[20_005, 3005][..], &[0]] {
            let choices = then(animations);
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].at, 20 * TENTH);
            let options: Vec<_> = (choices[0].options.iter())
                .map(|one| (one.what, (one.chance * 100.).round()))
                .collect();
            assert_eq!(options, [(What::NoAttack, 60.), (What::Attack(3005), 40.)]);
        }
        // The player interrupts it before it can.
        assert_eq!(then(&[8000]), []);
    }
}
