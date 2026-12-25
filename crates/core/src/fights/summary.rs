//! What the attempts list shows of a fight.
use anyhow::{Context, Result};
use veyveytool_fights::{
    Ticks,
    attempt::{self, Mark, Outcome, Verdict},
    contact::Contact,
    health::Health,
    record::{Category, Mode},
};
use veyveytool_games::{Game, eldenring};
use veyveytool_storage::Attempt;

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub verdict: Verdict,
    pub outcome: Outcome,
    /// When the first health bar appeared.
    pub start: Ticks,
    /// From then until it was over, without cutscenes.
    pub length: Ticks,
    /// From then until it failed, without cutscenes. `None` when it didn't.
    pub failed_after: Option<Ticks>,
    /// How much of all bosses' health was left at the end, from 0 to 1. `None`
    /// when it wasn't seen.
    pub boss_left: Option<f32>,
    /// The same when the attempt failed.
    pub boss_left_failed: Option<f32>,
    /// Contacts that count as the player being hit.
    pub hits: usize,
}

/// Whether bars tell the phases of this boss apart.
pub fn tells_phases_apart(game: &str, boss: &str) -> bool {
    game == crate::route::game_id(Game::EldenRing) && eldenring::fight::tells_phases_apart(boss)
}

/// Sums up attempts at one boss. An attempt that never reached one of its
/// bosses counts that one as untouched, when another attempt did reach it.
pub fn summarize(attempts: &[Attempt], categories: &[Category]) -> Result<Vec<Summary>> {
    let healths: Vec<Health> = attempts
        .iter()
        .map(|attempt| Health::new(&attempt.health))
        .collect();
    let whole = healths.iter().max_by_key(|health| health.count());
    attempts
        .iter()
        .zip(&healths)
        .map(|(attempt, health)| {
            let category = categories
                .iter()
                .find(|category| category.id == attempt.header.category)
                .context("An attempt has no category")?;
            Ok(sum_up(attempt, category, health, whole))
        })
        .collect()
}

fn sum_up(
    attempt: &Attempt,
    category: &Category,
    health: &Health,
    whole: Option<&Health>,
) -> Summary {
    let header = &attempt.header;
    let fails_on = (header.mode == Mode::Attempt).then_some(category.fails_on);
    let split = tells_phases_apart(&header.game, &header.boss);
    let verdict = attempt::judge(&attempt.marks, &attempt.contacts, fails_on, split);
    let over = verdict.over;
    let start = attempt
        .marks
        .iter()
        .find(|noted| matches!(noted.mark, Mark::Bar { .. }))
        .map_or(over, |noted| noted.at);
    let since_start = |at| attempt::played(&attempt.marks, start, at);
    Summary {
        outcome: verdict.outcome(),
        start,
        length: since_start(over),
        failed_after: verdict.failed.map(|(at, _)| since_start(at)),
        boss_left: if verdict.killed {
            Some(0.)
        } else {
            health.left(over, whole)
        },
        boss_left_failed: verdict.failed.and_then(|(at, _)| health.left(at, whole)),
        hits: attempt
            .contacts
            .iter()
            .filter(|(_, contact)| Contact::hits_player(contact))
            .count(),
        verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_fights::{
        attempt::{FailsOn, Noted},
        health::BossHealth,
        record::Header,
    };

    /// The player dies five seconds into a fight against two bosses.
    fn died() -> Attempt {
        let noted = |seconds: u64, mark| Noted {
            at: seconds * 10_000_000,
            mark,
        };
        Attempt {
            id: 1,
            number: 1,
            header: Header {
                game: "elden-ring".into(),
                boss: "npc-1".into(),
                boss_name: "Two of them".into(),
                category: 1,
                mode: Mode::Attempt,
                began_at: 0,
                game_version: String::new(),
            },
            complete: true,
            marks: vec![
                noted(0, Mark::Began),
                noted(3, Mark::Bar { thing: 1, name: 1 }),
                noted(3, Mark::Bar { thing: 2, name: 2 }),
                noted(4, Mark::Cutscene { on: true }),
                noted(6, Mark::Cutscene { on: false }),
                noted(8, Mark::PlayerDied),
                noted(11, Mark::PlayerLeft),
            ],
            contacts: Vec::new(),
            health: [(1, 3000, 0), (2, 1000, 750)]
                .map(|(thing, max, last)| BossHealth {
                    thing,
                    param: thing,
                    max,
                    changes: vec![(30_000_000, max), (60_000_000, last)],
                })
                .to_vec(),
            movement: None,
        }
    }

    #[test]
    fn a_death_shows_how_much_health_all_bosses_had_left() {
        let category = Category {
            id: 1,
            key: "normal".into(),
            name: "Normal".into(),
            fails_on: FailsOn::Death,
            rules: Vec::new(),
        };
        let category = std::slice::from_ref(&category);
        let mut attempts = [died()];
        let summary = summarize(&attempts, category).unwrap().remove(0);
        assert_eq!(summary.outcome, Outcome::Failed);
        assert_eq!(summary.boss_left, Some(750. / 4000.));
        // Five seconds, of which two were a cutscene.
        assert_eq!(summary.length, 30_000_000);
        assert_eq!(summary.failed_after, Some(30_000_000));
        attempts[0].header.mode = Mode::Practice;
        let summary = summarize(&attempts, category).unwrap().remove(0);
        assert_eq!(summary.outcome, Outcome::Abandoned, "practice never fails");
        assert_eq!(summary.boss_left_failed, None);
    }
}
