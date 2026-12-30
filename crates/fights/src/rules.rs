//! What a category can forbid, and where the player did it anyway.
use crate::{
    Ticks,
    attempt::{self, Mark},
    contact::PLAYER,
    player::{Did, Doing, History},
    record::{self, Event, Kind, Setup, Timed, Value},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What attacks of a weapon skill are called, also those that roll. Parries are
/// called something else, because everyone may parry.
pub const SKILL: &str = "Skill";
/// What drinking from a flask for HP or FP is called. It is always allowed.
pub const FLASK: &str = "Flask";
/// What drinking the wondrous physick is called. It is a buff.
pub const PHYSICK: &str = "Physick";
/// What casting anything is called.
pub const SPELL: &str = "Spell";

/// An effect can be noted a frame after what gave it was over.
const LATE: Ticks = 500_000;

/// The equipment slots of the talismans.
const TALISMANS: std::ops::RangeInclusive<i64> = 17..=20;

/// Something that a category can forbid.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    strum::VariantArray,
    strum::EnumString,
    strum::IntoStaticStr,
)]
#[strum(serialize_all = "kebab-case")]
pub enum Rule {
    NoRoll,
    NoJump,
    /// Nor attacks out of a sprint.
    NoSprint,
    /// No weapon skills, except parrying.
    NoAow,
    /// No status effect may trigger on a boss.
    NoAux,
    /// No Great Rune, no physick, and nothing from an item or a spell that stays on
    /// the player for a while.
    NoBuffs,
    NoTalismans,
}

impl Rule {
    pub const ALL: &[Self] = <Self as strum::VariantArray>::VARIANTS;

    pub fn name(self) -> &'static str {
        match self {
            Self::NoRoll => "No roll",
            Self::NoJump => "No jump",
            Self::NoSprint => "No sprint",
            Self::NoAow => "No AoW",
            Self::NoAux => "No aux",
            Self::NoBuffs => "No buffs",
            Self::NoTalismans => "No talismans",
        }
    }

    /// What someone did who broke it.
    pub fn broken(self) -> &'static str {
        match self {
            Self::NoRoll => "Rolled",
            Self::NoJump => "Jumped",
            Self::NoSprint => "Sprinted",
            Self::NoAow => "Used a skill",
            Self::NoAux => "Triggered a status effect",
            Self::NoBuffs => "Used a buff",
            Self::NoTalismans => "Wore a talisman",
        }
    }

    /// Whether the player may not do this. `name` is what an attack is called.
    pub fn forbids(self, doing: Doing, name: Option<&str>) -> bool {
        let name = name.unwrap_or_default();
        match self {
            Self::NoRoll => {
                (doing == Doing::Rolling && name != SKILL) || name.starts_with("Rolling ")
            }
            Self::NoJump => doing == Doing::Jumping || name.starts_with("Jumping "),
            Self::NoSprint => doing == Doing::Sprinting || name.starts_with("Running "),
            Self::NoAow => name == SKILL,
            Self::NoAux | Self::NoBuffs | Self::NoTalismans => false,
        }
    }
}

/// When each rule was broken, whether or not the category of the fight has it.
pub type Broken = BTreeMap<Rule, Vec<Ticks>>;

/// Finds out when the player broke which rule, from the first health bar until the
/// fight was won or lost. What they wore or had on them by then counts as well.
/// `buff` is whether an effect on the player is a buff from an item or a spell.
pub fn broken(events: &[Timed], player: &History, buff: impl Fn(i64) -> bool) -> Broken {
    let (marks, _) = record::for_judging(events);
    let bar = |noted: &&attempt::Noted| matches!(noted.mark, Mark::Bar { .. });
    let Some(start) = marks.iter().find(bar).map(|noted| noted.at) else {
        return Broken::new();
    };
    let over = attempt::judge(&marks, &[], None).over;
    let mut broken = Broken::new();
    let mut add = |rule: Rule, times: Vec<Ticks>| {
        if !times.is_empty() {
            broken.insert(rule, times);
        }
    };
    for rule in [Rule::NoRoll, Rule::NoJump, Rule::NoSprint, Rule::NoAow] {
        add(rule, done(rule, player.all(), start..=over));
    }
    add(Rule::NoAux, triggered(events, start..=over));
    let rune = |value, detail| value == Value::Setup && detail == Setup::GreatRune as i64;
    let mut buffs = worn(events, start..=over, rune);
    buffs.extend(buffed(events, player, buff, start..=over));
    buffs.sort_unstable();
    add(Rule::NoBuffs, buffs);
    let talisman = |value, detail| value == Value::Equipment && TALISMANS.contains(&detail);
    add(Rule::NoTalismans, worn(events, start..=over, talisman));
    broken
}

type Span = std::ops::RangeInclusive<Ticks>;

fn done(rule: Rule, did: &[Did], during: Span) -> Vec<Ticks> {
    let forbids = |did: &Did| rule.forbids(did.doing, did.name);
    let mut times = Vec::new();
    for (place, one) in did.iter().enumerate() {
        // An attack out of a roll, a jump or a sprint is no other break than that
        // was, and a skill can be several attacks.
        let before = place.checked_sub(1).map(|before| &did[before]);
        let same = one.doing == Doing::Attacking && before.is_some_and(forbids);
        // A sprint can have begun before the fight.
        let until = did.get(place + 1).map_or(Ticks::MAX, |next| next.at);
        let at = match one.doing.is_timed() {
            true => one.at,
            false => one.at.max(*during.start()),
        };
        if forbids(one) && !same && during.contains(&at) && at < until {
            times.push(at);
        }
    }
    times
}

/// When something that the player wears or has on went from none to some. That is
/// at the start for what they had by then.
fn worn(events: &[Timed], during: Span, which: impl Fn(Value, i64) -> bool) -> Vec<Ticks> {
    let mut on = HashSet::new();
    let mut times = Vec::new();
    for timed in events {
        let Event::Changed {
            thing: PLAYER,
            value,
            detail,
            now,
        } = timed.event
        else {
            continue;
        };
        if !which(value, detail) || timed.at > *during.end() {
            continue;
        }
        let before = !on.is_empty();
        if now > 0 {
            on.insert(detail);
        } else {
            on.remove(&detail);
        }
        if timed.at <= *during.start() {
            times.clear();
            times.extend((!on.is_empty()).then_some(*during.start()));
        } else if !before && !on.is_empty() {
            times.push(timed.at);
        }
    }
    times
}

/// When a status effect triggered on a boss. Its buildup counts down to 0 and is
/// then back at its most, which it otherwise only gets to little by little. The
/// game can do both at once, so it isn't always seen at 0.
fn triggered(events: &[Timed], during: Span) -> Vec<Ticks> {
    #[derive(Default)]
    struct Buildup {
        left: i64,
        most: i64,
    }
    const MOST: i64 = 100;
    let mut bosses = HashSet::new();
    let mut cutscene = false;
    let mut buildups: HashMap<(u32, i64), Buildup> = HashMap::new();
    let mut times = Vec::new();
    for timed in events {
        match timed.event {
            Event::Thing(ref thing) if thing.kind == Kind::Boss => {
                bosses.insert(thing.number);
            }
            Event::Mark(Mark::Cutscene { on }) => cutscene = on,
            Event::Changed {
                thing,
                value: Value::Buildup,
                detail,
                now,
            } if bosses.contains(&thing) => {
                let one = buildups.entry((thing, detail % MOST)).or_default();
                if detail >= MOST {
                    one.most = now;
                    continue;
                }
                let before = std::mem::replace(&mut one.left, now);
                let reached = before > 0 && now <= 0;
                let refilled = before > 0 && now - before > one.most / 2;
                // Another phase can begin without any.
                if (reached || refilled) && !cutscene && during.contains(&timed.at) {
                    times.push(timed.at);
                }
            }
            _ => {}
        }
    }
    times
}

/// When the player gave themselves a buff, or drank the physick, whose tears can be
/// over at once. `buff` is whether an effect is one that items and spells give.
fn buffed(
    events: &[Timed],
    player: &History,
    buff: impl Fn(i64) -> bool,
    during: Span,
) -> Vec<Ticks> {
    let given = |at: Ticks| {
        let uses = |did: &Did| match did.doing {
            Doing::UsingItem => did.name != Some(FLASK),
            _ => did.name == Some(SPELL),
        };
        [at, at.saturating_sub(LATE)]
            .into_iter()
            .find_map(|at| player.at(at).filter(|did| uses(did)))
            .map(|did| did.at)
    };
    let drinks = player.all().iter();
    let drinks = drinks.filter(|did| did.name == Some(PHYSICK) && during.contains(&did.at));
    // One item can give several, so they are told apart by when it was used.
    let mut times: BTreeSet<Ticks> = drinks.map(|did| did.at).collect();
    let mut already = HashSet::new();
    for timed in events {
        let Event::Changed {
            thing: PLAYER,
            value: Value::Effect,
            detail,
            now,
        } = timed.event
        else {
            continue;
        };
        if !buff(detail) || timed.at > *during.end() {
            continue;
        }
        if timed.at <= *during.start() {
            if now > 0 {
                already.insert(detail);
            } else {
                already.remove(&detail);
            }
        } else if now > 0 {
            match given(timed.at) {
                Some(used) => {
                    let used = if during.contains(&used) {
                        used
                    } else {
                        timed.at
                    };
                    times.insert(used);
                }
                // Some buffs come and go by themselves until they are over, such as
                // next to a Warming Stone.
                None if times.is_empty() && already.is_empty() => {
                    times.insert(timed.at);
                }
                None => {}
            }
        }
    }
    if !already.is_empty() {
        times.insert(*during.start());
    }
    times.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{player::Motion, record::Thing};

    const SECOND: Ticks = 10_000_000;
    const BOSS: u32 = 1;

    /// Made-up numbers for what the player does.
    fn motion(id: i32) -> Option<Motion> {
        let (doing, name) = match id {
            1 => (Doing::Walking, None),
            2 => (Doing::Rolling, None),
            3 => (Doing::Attacking, Some("Rolling R1")),
            4 => (Doing::Rolling, Some(SKILL)),
            5 => (Doing::Attacking, Some(SKILL)),
            6 => (Doing::Sprinting, None),
            7 => (Doing::Attacking, Some("Running R1")),
            8 => (Doing::UsingItem, None),
            9 => (Doing::UsingItem, Some(FLASK)),
            10 => (Doing::UsingItem, Some(PHYSICK)),
            _ => return None,
        };
        Some(Motion {
            doing,
            name,
            goes_on: false,
        })
    }

    enum Does {
        Moves(i32),
        Changes(u32, Value, i64, i64),
        Marks(Mark),
    }
    use Does::{Changes, Marks, Moves};

    /// The seconds at which each rule was broken in a fight whose health bar appears
    /// after 10 seconds, and in which the player dies after 100.
    fn broken_in(list: Vec<(Ticks, Does)>) -> Vec<(Rule, Vec<Ticks>)> {
        let boss = Thing {
            number: BOSS,
            kind: Kind::Boss,
            model: 0,
            param: 0,
            owner: None,
        };
        let bar = Mark::Bar {
            thing: BOSS,
            name: 0,
        };
        let mut events = vec![
            (0, Event::Mark(Mark::Began)),
            (0, Event::Thing(boss)),
            (10, Event::Mark(bar)),
            (100, Event::Mark(Mark::PlayerDied)),
            (110, Event::Mark(Mark::PlayerLeft)),
        ];
        events.extend(list.into_iter().map(|(at, does)| {
            let event = match does {
                Moves(id) => Event::Animation {
                    thing: PLAYER,
                    id,
                    from: 0.,
                    length: 1.,
                    over: false,
                },
                Changes(thing, value, detail, now) => Event::Changed {
                    thing,
                    value,
                    detail,
                    now,
                },
                Marks(mark) => Event::Mark(mark),
            };
            (at, event)
        }));
        events.sort_by_key(|(at, _)| *at);
        let events: Vec<Timed> = events
            .into_iter()
            .map(|(at, event)| Timed {
                at: at * SECOND,
                event,
            })
            .collect();
        let buff = |effect| (100..200).contains(&effect);
        let broken = broken(&events, &History::new(&events, motion), buff);
        let seconds = |times: Vec<Ticks>| times.into_iter().map(|at| at / SECOND).collect();
        let broken = broken.into_iter();
        broken.map(|(rule, times)| (rule, seconds(times))).collect()
    }

    #[test]
    fn moves_break_rules_only_while_the_boss_can_be_fought() {
        let moves = [
            (5, 2),
            // Sprinting towards the boss when its bar appears.
            (8, 6),
            (12, 7),
            (14, 2),
            // Out of the roll, so it isn't another break.
            (15, 3),
            (17, 2),
            // Quickstep and the attack after it are one skill, and no roll.
            (20, 4),
            (21, 5),
            (25, 1),
            (105, 2),
        ];
        let moves = moves.map(|(at, id)| (at, Moves(id)));
        assert_eq!(
            broken_in(moves.into()),
            [
                (Rule::NoRoll, vec![14, 17]),
                (Rule::NoSprint, vec![10]),
                (Rule::NoAow, vec![20]),
            ]
        );
    }

    #[test]
    fn a_status_effect_triggers_at_0_or_when_its_buildup_starts_over() {
        let buildup = |at, kind, now| (at, Changes(BOSS, Value::Buildup, kind, now));
        let cutscene = |at, on| (at, Marks(Mark::Cutscene { on }));
        let events = vec![
            buildup(1, 100, 400),
            buildup(1, 0, 400),
            buildup(1, 101, 400),
            buildup(1, 1, 400),
            // It is seen at 0, and is back at its most after that.
            buildup(20, 0, 150),
            buildup(21, 0, 0),
            buildup(22, 0, 400),
            // It is never seen at 0.
            buildup(30, 0, 60),
            buildup(31, 0, 400),
            // It goes back little by little.
            buildup(40, 1, 100),
            buildup(41, 1, 110),
            buildup(42, 1, 120),
            // The next phase begins without any.
            cutscene(50, true),
            buildup(51, 1, 400),
            cutscene(52, false),
            // Something builds up on the player.
            (60, Changes(PLAYER, Value::Buildup, 0, 95)),
            (61, Changes(PLAYER, Value::Buildup, 0, 0)),
        ];
        assert_eq!(broken_in(events), [(Rule::NoAux, vec![21, 31])]);
    }

    #[test]
    fn a_buff_counts_once_for_each_use_and_from_before_the_fight() {
        let effect = |at, id, now| (at, Changes(PLAYER, Value::Effect, id, now));
        let buffs = |list| match broken_in(list).as_slice() {
            [] => vec![],
            [(Rule::NoBuffs, times)] => times.clone(),
            other => panic!("{other:?}"),
        };
        let item = vec![
            (20, Moves(8)),
            // Two buffs of one item, and an effect that isn't one.
            effect(21, 100, 1),
            effect(21, 101, 1),
            effect(21, 200, 1),
            (23, Moves(1)),
            // It comes and goes by itself.
            effect(30, 101, 0),
            effect(31, 101, 1),
            (50, Moves(8)),
            effect(50, 102, 1),
        ];
        assert_eq!(buffs(item), [20, 50]);
        assert_eq!(
            buffs(vec![(20, Moves(8)), effect(21, 200, 1)]),
            [],
            "something else that an item does"
        );
        assert_eq!(
            buffs(vec![effect(2, 100, 1), effect(15, 100, 0)]),
            [10],
            "still on when the fight begins"
        );
        assert_eq!(
            buffs(vec![effect(2, 100, 1), effect(9, 100, 0)]),
            [],
            "over by then"
        );
        assert_eq!(
            buffs(vec![(5, Moves(8)), (7, Moves(1)), effect(25, 100, 1)]),
            [25],
            "from something that was put down before the fight"
        );
        assert_eq!(
            buffs(vec![(20, Moves(9)), (30, Moves(10)), effect(31, 100, 1)]),
            [30],
            "a flask, and the physick"
        );
        assert_eq!(
            buffs(vec![(30, Moves(10))]),
            [30],
            "tears that are over at once"
        );
    }

    #[test]
    fn what_is_worn_counts_from_the_start_or_when_it_is_put_on() {
        let slot = |at, slot, now| (at, Changes(PLAYER, Value::Equipment, slot, now));
        let empty = || (17..=20).map(|slot_| slot(0, slot_, -1));
        let worn = |later: Vec<(Ticks, Does)>| broken_in(empty().chain(later).collect());
        let talisman = |times| vec![(Rule::NoTalismans, times)];
        assert_eq!(worn(vec![slot(2, 17, 1000), slot(5, 17, -1)]), []);
        assert_eq!(
            worn(vec![slot(2, 17, 1000), slot(30, 18, 1010)]),
            talisman(vec![10])
        );
        assert_eq!(worn(vec![slot(30, 20, 1000)]), talisman(vec![30]));
        let rune = Setup::GreatRune as i64;
        assert_eq!(
            broken_in(vec![(0, Changes(PLAYER, Value::Setup, rune, 1))]),
            [(Rule::NoBuffs, vec![10])]
        );
    }
}
