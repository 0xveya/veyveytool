use super::*;
use crate::contact::{PLAYER, contact};

/// Hundredths of a second, as the recordings below were noted down.
fn at(hundredths: u64) -> Ticks {
    hundredths * SECOND / 100
}

/// A game whose state changes at given times and is looked at in between too.
#[derive(Default)]
struct Script {
    now: Moment,
    watcher: Watcher,
    marks: Vec<Noted>,
}

impl Script {
    fn new() -> Self {
        let mut script = Self::default();
        script.now.player_hp = Some(1);
        script
    }
    fn then(&mut self, hundredths: u64, change: impl FnOnce(&mut Moment)) -> &mut Self {
        // Once right before, when nothing has changed yet.
        self.now.at = at(hundredths) - 1;
        self.marks.extend(self.watcher.see(&self.now));
        change(&mut self.now);
        self.now.at = at(hundredths);
        self.marks.extend(self.watcher.see(&self.now));
        self
    }
    fn judge(&self, fails_on: Option<FailsOn>) -> Verdict {
        judge(&self.marks, &[], fails_on)
    }
}

fn bar(thing: u32, name: i32, hp: i32) -> Bar {
    Bar {
        thing,
        name: Some(name),
        hp,
    }
}

/// Morgott, beaten, as recorded on 2026-12-24.
fn morgott() -> Script {
    let mut script = Script::new();
    script
        .then(78534, |now| now.fighting = true)
        .then(78592, |now| now.cutscene = true)
        .then(78927, |now| now.cutscene = false)
        .then(78984, |now| {
            now.bars = vec![bar(1, 902130002, 18242)];
            now.defeated = Some(false);
        })
        .then(94764, |now| now.bars = vec![bar(1, 902130003, 10000)])
        .then(134007, |now| now.bars[0].hp = 0)
        .then(134619, |now| {
            now.fighting = false;
            now.bars.clear();
        })
        .then(134633, |now| now.defeated = Some(true));
    script
}

#[test]
fn a_kill_is_timed_from_the_bar_to_the_last_health() {
    let script = morgott();
    assert!(!script.watcher.ongoing());
    let verdict = script.judge(Some(FailsOn::Death));
    assert_eq!(verdict.outcome(), Outcome::Killed);
    assert_eq!(verdict.kill_time, Some(at(134007 - 78984)));
    // He first does something a moment after his health bar appears.
    let begins = [(0, at(79000)), (1, at(94764))];
    let phases = phases(&script.marks, &begins, verdict.over);
    assert_eq!(
        phases,
        [(0, 78984, 94764), (1, 94764, 134007)].map(|(place, began, ends)| Phase {
            place,
            began: at(began),
            length: at(ends - began),
        })
    );
}

/// Beast Clergyman and Maliketh, left at 2,220 HP, as recorded on 2026-12-24.
#[test]
fn leaving_abandons_and_a_cutscene_between_phases_is_left_out() {
    let mut script = Script::new();
    script
        .then(1497, |now| now.fighting = true)
        .then(1798, |now| {
            now.bars = vec![bar(1, 902110000, 14883)];
            now.defeated = Some(false);
        })
        .then(37311, |now| now.cutscene = true)
        .then(37475, |now| now.bars = vec![bar(2, 902110001, 8000)])
        .then(37491, |now| now.cutscene = false)
        .then(76216, |now| now.fighting = false)
        .then(76228, |now| {
            now.player_hp = None;
            now.bars.clear();
        });
    assert!(!script.watcher.ongoing());
    let verdict = script.judge(Some(FailsOn::Death));
    assert_eq!(verdict.outcome(), Outcome::Abandoned);
    assert_eq!(verdict.kill_time, None);
    let begins = [(0, at(1798)), (1, at(37475))];
    let phases = phases(&script.marks, &begins, verdict.over);
    assert_eq!(phases[0].length, at(37311 - 1798));
    assert_eq!(phases[1].length, at(76228 - 37491));
}

#[test]
fn a_fight_the_game_never_marks_ends_after_a_moment() {
    let mut script = Script::new();
    script.now.defeated = Some(false);
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| now.bars[0].hp = 0)
        .then(400, |now| now.fighting = false);
    assert!(script.watcher.ongoing());
    script.then(700, |_| ());
    assert!(!script.watcher.ongoing());
    assert_eq!(script.judge(None).outcome(), Outcome::Abandoned);
}

#[test]
fn without_a_mark_to_wait_for_the_health_decides() {
    let mut script = Script::new();
    // It was beaten before.
    script.now.defeated = Some(true);
    script
        .then(100, |now| now.fighting = true)
        // The first form goes away with health left.
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| now.bars = vec![bar(2, 6, 100)])
        .then(400, |now| now.bars[0].hp = 0)
        .then(500, |now| now.fighting = false)
        .then(900, |_| ());
    assert_eq!(script.judge(None).outcome(), Outcome::Killed);
}

#[test]
fn leaving_one_of_two_bosses_alive_is_no_kill() {
    let mut script = Script::new();
    script.now.defeated = Some(true);
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| now.bars.push(bar(2, 5, 100)))
        .then(400, |now| now.bars[1].hp = 0)
        .then(500, |now| now.fighting = false)
        .then(510, |now| now.player_hp = None);
    assert_eq!(script.judge(None).outcome(), Outcome::Abandoned);
}

/// Nobody marks these fights, and in all of them the player dies after one of two bosses
/// fell, whatever they died of.
#[test]
fn dying_with_a_boss_left_is_no_kill() {
    for second in [200, 2000] {
        let mut script = Script::new();
        script
            .then(100, |now| now.fighting = true)
            .then(200, |now| now.bars = vec![bar(1, 5, 100)])
            .then(second, |now| now.bars.push(bar(2, 5, 100)))
            .then(3000, |now| now.bars[1].hp = 0)
            .then(4000, |now| now.player_hp = Some(0))
            .then(4100, |now| {
                now.fighting = false;
                now.bars.clear();
            })
            .then(4500, |_| ());
        let verdict = script.judge(Some(FailsOn::Death));
        assert_eq!(verdict.outcome(), Outcome::Failed, "{second}");
    }
}

/// Nobody marks these fights either.
#[test]
fn leaving_right_when_the_fight_stops_is_no_kill() {
    let ends = |left: u64| {
        let mut script = Script::new();
        script
            .then(100, |now| now.fighting = true)
            // The first form goes away with health left.
            .then(200, |now| now.bars = vec![bar(1, 5, 100)])
            .then(2000, |now| now.bars = vec![bar(2, 6, 100)])
            .then(3000, |now| now.bars[0].hp = 0)
            .then(3500, |now| now.fighting = false)
            .then(left, |now| now.player_hp = None);
        script.judge(None).outcome()
    };
    // While the boss changes its phase, and a while after it fell for good.
    assert_eq!(ends(3512), Outcome::Abandoned);
    assert_eq!(ends(3700), Outcome::Killed);
}

#[test]
fn a_fight_that_stops_for_a_new_phase_goes_on() {
    let mut script = Script::new();
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(1000, |now| now.bars[0].hp = 0)
        .then(1100, |now| now.fighting = false)
        .then(1200, |now| now.cutscene = true)
        .then(2200, |now| now.cutscene = false)
        .then(2300, |now| {
            now.fighting = true;
            now.bars = vec![bar(2, 6, 100)];
        });
    assert!(script.watcher.ongoing());
    assert_eq!(script.judge(None).outcome(), Outcome::Abandoned);
    script
        .then(3300, |now| now.bars[0].hp = 0)
        .then(3400, |now| now.fighting = false)
        .then(3800, |_| ());
    assert!(!script.watcher.ongoing());
    let verdict = script.judge(None);
    assert_eq!(verdict.outcome(), Outcome::Killed);
    assert_eq!(verdict.kill_time, Some(at(3300 - 200 - 1000)));
}

#[test]
fn a_boss_that_gets_up_again_is_timed_to_its_last_fall() {
    let mut script = Script::new();
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| {
            now.bars = vec![bar(1, 5, 100)];
            now.defeated = Some(false);
        })
        .then(300, |now| now.bars[0].hp = 0)
        .then(400, |now| now.bars[0].hp = 100)
        .then(900, |now| now.bars[0].hp = 0)
        .then(1000, |now| {
            now.fighting = false;
            now.defeated = Some(true);
        });
    assert_eq!(script.judge(None).kill_time, Some(at(700)));
}

#[test]
fn hits_fail_only_where_they_are_against_the_rules() {
    let marks = morgott().marks;
    let hit = (at(90000), contact(Some(1), PLAYER, 10));
    let deadly = (at(95000), contact(Some(1), PLAYER, 1000));
    let contacts = [hit, deadly.clone()];
    let judge = |contacts: &[_], rule| judge(&marks, contacts, rule);
    let no_hit = judge(&contacts, Some(FailsOn::Hit));
    assert_eq!(no_hit.failed, Some((at(90000), Cause::Contact(0))));
    assert_eq!(no_hit.outcome(), Outcome::KilledAfterFailing);
    // No Death kept the player alive, but it counts as a death.
    let normal = judge(&contacts, Some(FailsOn::Death));
    assert_eq!(normal.failed, Some((at(95000), Cause::Contact(1))));
    assert_eq!(judge(&contacts, None).outcome(), Outcome::Killed);
    // The boss was down already.
    let late = [(at(134100), deadly.1)];
    assert_eq!(judge(&late, Some(FailsOn::Hit)).failed, None);
}

#[test]
fn dying_after_the_boss_does_not_undo_the_kill() {
    // With and without a mark of the game to go by.
    for defeated in [Some(false), Some(true)] {
        let mut script = Script::new();
        script.now.defeated = defeated;
        script
            .then(100, |now| now.fighting = true)
            .then(200, |now| now.bars = vec![bar(1, 5, 100)])
            .then(300, |now| now.bars[0].hp = 0)
            .then(400, |now| now.player_hp = Some(0))
            .then(500, |now| {
                now.fighting = false;
                now.defeated = Some(true);
            })
            .then(900, |_| ());
        let verdict = script.judge(Some(FailsOn::Death));
        assert_eq!(verdict.outcome(), Outcome::Killed, "{defeated:?}");
        assert_eq!(verdict.kill_time, Some(at(100)));
    }
}

#[test]
fn a_boss_marked_before_the_fight_is_over_is_killed_once() {
    let mut script = Script::new();
    script.now.defeated = Some(false);
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| {
            now.bars[0].hp = 0;
            now.defeated = Some(true);
        })
        .then(400, |now| now.fighting = false)
        .then(900, |_| ());
    let count = |mark| {
        script
            .marks
            .iter()
            .filter(|noted| noted.mark == mark)
            .count()
    };
    assert_eq!((count(Mark::Began), count(Mark::Defeated)), (1, 1));
    assert_eq!(script.judge(None).kill_time, Some(at(100)));
}

#[test]
fn a_kill_without_its_start_has_no_time() {
    let mut script = Script::new();
    script.now.fighting = true;
    script.now.joined_late = true;
    script.now.defeated = Some(false);
    script
        .then(100, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| now.bars[0].hp = 0)
        .then(400, |now| {
            now.fighting = false;
            now.defeated = Some(true);
        });
    let verdict = script.judge(None);
    assert_eq!(
        (verdict.outcome(), verdict.kill_time),
        (Outcome::Killed, None)
    );
}

#[test]
fn a_fall_fails_without_blaming_an_attack() {
    let mut script = Script::new();
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(300, |now| now.player_hp = Some(0))
        .then(900, |now| {
            now.fighting = false;
            now.player_hp = None;
        });
    let verdict = script.judge(Some(FailsOn::Hit));
    assert_eq!(verdict.failed, Some((at(300), Cause::Death)));
    assert_eq!(verdict.outcome(), Outcome::Failed);
    // Lying dead until the game loads isn't part of the fight.
    assert_eq!(phases(&script.marks, &[], verdict.over)[0].length, at(100));
}

#[test]
fn stopping_the_recording_leaves_what_already_failed_as_failed() {
    let mut script = Script::new();
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)]);
    let end = script.watcher.interrupt(at(500));
    script.marks.extend(end);
    assert!(!script.watcher.ongoing());
    assert_eq!(script.judge(None).outcome(), Outcome::Abandoned);
    let hit = [(at(300), contact(Some(1), PLAYER, 10))];
    let failed = judge(&script.marks, &hit, Some(FailsOn::Hit));
    assert_eq!(failed.outcome(), Outcome::Failed);
}

/// Soldier of Godrick, beaten on 2026-12-25 by a character for whom the time of day
/// always stood still.
#[test]
fn a_cutscene_that_never_ends_is_none() {
    let mut script = Script::new();
    script.now.cutscene = true;
    script
        .then(100, |now| now.fighting = true)
        .then(102, |now| {
            now.bars = vec![bar(1, 904311000, 1846)];
            now.defeated = Some(false);
        })
        .then(5622, |now| now.bars[0].hp = 0)
        .then(6024, |now| {
            now.fighting = false;
            now.bars.clear();
            now.defeated = Some(true);
        });
    assert!(!script.watcher.ongoing());
    let verdict = script.judge(None);
    assert_eq!(verdict.outcome(), Outcome::Killed);
    assert_eq!(verdict.kill_time, Some(at(5622 - 102)));

    // Nor is it waited for its end when the game doesn't mark the boss.
    let mut script = Script::new();
    script.now.cutscene = true;
    script
        .then(100, |now| now.fighting = true)
        .then(102, |now| now.bars = vec![bar(1, 904311000, 1846)])
        .then(2000, |now| now.fighting = false)
        .then(2400, |_| ());
    assert!(!script.watcher.ongoing());
}

#[test]
fn a_cutscene_that_the_player_leaves_in_still_counts_as_one() {
    let mut script = Script::new();
    script
        .then(100, |now| now.fighting = true)
        .then(200, |now| now.bars = vec![bar(1, 5, 100)])
        .then(1000, |now| now.cutscene = true)
        .then(1500, |now| now.player_hp = None);
    assert_eq!(played(&script.marks, at(200), at(1500)), at(1000 - 200));
}
