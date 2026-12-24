use super::*;
use crate::attempt::{self, FailsOn};

const SECOND: Ticks = 10_000_000;
const START: Ticks = 5000 * SECOND;
const YOU: Who = Who {
    key: 10,
    model: 0,
    param: 0,
};
const BOSS: Who = Who {
    key: 20,
    model: 2130,
    param: 21_300_534,
};

fn being(who: Who, hp: i32) -> Being {
    Being {
        who,
        is_player: who == YOU,
        block: 0,
        position: [0.; 3],
        facing: 0.,
        hp,
        stamina: 100,
        poise: 0.,
        stance: 0.,
        actions: 0,
        update: (0, 0),
        playing: Vec::new(),
        pick: None,
        locked_on: None,
        values: Vec::new(),
    }
}

/// `at` counts frames of a 60th of a second.
fn seen(at: u64, beings: Vec<Being>) -> Seen {
    Seen {
        at: START + at * SECOND / 60,
        fighting: true,
        player_loaded: true,
        defeated: Some(false),
        beings,
        ..Seen::default()
    }
}

fn strike(at: u64, victim: Who, damage: i32, hp_after: i32) -> Strike {
    Strike {
        at: START + at * SECOND / 60,
        attacker: Some(if victim == YOU { BOSS } else { YOU }),
        victim,
        hp_after,
        attack: 1,
        player_table: victim != YOU,
        landed: true,
        damage,
        stamina_damage: 0,
        stagger: 0,
        caller: 0,
        switches: 0,
        record: Vec::new(),
    }
}

fn contacts(events: &[Timed]) -> Vec<&Contact> {
    events
        .iter()
        .filter_map(|timed| match &timed.event {
            Event::Contact(contact) => Some(contact),
            _ => None,
        })
        .collect()
}

#[test]
fn an_attempt_starts_at_zero_with_everyone_introduced() {
    let mut recorder = Recorder::default();
    let idle = Seen {
        fighting: false,
        ..seen(0, Vec::new())
    };
    let nothing = recorder.see(&idle, vec![strike(0, YOU, 5, 5)], 3);
    assert_eq!(nothing, Step::default());

    let first = seen(600, vec![being(YOU, 100), being(BOSS, 900)]);
    let step = recorder.see(&first, vec![strike(599, YOU, 5, 5)], 3);
    assert!(step.began);
    assert!(contacts(&step.events).is_empty(), "it was before the fight");
    assert_eq!(
        step.events[0],
        Timed {
            at: 0,
            event: Event::Mark(Mark::Began)
        }
    );
    let kinds: Vec<_> = step
        .events
        .iter()
        .filter_map(|timed| match &timed.event {
            Event::Thing(thing) => Some((thing.number, thing.kind)),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, [(PLAYER, Kind::Player), (1, Kind::Other)]);

    // The health bar appears seconds later.
    let mut bar = seen(840, vec![being(YOU, 100), being(BOSS, 900)]);
    bar.bars = vec![(BOSS.key, 7)];
    let step = recorder.see(&bar, Vec::new(), 0);
    let introduced = step.events.iter().position(|timed| {
        matches!(&timed.event, Event::Thing(thing) if thing.number == 1 && thing.kind == Kind::Boss)
    });
    let marked = step
        .events
        .iter()
        .position(|timed| timed.event == Event::Mark(Mark::Bar { thing: 1, name: 7 }));
    assert!(introduced.unwrap() < marked.unwrap());
    assert_eq!(step.events[0].at, 4 * SECOND);
}

#[test]
fn the_health_before_a_hit_leaves_out_what_the_hit_did() {
    let mut recorder = Recorder::default();
    recorder.see(&seen(0, vec![being(YOU, 500)]), Vec::new(), 0);
    // The game kept them at 1 HP, and the frame that shows it was read before
    // the hits were.
    recorder.see(&seen(3, vec![being(YOU, 1)]), Vec::new(), 0);
    let hits = vec![strike(2, YOU, 700, 1), strike(2, YOU, 30, 1)];
    let step = recorder.see(&seen(4, vec![being(YOU, 1)]), hits, 0);
    let before = |step: &Step| -> Vec<_> {
        let hits = contacts(&step.events);
        hits.iter().map(|contact| contact.hp_before).collect()
    };
    assert_eq!(before(&step), [Some(500), Some(1)]);

    // The next frame began before the one that shows 400 HP was finished.
    recorder.see(&seen(10, vec![being(YOU, 1000)]), Vec::new(), 0);
    recorder.see(&seen(13, vec![being(YOU, 400)]), Vec::new(), 0);
    let hits = vec![strike(12, YOU, 450, 1)];
    let step = recorder.see(&seen(14, vec![being(YOU, 1)]), hits, 0);
    assert_eq!(before(&step), [Some(400)]);
}

#[test]
fn a_flinch_plays_over_an_attack_and_a_repeat_is_a_new_animation() {
    let mut recorder = Recorder::default();
    let mut frame = 0;
    let mut play = |playing: &[(i32, f32)]| {
        frame += 1;
        let mut boss = being(BOSS, 900);
        boss.update = (frame % 10, (frame + 1) % 10);
        boss.playing = playing
            .iter()
            .map(|&(id, to)| Playing {
                id,
                from: to - 0.016,
                to,
                length: 2.,
            })
            .collect();
        let step = recorder.see(&seen(frame.into(), vec![being(YOU, 1), boss]), vec![], 0);
        let row = step.frame.unwrap().rows[1];
        let began: Vec<_> = step
            .events
            .iter()
            .filter_map(|timed| match timed.event {
                Event::Animation { id, over, .. } => Some((id, over)),
                _ => None,
            })
            .collect();
        (began, row.get(Field::Animation))
    };
    assert_eq!(play(&[(3004, 0.016)]), (vec![(3004, false)], 3004));
    assert_eq!(play(&[(3004, 0.033)]), (vec![], 3004));
    assert_eq!(
        play(&[(9000, 0.016), (3004, 0.050)]),
        (vec![(9000, true)], 3004)
    );
    // The attack ends while the flinch goes on.
    assert_eq!(
        play(&[(9000, 0.033), (3007, 0.016)]),
        (vec![(3007, false)], 3007)
    );
    assert_eq!(play(&[(3007, 0.016)]), (vec![(3007, false)], 3007));
    // This time nothing follows the attack that the flinch played over.
    play(&[(9000, 0.016), (3007, 0.033)]);
    assert_eq!(play(&[(9000, 0.033)]), (vec![], 9000));
}

#[test]
fn a_paused_game_begins_no_animations() {
    let mut recorder = Recorder::default();
    let mut boss = being(BOSS, 900);
    boss.playing = vec![Playing {
        id: 3004,
        from: 0.5,
        to: 0.516,
        length: 2.,
    }];
    let count = |step: Step| {
        step.events
            .iter()
            .filter(|timed| matches!(timed.event, Event::Animation { .. }))
            .count()
    };
    let frame = |at| seen(at, vec![being(YOU, 1), boss.clone()]);
    assert_eq!(count(recorder.see(&frame(0), vec![], 0)), 1);
    assert_eq!(count(recorder.see(&frame(1), vec![], 0)), 0);
}

#[test]
fn values_are_noted_when_they_change_and_when_they_end() {
    let mut recorder = Recorder::default();
    let mut at = 0;
    let mut effects = |effects: &[i64]| {
        at += 1;
        let mut you = being(YOU, 1);
        you.values = effects.iter().map(|&id| (Value::Effect, id, 1)).collect();
        let step = recorder.see(&seen(at, vec![you]), vec![], 0);
        step.events
            .iter()
            .filter_map(|timed| match timed.event {
                Event::Changed {
                    value: Value::Effect,
                    detail,
                    now,
                    ..
                } => Some((detail, now)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(effects(&[5]), [(5, 1)]);
    assert_eq!(effects(&[5, 8]), [(8, 1)]);
    assert_eq!(effects(&[8]), [(5, 0)]);
    assert_eq!(effects(&[8]), []);
}

#[test]
fn what_statistics_need_is_noted_without_the_movement() {
    let mut recorder = Recorder::default();
    let mut far = |at: u64| {
        let mut you = being(YOU, 1);
        // Walking away from the boss, 5 cm in each frame.
        you.position = [0., 0., 2. + 0.05 * at as f32];
        let step = recorder.see(&seen(at, vec![you, being(BOSS, 900)]), vec![], 0);
        step.events.iter().find_map(|timed| match timed.event {
            Event::Changed {
                thing: 1,
                value: Value::Distance,
                now,
                ..
            } => Some(now),
            _ => None,
        })
    };
    let noted: Vec<_> = (0..=12).filter_map(|at| Some((at, far(at)?))).collect();
    assert_eq!(noted, [(0, 200), (6, 230), (12, 260)]);
}

#[test]
fn a_projectile_with_the_key_of_an_earlier_one_is_another() {
    let mut recorder = Recorder::default();
    let mut frame = |at, there: bool| {
        let mut seen = seen(at, vec![being(YOU, 1), being(BOSS, 900)]);
        if there {
            seen.projectiles.push(Projectile {
                key: 99,
                id: 2_110_456,
                owner: BOSS.key,
                position: [1., 2., 3.],
            });
        }
        recorder.see(&seen, vec![], 0)
    };
    let thing = |step: &Step| {
        step.events.iter().find_map(|timed| match &timed.event {
            Event::Thing(thing) if thing.kind == Kind::Projectile => {
                Some((thing.number, thing.owner))
            }
            _ => None,
        })
    };
    assert_eq!(thing(&frame(0, true)), Some((2, Some(1))));
    assert_eq!(thing(&frame(1, true)), None);
    let gone = frame(2, false);
    assert!(gone.events.contains(&exists(2, false, gone.events[0].at)));
    assert_eq!(thing(&frame(3, true)), Some((3, Some(1))));
}

#[test]
fn nobody_is_gone_who_was_not_looked_for() {
    let mut recorder = Recorder::default();
    let beings = || vec![being(YOU, 1), being(BOSS, 900)];
    let mut first = seen(0, beings());
    first.projectiles.push(Projectile {
        key: 99,
        id: 2_110_456,
        owner: BOSS.key,
        position: [1., 2., 3.],
    });
    recorder.see(&first, vec![], 0);
    let is_gone = |timed: &Timed| {
        matches!(
            timed.event,
            Event::Changed {
                value: Value::Exists,
                ..
            }
        )
    };
    // The list of projectiles broke off before that one. Someone who was hit for the
    // first time wasn't read yet either.
    let mut second = seen(1, beings());
    second.more_projectiles = true;
    let ally = Who {
        key: 30,
        model: 1,
        param: 1,
    };
    let step = recorder.see(&second, vec![strike(1, ally, 10, 90)], 0);
    assert_eq!(contacts(&step.events).len(), 1);
    assert!(!step.events.iter().any(is_gone), "{:?}", step.events);
    let step = recorder.see(&seen(2, beings()), vec![], 0);
    assert_eq!(step.events.iter().filter(|one| is_gone(one)).count(), 1);
}

#[test]
fn an_act_says_where_the_player_was() {
    let mut recorder = Recorder::default();
    let mut boss = being(BOSS, 900);
    // Facing +x with the player towards +z, which is to its left.
    boss.facing = std::f32::consts::FRAC_PI_2;
    boss.pick = Some(Pick {
        act: 14,
        memory: vec![1],
    });
    let mut you = being(YOU, 1);
    you.position = [0., 0., 3.];
    let step = recorder.see(&seen(0, vec![you, boss]), vec![], 0);
    let act = step.events.iter().find_map(|timed| match timed.event {
        Event::Act {
            act,
            distance,
            angle,
            ..
        } => Some((act, distance, angle)),
        _ => None,
    });
    let (act, distance, angle) = act.unwrap();
    assert_eq!((act, distance), (14, 3.));
    assert!((angle + std::f32::consts::FRAC_PI_2).abs() < 1e-5);
}

#[test]
fn a_boss_whose_bar_goes_away_with_its_health_is_down() {
    let mut recorder = Recorder::default();
    let frame = |at, hp, bars| Seen {
        bars,
        ..seen(at, vec![being(YOU, 500), being(BOSS, hp)])
    };
    recorder.see(&frame(0, 900, vec![(BOSS.key, 1)]), vec![], 0);
    let step = recorder.see(&frame(1, 0, vec![]), vec![], 0);
    let down = Mark::Down {
        thing: 1,
        down: true,
    };
    let mut events = step.events.iter().map(|timed| &timed.event);
    assert!(events.any(|event| *event == Event::Mark(down)));
}

#[test]
fn a_recorded_no_death_attempt_fails_when_it_should_have_killed() {
    let mut recorder = Recorder::default();
    let mut events = Vec::new();
    let mut frame = |at, hp, boss_hp, fighting, defeated, hits| {
        let mut seen = seen(at, vec![being(YOU, hp), being(BOSS, boss_hp)]);
        seen.bars = vec![(BOSS.key, 1)];
        seen.fighting = fighting;
        seen.defeated = Some(defeated);
        let step = recorder.see(&seen, hits, 0);
        events.extend(step.events);
        step.ended
    };
    assert!(!frame(0, 500, 900, true, false, vec![]));
    assert!(!frame(
        60,
        1,
        900,
        true,
        false,
        vec![strike(59, YOU, 600, 1)]
    ));
    assert!(!frame(
        120,
        1,
        0,
        true,
        false,
        vec![strike(119, BOSS, 900, 0)]
    ));
    assert!(!frame(180, 1, 0, false, false, vec![]));
    assert!(frame(190, 1, 0, false, true, vec![]));
    let (marks, contacts) = crate::record::for_judging(&events);
    let verdict = attempt::judge(&marks, &contacts, Some(FailsOn::Death), false);
    assert_eq!(verdict.outcome(), attempt::Outcome::KilledAfterFailing);
    assert_eq!(verdict.kill_time, Some(2 * SECOND));
}
