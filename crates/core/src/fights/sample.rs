//! Invented fights, to show the page without having recorded any.
//!
//! The boss does what Morgott can do, with the times and numbers of the game. When, how often and with what result is
//! made up, and the same every time.
use anyhow::Result;
use std::f64::consts::PI;
use veyveytool_fights::{
    Ticks,
    attempt::{FailsOn, Mark},
    contact::{Contact, PLAYER},
    record::{self, Event, Header, Kind, Mode, Setup, Thing, Timed, Tool, Value},
    rules::Rule,
};
use veyveytool_storage::Fights;

/// Who plays them, and their play time a bit before the first one in
/// milliseconds.
pub const TARNISHED: (&str, u32) = ("Tarnished", 198_000_000);

const SECOND: f64 = 10_000_000.;
const DAY: i64 = 86_400_000;
const BOSS: u32 = 1;
const BOSS_HP: i64 = 18_242;
/// The effect that Morgott has from his second phase on.
const CHANGED: i64 = 16_208;
const PLAYER_HP: i64 = 455;

struct Move {
    act: u8,
    /// Animations with when they begin and how long they are, in seconds.
    animations: &'static [(i32, f64, f64)],
    /// When it can hit and with which attack.
    hits: &'static [(f64, u32)],
    /// Until the next act.
    length: f64,
    /// How often in a hundred it is picked, in each phase.
    odds: [u32; 2],
}

const MOVES: &[Move] = &[
    Move {
        act: 20,
        animations: &[(3028, 0.05, 4.17), (3005, 2.75, 3.3)],
        hits: &[(1.95, 2_130_380), (4.07, 2_130_150)],
        length: 5.4,
        odds: [22, 16],
    },
    Move {
        act: 1,
        animations: &[(3000, 0.05, 3.23), (3001, 1.45, 3.07), (3012, 3.05, 2.83)],
        hits: &[(0.99, 2_130_100), (2.5, 2_130_110), (4.02, 2_130_220)],
        length: 5.6,
        odds: [20, 12],
    },
    Move {
        act: 8,
        animations: &[(3038, 0.1, 3.17)],
        hits: &[(1.0, 2_130_740)],
        length: 2.7,
        odds: [16, 10],
    },
    Move {
        act: 5,
        animations: &[(3039, 0.05, 3.07)],
        hits: &[(0.96, 2_130_490)],
        length: 2.9,
        odds: [14, 10],
    },
    Move {
        act: 21,
        animations: &[(3029, 0.05, 4.5), (3004, 2.98, 4.2)],
        hits: &[
            (1.38, 2_130_390),
            (1.61, 2_130_390),
            (1.84, 2_130_390),
            (2.08, 2_130_390),
            (2.44, 2_130_393),
            (4.7, 2_130_142),
        ],
        length: 6.4,
        odds: [10, 12],
    },
    Move {
        act: 15,
        animations: &[(3023, 0.05, 6.13)],
        hits: &[(3.56, 2_130_330)],
        length: 5.7,
        odds: [10, 8],
    },
    Move {
        act: 14,
        animations: &[(1_003_008, 0.05, 6.33), (3009, 2.1, 4.67)],
        hits: &[(3.15, 2_130_195), (4.15, 2_130_196)],
        length: 6.2,
        odds: [4, 16],
    },
    Move {
        act: 19,
        animations: &[(1_003_026, 0.05, 8.17)],
        hits: &[
            (1.2, 2_130_360),
            (2.35, 2_130_365),
            (3.1, 2_130_365),
            (3.65, 2_130_365),
            (4.3, 2_130_365),
            (5.2, 2_130_363),
            (6.3, 2_130_364),
        ],
        length: 7.8,
        odds: [4, 16],
    },
];

/// How many fights of each day are played without rolling, and how often in a hundred
/// the player rolls anyway.
const WITHOUT_ROLLING: i64 = 4;
const FORGETS: f64 = 0.01;
/// The animation of a roll.
const ROLLS: i32 = 27_100;

/// How the player avoids something: their animation, how often in a hundred, for how
/// long they have been doing it when it comes, and for how long they still do.
const WAYS: &[(i32, u32, (f64, f64), f64)] = &[
    // Rolling, sprinting, walking, a charged attack, jumping, crouching and a
    // backstep.
    (ROLLS, 30, (0.02, 0.5), 0.3),
    (20_200, 10, (0.3, 1.), 0.3),
    (20_100, 22, (0.3, 1.), 0.3),
    (42_032_500, 14, (0.1, 0.7), 0.5),
    (202_020, 10, (0.05, 0.5), 0.3),
    (320_000, 8, (0.2, 0.6), 0.4),
    (27_000, 6, (0.05, 0.4), 0.3),
];
/// What the player does in an opening.
struct Punish {
    /// How often in a hundred.
    odds: u32,
    /// The animations, with when they begin, in seconds.
    animations: &'static [(i32, f64)],
    hits: &'static [f64],
    /// When the player can dodge again.
    over: f64,
    damage: (f64, f64),
    /// What each hit takes from the stance of the boss.
    stance: i64,
}

const PUNISHES: &[Punish] = &[
    // A charged heavy attack, one light attack, two, and a heavy one from a jump.
    Punish {
        odds: 38,
        animations: &[(42_032_500, 0.)],
        hits: &[1.05],
        over: 1.4,
        damage: (430., 560.),
        stance: 20,
    },
    Punish {
        odds: 16,
        animations: &[(42_030_000, 0.)],
        hits: &[0.45],
        over: 0.8,
        damage: (180., 230.),
        stance: 5,
    },
    Punish {
        odds: 22,
        animations: &[(42_030_000, 0.), (42_030_010, 0.75)],
        hits: &[0.45, 1.2],
        over: 1.6,
        damage: (180., 230.),
        stance: 5,
    },
    Punish {
        odds: 24,
        animations: &[(202_020, 0.), (42_031_200, 0.2)],
        hits: &[0.6],
        over: 1.05,
        damage: (330., 420.),
        stance: 15,
    },
];
/// The stance of the boss when nobody attacks it, in hundredths.
const STANCE: i64 = 8000;
/// The animation of someone who runs, which is what the player does otherwise.
const RUNS: i32 = 20_100;

/// A small random generator, so that every run invents the same fights.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn chance(&mut self, chance: f64) -> bool {
        self.next() < chance
    }
    fn between(&mut self, from: f64, to: f64) -> f64 {
        from + (to - from) * self.next()
    }
}

/// Notes what happens in one fight.
struct Script {
    events: Vec<(f64, Event)>,
}

impl Script {
    fn note(&mut self, at: f64, event: Event) {
        self.events.push((at, event));
    }
    fn mark(&mut self, at: f64, mark: Mark) {
        self.note(at, Event::Mark(mark));
    }
    fn value(&mut self, at: f64, thing: u32, value: Value, now: i64) {
        self.note(
            at,
            Event::Changed {
                thing,
                value,
                detail: 0,
                now,
            },
        );
    }
    fn animation(&mut self, at: f64, thing: u32, id: i32, length: f64) {
        self.note(
            at,
            Event::Animation {
                thing,
                id,
                from: 0.,
                length: length as f32,
                over: false,
            },
        );
    }
    fn contact(&mut self, at: f64, from: u32, to: u32, attack: u32, damage: i64, hp: i64) {
        self.note(
            at,
            Event::Contact(Contact {
                attacker: Some(from),
                victim: to,
                attack,
                player_table: from == PLAYER,
                landed: true,
                damage: damage as i32,
                stamina_damage: 0,
                stagger: 3,
                hp_before: Some(hp as i32),
                caller: 0,
                switches: 0,
                record: Vec::new(),
            }),
        );
    }
    fn finish(mut self) -> Vec<Timed> {
        self.events.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.events
            .into_iter()
            .map(|(at, event)| Timed {
                at: (at * SECOND) as Ticks,
                event,
            })
            .collect()
    }
}

enum End {
    Kill,
    Death,
    /// The player went away.
    Quit,
}

/// Notes the player and the boss, with what the player is like.
fn who_takes_part(script: &mut Script, player: &Player) {
    for (number, kind, model, param) in [
        (PLAYER, Kind::Player, 0, 0),
        (BOSS, Kind::Boss, 2130, 21_300_534),
    ] {
        script.note(
            0.,
            Event::Thing(Thing {
                number,
                kind,
                model,
                param,
                owner: None,
            }),
        );
    }
    for (what, now) in [(Setup::Level, 1), (Setup::Cycle, 7)] {
        script.note(
            0.,
            Event::Changed {
                thing: PLAYER,
                value: Value::Setup,
                detail: what as i64,
                now,
            },
        );
    }
    let mut switch = |value, detail, now| {
        script.note(
            0.,
            Event::Changed {
                thing: PLAYER,
                value,
                detail,
                now,
            },
        );
    };
    // Their health never reaches 0 while they practise.
    if player.practice {
        switch(Value::Tool, Tool::NoDeath as i64, 1);
    }
    // The first left weapon, and the first right one.
    let from = usize::from(player.one_weapon) as i64;
    for slot in from..2 {
        script.note(
            0.,
            Event::Changed {
                thing: PLAYER,
                value: Value::Equipment,
                detail: slot,
                // Iron Ball.
                now: 21_070_000,
            },
        );
    }
}

/// How someone plays.
struct Player {
    /// How likely they avoid a hit.
    skill: f64,
    practice: bool,
    rolls: bool,
    /// Holds nothing in the left hand.
    one_weapon: bool,
    /// Some of the hits weren't read.
    loses_hits: bool,
}

fn fight(dice: &mut Dice, player: &Player, wants: &End) -> Vec<Timed> {
    let &Player {
        skill,
        practice,
        rolls,
        loses_hits,
        ..
    } = player;
    let mut script = Script { events: Vec::new() };
    script.mark(0., Mark::Began);
    who_takes_part(&mut script, player);
    if loses_hits {
        script.note(4., Event::Missed { hits: 1, frames: 0 });
    }
    script.animation(0., PLAYER, RUNS, 0.73);
    let bar = |name| Mark::Bar { thing: BOSS, name };
    script.mark(0.2, Mark::CanBeMarked);
    script.mark(0.2, bar(902_130_002));
    script.value(0.2, PLAYER, Value::MaxHp, PLAYER_HP);
    script.value(0.2, PLAYER, Value::Hp, PLAYER_HP);
    script.value(0.2, BOSS, Value::MaxHp, BOSS_HP);
    script.value(0.2, BOSS, Value::Hp, BOSS_HP);
    let (mut hp, mut boss_hp) = (PLAYER_HP, BOSS_HP);
    let mut phase = 0;
    let mut at = dice.between(1.5, 3.);
    let quits_at = dice.between(8., 70.);
    let mut drank = false;
    let over = 'fight: loop {
        let mut pick = dice.between(0., 100.) as u32;
        let next = MOVES
            .iter()
            .find(|candidate| {
                let odds = candidate.odds[phase];
                let found = pick < odds;
                pick = pick.saturating_sub(odds);
                found
            })
            .unwrap_or(&MOVES[0]);
        let distance = dice.between(1.2, 9.);
        // It likes to leap at someone who drinks or is far away.
        let leaps = (drank || distance > 6.) && dice.chance(0.4);
        let next = MOVES
            .iter()
            .find(|one| leaps && one.act == 15)
            .unwrap_or(next);
        script.note(
            at,
            Event::Act {
                thing: BOSS,
                act: next.act,
                distance: distance as f32,
                angle: (dice.between(-PI, PI) * dice.next()) as f32,
                memory: Vec::new(),
            },
        );
        // Some combos stop early, and some are cut short by the player.
        let all = next.animations.len();
        let shown = if all > 1 && dice.chance(0.3) {
            all - 1
        } else {
            all
        };
        let staggers = dice.chance(0.04).then(|| next.hits[0].0 - 0.3);
        let length = next.animations.get(shown).map_or(next.length, |cut| cut.1);
        let length = staggers.map_or(length, |at| at + 2.);
        let hits = || {
            let come = next.hits.iter().filter(|hit| hit.0 < length);
            come.filter(|hit| staggers.is_none_or(|at| hit.0 < at))
        };
        if let Some(staggers) = staggers {
            script.animation(at + staggers, BOSS, 8000, 2.);
        }
        for &(id, begins, length) in &next.animations[..shown] {
            if staggers.is_some_and(|at| begins > at) {
                break;
            }
            script.animation(at + begins, BOSS, id, length);
        }
        script.value(at, BOSS, Value::Distance, (distance * 100.) as i64);
        let mut avoided = f64::NEG_INFINITY;
        for &(hit, attack) in hits() {
            // One dodge avoids everything that comes right after it.
            if hit - avoided > 0.4 {
                let mut pick = dice.between(0., 100.) as u32;
                let way = WAYS.iter().find(|(_, odds, ..)| {
                    let found = pick < *odds;
                    pick = pick.saturating_sub(*odds);
                    found
                });
                let mut way = way.unwrap_or(&WAYS[0]);
                if way.0 == ROLLS && !rolls && !dice.chance(FORGETS) {
                    way = &WAYS[2];
                }
                let &(id, _, lead, rest) = way;
                script.animation(at + hit - dice.between(lead.0, lead.1), PLAYER, id, 1.7);
                script.animation(at + hit + rest, PLAYER, RUNS, 0.73);
                // Sometimes far away from everything.
                let away = match dice.chance(0.08) {
                    true => dice.between(9., 16.),
                    false => dice.between(0.8, 5.5),
                };
                let away = (away * 100.) as i64;
                script.value(at + hit - 0.4, BOSS, Value::Distance, away);
                avoided = hit;
            }
            if dice.chance(skill) {
                continue;
            }
            let damage = dice.between(210., 480.) as i64;
            script.contact(at + hit, BOSS, PLAYER, attack, damage, hp);
            hp = (hp - damage).max(i64::from(practice));
            script.value(at + hit, PLAYER, Value::Hp, hp);
            script.animation(at + hit + 0.02, PLAYER, 5200, 1.9);
            script.animation(at + hit + 0.9, PLAYER, RUNS, 0.73);
            if hp == 0 {
                script.mark(at + hit, Mark::PlayerDied);
                break 'fight at + hit + 2.5;
            }
        }
        let mut free = at + hits().next_back().map_or(0.9, |hit| hit.0) + 0.6;
        script.value(at, BOSS, Value::Stance, STANCE);
        let mut stance = STANCE;
        while free < at + length && dice.chance(0.6) && boss_hp > 0 {
            free += dice.between(0., 0.4);
            let mut pick = dice.between(0., 100.) as u32;
            let punish = PUNISHES.iter().find(|punish| {
                let found = pick < punish.odds;
                pick = pick.saturating_sub(punish.odds);
                found
            });
            let punish = punish.unwrap_or(&PUNISHES[0]);
            for &(id, begins) in punish.animations {
                script.animation(free + begins, PLAYER, id, 2.);
            }
            let id = punish.animations[0].0 as u32;
            for hit in punish.hits.iter().map(|hit| free + hit) {
                if boss_hp == 0 || dice.chance(0.1) {
                    continue;
                }
                let damage = dice.between(punish.damage.0, punish.damage.1) as i64;
                script.contact(hit, PLAYER, BOSS, id, damage, boss_hp);
                boss_hp = (boss_hp - damage).max(0);
                script.value(hit, BOSS, Value::Hp, boss_hp);
                stance -= punish.stance * 100;
                script.value(hit + 0.05, BOSS, Value::Stance, stance);
            }
            free += punish.over;
            if dice.chance(0.4) && rolls {
                script.animation(free, PLAYER, ROLLS, 1.);
                free += 0.6;
            } else {
                free += dice.between(0.1, 0.4);
            }
            script.animation(free, PLAYER, RUNS, 0.73);
            free += 0.02;
        }
        drank = free < at + length && dice.chance(0.25);
        if drank {
            script.animation(free, PLAYER, 50_110, 1.);
            script.animation(free + 1., PLAYER, RUNS, 0.73);
        }
        at += length + dice.between(0.1, 0.9);
        if boss_hp == 0 {
            script.mark(
                free,
                Mark::Down {
                    thing: BOSS,
                    down: true,
                },
            );
            script.mark(free + 6., Mark::Ended);
            script.mark(free + 6.1, Mark::Defeated);
            return script.finish();
        }
        if phase == 0 && boss_hp < BOSS_HP / 2 {
            phase = 1;
            script.mark(at, bar(902_130_003));
            script.note(
                at,
                Event::Changed {
                    thing: BOSS,
                    value: Value::Effect,
                    detail: CHANGED,
                    now: 1,
                },
            );
        }
        if hp < PLAYER_HP / 2 {
            hp = PLAYER_HP;
            script.value(at, PLAYER, Value::Hp, hp);
        }
        if matches!(wants, End::Quit) && at > quits_at {
            break at;
        }
    };
    script.mark(over, Mark::PlayerLeft);
    script.finish()
}

/// Fills an empty store with a week of fights that end at `now`, Unix time in
/// milliseconds.
pub fn invent(fights: &Fights, now: i64) -> Result<()> {
    let hitless = fights.save_category(None, "No hit, no roll", FailsOn::Hit, &[Rule::NoRoll])?;
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    for day in (0..5).rev() {
        let normal = 11 + (4 - day) % 3;
        let today = normal + WITHOUT_ROLLING;
        for turn in 0..today {
            let rolls = turn < normal;
            let practice = dice.chance(0.55);
            let wants = if dice.chance(0.14) || practice {
                End::Quit
            } else if turn % 6 == 5 && day < 4 {
                End::Kill
            } else {
                End::Death
            };
            let skill = match wants {
                End::Kill => 1.,
                _ if practice => 0.85,
                _ => 0.955 - 0.01 * day as f64,
            };
            let header = Header {
                game: crate::route::game_id(veyveytool_games::Game::EldenRing).into(),
                boss: "11000800".into(),
                boss_name: "Morgott, the Omen King".into(),
                category: if rolls { super::NORMAL } else { hitless },
                mode: if practice {
                    Mode::Practice
                } else {
                    Mode::Attempt
                },
                began_at: now - day * DAY - (today - turn) * 300_000,
                game_version: "2.7.2".into(),
                player: Some(record::Player {
                    name: TARNISHED.0.into(),
                    // Each day began with the same save.
                    play_time: TARNISHED.1 + 60_000 + turn as u32 * 300_000,
                }),
            };
            let player = Player {
                skill,
                practice,
                rolls,
                one_weapon: turn % 5 == 4,
                loses_hits: day == 2 && turn == 3,
            };
            let events = fight(&mut dice, &player, &wants);
            let (id, _) = fights.begin(&header)?;
            fights.add(id, 0, events)?;
            fights.finish(id)?;
        }
    }
    Ok(())
}
