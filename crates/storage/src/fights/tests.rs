use super::*;

use veyveytool_fights::record::{Setup, Tool};

const SECOND: Ticks = 10_000_000;

fn a_fight(boss: &str, began_at: i64) -> Header {
    Header {
        game: "er".into(),
        boss: boss.into(),
        boss_name: "Morgott".into(),
        category: 1,
        mode: Mode::Attempt,
        began_at,
        game_version: "2.7.2".into(),
        player: None,
    }
}

fn hit(attacker: Option<u32>, victim: u32) -> Contact {
    Contact {
        attacker,
        victim,
        attack: 2_130_050,
        player_table: attacker == Some(PLAYER),
        landed: true,
        damage: 1990,
        stamina_damage: 40,
        stagger: 7,
        hp_before: Some(1),
        caller: 0x445848,
        switches: 0x101,
        record: (0..=255).cycle().take(0x270).collect(),
    }
}

fn thing(number: u32, kind: Kind, owner: Option<u32>) -> Event {
    Event::Thing(Thing {
        number,
        kind,
        model: 2130 + number,
        param: 21_300_534,
        owner,
    })
}

fn hp(thing: u32, value: Value, now: i64) -> Event {
    Event::Changed {
        thing,
        value,
        detail: 0,
        now,
    }
}

fn setup(what: Setup, now: i64) -> Event {
    Event::Changed {
        thing: PLAYER,
        value: Value::Setup,
        detail: what as i64,
        now,
    }
}

fn tool(what: Tool, now: i64) -> Event {
    Event::Changed {
        thing: 1,
        value: Value::Tool,
        detail: what as i64,
        now,
    }
}

fn timed(events: impl IntoIterator<Item = Event>) -> Vec<Timed> {
    // Two events share each moment, so only the order they came in is certain.
    (0..)
        .zip(events)
        .map(|(i, event)| Timed {
            at: i / 2 * SECOND,
            event,
        })
        .collect()
}

#[test]
fn an_attempt_comes_back_as_it_was_added() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let effect = |detail, now| Event::Changed {
        thing: PLAYER,
        value: Value::Effect,
        detail,
        now,
    };
    let on_boss = |detail| Event::Changed {
        thing: 1,
        value: Value::Effect,
        detail,
        now: 1,
    };
    // One that could be a buff, and one that comes and goes with every step.
    let effects = [effect(7, 1), effect(7, 0)].into_iter();
    let effects = effects.chain((0..50).map(|turn| effect(8, 1 - turn % 2)));
    let all = [
        Event::Mark(Mark::Began),
        Event::Mark(Mark::JoinedLate),
        Event::Mark(Mark::CanBeMarked),
        thing(1, Kind::Boss, None),
        Event::Mark(Mark::Bar {
            thing: 1,
            name: 902_130_002,
        }),
        thing(2, Kind::Projectile, Some(1)),
        Event::Animation {
            thing: 1,
            id: -1,
            from: 0.25,
            length: 3.5,
            over: true,
        },
        Event::Contact(hit(Some(1), PLAYER)),
        Event::Contact(hit(None, PLAYER)),
        Event::Act {
            thing: 1,
            act: 14,
            distance: 1.5,
            angle: -0.5,
            memory: vec![1, 2, 3],
        },
        Event::Changed {
            thing: 1,
            value: Value::Buildup,
            detail: 3,
            now: -7,
        },
        hp(1, Value::Hp, 900),
        hp(PLAYER, Value::Hp, 400),
        // One that is asked for, and one that isn't.
        on_boss(16_208),
        on_boss(5025),
        hp(1, Value::Distance, 350),
        hp(1, Value::Angle, -500),
        hp(PLAYER, Value::Angle, 0),
        hp(PLAYER, Value::Stamina, 90),
        hp(1, Value::Stance, 8000),
        hp(PLAYER, Value::Stance, 5000),
        hp(PLAYER, Value::Equipment, 21_070_000),
        setup(Setup::RightWeapon, 1),
        setup(Setup::LeftWeapon, 2),
        setup(Setup::GreatRune, 1),
        setup(Setup::Level, 1),
        tool(Tool::ForcedAct, 14),
        tool(Tool::NoDeath, 1),
        Event::Missed { hits: 2, frames: 9 },
        Event::Mark(Mark::Cutscene { on: true }),
        Event::Mark(Mark::Cutscene { on: false }),
        Event::Mark(Mark::Down {
            thing: 1,
            down: true,
        }),
        Event::Mark(Mark::BarShown {
            thing: 1,
            shown: false,
        }),
        Event::Mark(Mark::PlayerDied),
        Event::Mark(Mark::Ended),
        Event::Mark(Mark::Defeated),
        Event::Mark(Mark::PlayerLeft),
        Event::Mark(Mark::Interrupted),
    ];
    let events = timed(all.into_iter().chain(effects));
    let id = fights.begin(&a_fight("11000800", 5)).unwrap().0;
    fights.add(id, 0, events[..6].to_vec()).unwrap();
    fights.add(id, 6, events[6..].to_vec()).unwrap();
    drop(fights);

    let fights = Fights::open(dir.path()).unwrap();
    assert_eq!(fights.events(id).unwrap(), events);
    let outline: Vec<Timed> = events
        .iter()
        .cloned()
        .filter_map(|mut timed| {
            match &mut timed.event {
                Event::Contact(contact) => contact.record.clear(),
                Event::Act { memory, .. } => memory.clear(),
                Event::Mark(_) | Event::Animation { .. } | Event::Missed { .. } => {}
                Event::Changed {
                    thing,
                    value,
                    detail,
                    ..
                } => match value {
                    Value::Distance | Value::Stamina | Value::Equipment => {}
                    Value::Hp | Value::Angle | Value::Stance | Value::Buildup
                        if *thing != PLAYER => {}
                    Value::Effect if [7, 16_208].contains(detail) => {}
                    Value::Setup if [13, 16, 17, 18].contains(detail) => {}
                    Value::Tool if [1, 12].contains(detail) => {}
                    _ => return None,
                },
                Event::Thing(thing) if thing.kind != Kind::Projectile => {}
                _ => return None,
            }
            Some(timed)
        })
        .collect();
    assert_eq!(fights.outline(id, &[16_208]).unwrap(), outline);
    let mut projectiles = events;
    projectiles.retain(|timed| timed.event == thing(2, Kind::Projectile, Some(1)));
    assert_eq!(fights.projectiles(id).unwrap(), projectiles);
    let listed = fights.attempts("er", "11000800").unwrap();
    assert_eq!(listed[0].header, a_fight("11000800", 5));
    assert!(!listed[0].complete, "it was never finished");
    assert_eq!(fights.setting("mode").unwrap(), None);
    for mode in ["practice", "attempt"] {
        fights.save_setting("mode", mode).unwrap();
        assert_eq!(fights.setting("mode").unwrap().as_deref(), Some(mode));
    }
    fights.finish(id).unwrap();
    fights.set_mode(id, Mode::Practice).unwrap();
    let listed = fights.attempts("er", "11000800").unwrap();
    assert!(listed[0].complete);
    assert_eq!(listed[0].header.mode, Mode::Practice);
}

#[test]
fn a_time_that_is_not_a_number_does_not_lose_what_comes_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let id = fights.begin(&a_fight("11000800", 5)).unwrap().0;
    let events = timed([
        Event::Animation {
            thing: 1,
            id: 3000,
            from: f32::NAN,
            length: 2.,
            over: false,
        },
        Event::Mark(Mark::Ended),
    ]);
    fights.add(id, 0, events).unwrap();
    assert_eq!(fights.events(id).unwrap().len(), 2);
}

#[test]
fn a_hit_that_arrived_late_is_read_where_it_belongs() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let id = fights.begin(&a_fight("11000800", 5)).unwrap().0;
    let events = [
        (1, Event::Mark(Mark::Began)),
        (3, Event::Mark(Mark::Ended)),
        (2, Event::Contact(hit(Some(1), PLAYER))),
        (3, Event::Mark(Mark::Defeated)),
    ];
    let events = events.map(|(at, event)| Timed { at, event });
    fights.add(id, 0, events.to_vec()).unwrap();
    let [began, ended, late, defeated] = events;
    assert_eq!(fights.events(id).unwrap(), [began, late, ended, defeated]);
}

#[test]
fn the_list_has_what_results_need_and_nothing_of_other_bosses() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let later = fights.begin(&a_fight("11000800", 20)).unwrap().0;
    let earlier = fights.begin(&a_fight("11000800", 10)).unwrap().0;
    let other = fights.begin(&a_fight("13000800", 30)).unwrap().0;
    for id in [later, earlier, other] {
        let events = timed([
            thing(PLAYER, Kind::Player, None),
            thing(1, Kind::Boss, None),
            hp(PLAYER, Value::Hp, 1),
            hp(1, Value::MaxHp, 10_000),
            hp(1, Value::Hp, 10_000),
            Event::Contact(hit(Some(PLAYER), 1)),
            hp(1, Value::Hp, 2220 + id),
            Event::Contact(hit(Some(1), PLAYER)),
            Event::Mark(Mark::Ended),
        ]);
        fights.add(id, 0, events).unwrap();
    }
    std::fs::write(fights.movement_path(earlier, 10), b"12345").unwrap();

    let listed = fights.attempts("er", "11000800").unwrap();
    assert_eq!(
        listed.iter().map(|a| a.id).collect::<Vec<_>>(),
        [earlier, later]
    );
    for attempt in &listed {
        let health = BossHealth {
            thing: 1,
            param: 21_300_534,
            max: 10_000,
            changes: vec![(2 * SECOND, 10_000), (3 * SECOND, 2220 + attempt.id)],
        };
        assert_eq!(attempt.health, [health]);
    }
    assert_eq!(listed[0].contacts.len(), 1, "only those with the player");
    assert_eq!(listed[0].marks.len(), 1);
    assert_eq!(listed[0].movement, Some(5));
    assert_eq!(listed[1].movement, None);
    let bosses = fights.bosses("er").unwrap();
    assert_eq!(
        bosses
            .iter()
            .map(|boss| (boss.key.as_str(), boss.attempts, boss.last))
            .collect::<Vec<_>>(),
        [("13000800", 1, 30), ("11000800", 2, 20)]
    );
}

#[test]
fn deleting_removes_the_file_even_when_it_is_in_use_at_first() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let ids = [1, 2, 3].map(|at| fights.begin(&a_fight("11000800", at)).unwrap().0);
    let paths = [0, 1, 2].map(|i| fights.movement_path(ids[i], i as i64 + 1));
    for id in ids {
        let events = timed([Event::Contact(hit(Some(1), PLAYER))]);
        fights.add(id, 0, events).unwrap();
    }
    std::fs::write(&paths[0], b"a").unwrap();
    std::fs::write(&paths[1], b"b").unwrap();
    // Can't be removed as a file, like one that Windows says is in use.
    std::fs::create_dir(&paths[2]).unwrap();

    fights.delete_movement(&ids[..1]).unwrap();
    assert!(!paths[0].exists());
    assert_eq!(fights.events(ids[0]).unwrap().len(), 1);

    fights.delete(&ids[2..]).unwrap();
    assert!(fights.events(ids[2]).unwrap().is_empty());
    std::fs::remove_dir(&paths[2]).unwrap();
    std::fs::write(&paths[2], b"c").unwrap();
    drop(fights);
    let fights = Fights::open(dir.path()).unwrap();
    assert!(!paths[2].exists());
    assert!(paths[1].exists(), "nobody deleted this one");
    let listed = fights.attempts("er", "11000800").unwrap();
    assert_eq!(listed.iter().map(|a| a.id).collect::<Vec<_>>(), ids[..2]);
    // Attempts keep their numbers, which count for each boss on its own.
    fights.delete(&ids[..1]).unwrap();
    let numbers = |boss: &str| {
        let listed = fights.attempts("er", boss).unwrap();
        listed.iter().map(|a| a.number).collect::<Vec<_>>()
    };
    assert_eq!(numbers("11000800"), [2]);
    assert_eq!(fights.begin(&a_fight("11000800", 9)).unwrap().1, 3);
    assert_eq!(fights.begin(&a_fight("13000800", 9)).unwrap().1, 1);
}

#[test]
fn a_category_changes_for_all_of_its_fights_and_goes_only_without_any() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let rules = [Rule::NoAow, Rule::NoRoll];
    let id = fights
        .save_category(None, "108 no roll", FailsOn::Death, &rules)
        .unwrap();
    let (fight, _) = fights
        .begin(&Header {
            category: id,
            ..a_fight("1", 1)
        })
        .unwrap();
    let saved = |id| {
        let all = fights.categories().unwrap();
        all.into_iter().find(|category| category.id == id).unwrap()
    };
    let before = saved(id);
    assert_eq!(before.rules, [Rule::NoRoll, Rule::NoAow]);
    fights
        .save_category(Some(id), "No roll", FailsOn::Hit, &[Rule::NoRoll])
        .unwrap();
    let wanted = Category {
        name: "No roll".into(),
        fails_on: FailsOn::Hit,
        rules: vec![Rule::NoRoll],
        ..before
    };
    assert_eq!(saved(id), wanted);
    assert_eq!(fights.category_sizes().unwrap(), HashMap::from([(id, 1)]));
    assert!(fights.delete_category(id).is_err());
    fights.set_category(fight, 1).unwrap();
    fights.delete_category(id).unwrap();
    // A fight that began meanwhile isn't lost.
    let late = Header {
        category: id,
        ..a_fight("1", 2)
    };
    fights.begin(&late).unwrap();
    let categories = fights.attempts("er", "1").unwrap();
    let categories: Vec<i64> = categories.iter().map(|one| one.header.category).collect();
    assert_eq!(categories, [1, 1]);
}

#[test]
fn what_was_worked_out_replaces_what_was_before_and_outlives_the_movement() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let (id, _) = fights.begin(&a_fight("1", 1)).unwrap();
    let (other, _) = fights.begin(&a_fight("1", 2)).unwrap();
    let swing = |from, gap| Passed {
        thing: 1,
        from,
        until: from + SECOND,
        animation: 1_003_028,
        attack: 2_130_050,
        gap,
        gap_to_all: 0.25,
        gap_undodged: 0.5,
        angle: -1.5,
    };
    let kept = || {
        let attempts = fights.attempts("er", "1").unwrap().into_iter();
        let kept = attempts.map(|one| (one.passed_by, one.passed));
        kept.collect::<Vec<_>>()
    };
    let never = (None, Vec::new());
    assert_eq!(kept(), [never.clone(), never.clone()]);
    let first = vec![swing(0, None), swing(SECOND, Some(-0.5))];
    fights.save_passed(id, 1, first).unwrap();
    let better = vec![swing(3, Some(1.5))];
    fights.save_passed(id, 2, better.clone()).unwrap();
    fights.delete_movement(&[id]).unwrap();
    assert_eq!(kept(), [(Some(2), better), never.clone()]);
    fights.delete(&[id, other]).unwrap();
    fights.save_passed(other, 2, vec![swing(0, None)]).unwrap();
    assert_eq!(kept(), []);
}

#[test]
fn attempts_are_found_by_the_save_they_are_from() {
    let dir = tempfile::tempdir().unwrap();
    let fights = Fights::open(dir.path()).unwrap();
    let begin = |boss: &str, at: i64, player: Option<Player>| {
        let header = Header {
            player,
            ..a_fight(boss, at)
        };
        fights.begin(&header).unwrap().0
    };
    let alva = |play_time| {
        let name = "Alva".to_owned();
        Some(Player { name, play_time })
    };
    let old = begin("a", 1, None);
    let [first, second, other] =
        [("a", 2, 5000), ("a", 3, 9000), ("b", 4, 9500)].map(|(b, at, t)| begin(b, at, alva(t)));
    let unplaced = fights.unplaced("er").unwrap();
    let ids: Vec<_> = unplaced.iter().map(|one| one.id).collect();
    assert_eq!(ids, [first, second, other]);
    assert_eq!(Some(unplaced[1].player.clone()), alva(9000));
    let place = |attempts: &[(i64, &str, &str)]| {
        let attempts = attempts.iter();
        let owned = attempts.map(|(id, key, name)| (*id, (*key).to_owned(), (*name).to_owned()));
        fights.place(owned.collect()).unwrap();
    };
    place(&[(first, "k", "Gate"), (second, "k", "Gate 2")]);
    assert_eq!(fights.unplaced("er").unwrap().len(), 1);
    // It was renamed since, and is still one.
    let saves = fights.saves().unwrap();
    assert_eq!(saves.len(), 1);
    assert_eq!((&*saves[0].key, &*saves[0].name), ("k", "Gate 2"));
    let attempts = fights.attempts("er", "a").unwrap();
    let from: Vec<_> = attempts.iter().map(|one| (one.id, one.save)).collect();
    let save = Some(saves[0].id);
    assert_eq!(from, [(old, None), (first, save), (second, save)]);
    let [fought] = &fights.fought_from().unwrap()[..] else {
        panic!("one boss");
    };
    assert_eq!((&*fought.boss, fought.attempts), ("a", 2));
    assert_eq!(Some(fought.save), save);
}
