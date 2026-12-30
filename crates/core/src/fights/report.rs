//! Recorded fights as JSON, for `veyveytool agent`.
use super::{
    State, Status,
    attacks::doubts,
    book::{self, Book},
    cast, summary,
};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use veyveytool_fights::{
    Ticks,
    attempt::{self, Cause, Verdict},
    record::{Event, Mode, Timed, for_judging},
    share::Share,
};
use veyveytool_games::Game;
use veyveytool_storage::{Fights, FoughtBoss};

fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Attempt => "attempt",
        Mode::Practice => "practice",
    }
}

pub fn seconds(ticks: Ticks) -> f64 {
    // To the millisecond, which is far finer than a frame.
    (ticks as f64 / 10_000.).round() / 1000.
}

pub(crate) fn status(status: &Status) -> Value {
    let (state, boss) = match &status.state {
        State::Off => ("off", None),
        State::NoGame => ("no game", None),
        State::Waiting => ("waiting", None),
        State::Recording { boss, .. } => ("recording", boss.as_ref()),
    };
    json!({
        "state": state,
        "boss": boss,
        "mode": mode(status.mode),
        "problem": status.problem(),
        "saved": status.saved.as_ref().map(|saved| json!({
            "id": saved.id,
            "number": saved.number,
            "boss": saved.boss_name,
        })),
    })
}

/// The bosses that were fought, or every attempt at one of them.
pub(crate) fn list(game: Game, boss: Option<&str>) -> Result<Value> {
    let game = crate::route::game_id(game);
    let Some(fights) = veyveytool_storage::fights_if_any()? else {
        return Ok(json!({ "bosses": [] }));
    };
    let bosses = fights.bosses(game)?;
    let Some(wanted) = boss else {
        let bosses: Vec<_> = bosses
            .iter()
            .map(|boss| json!({ "boss": boss.key, "name": boss.name, "attempts": boss.attempts }))
            .collect();
        return Ok(json!({ "bosses": bosses }));
    };
    let boss = find(&bosses, wanted)?;
    let categories = fights.categories()?;
    let cast = cast::of(game, &boss.key);
    let names = cast.phases();
    let signs = cast.effects();
    let phases = |id, verdict: &Verdict| -> Result<Vec<Value>> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let events = fights.outline(id, &signs)?;
        let begins = cast::begins(&cast, &events);
        let phases = attempt::phases(&for_judging(&events).0, &begins, verdict.over);
        let named = phases
            .iter()
            .map(|phase| json!({ "name": names[phase.place], "length": seconds(phase.length) }));
        Ok(named.collect())
    };
    let attempts = fights.attempts(game, &boss.key)?;
    let attempts = attempts
        .iter()
        .zip(summary::summarize(&attempts, &categories)?)
        .map(|(attempt, summary)| {
            let category = categories
                .iter()
                .find(|category| category.id == attempt.header.category)
                .context("An attempt has no category")?;
            let verdict = &summary.verdict;
            Ok(json!({
                "id": attempt.id,
                "number": attempt.number,
                "began_at": attempt.header.began_at,
                "mode": mode(attempt.header.mode),
                "category": category.name,
                "outcome": format!("{:?}", summary.outcome),
                "length": seconds(summary.length),
                "kill_time": verdict.kill_time.map(seconds),
                "failed_at": verdict.failed.map(|(at, _)| seconds(at)),
                "failed_by": verdict.failed.map(|(_, cause)| match cause {
                    Cause::Contact(which) => json!({ "contact": which }),
                    Cause::Death => json!("death"),
                }),
                "boss_left": summary.boss_left,
                "boss_left_failed": summary.boss_left_failed,
                "hits": summary.hits,
                "phases": phases(attempt.id, verdict)?,
                "complete": attempt.complete,
                "movement_bytes": attempt.movement,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({ "boss": boss.key, "name": boss.name, "attempts": attempts }))
}

fn find<'a>(bosses: &'a [FoughtBoss], wanted: &str) -> Result<&'a FoughtBoss> {
    let mut bosses = bosses.iter();
    bosses
        .find(|boss| boss.key == wanted || boss.name.eq_ignore_ascii_case(wanted))
        .with_context(|| format!("No recorded fights against {wanted:?}"))
}

/// Where the calculated distances of a boss's swings and the recorded hits disagree.
pub(crate) fn gaps(game: Game, boss: &str) -> Result<Value> {
    let (_, book) = book(game, boss)?;
    Ok(disagreements(&book))
}

/// Every recorded fight against a boss, by its key or name.
pub fn book(game: Game, boss: &str) -> Result<(&'static Fights, Book)> {
    let game = crate::route::game_id(game);
    let fights = veyveytool_storage::fights_if_any()?.context("No fights were recorded")?;
    let bosses = fights.bosses(game)?;
    let boss = find(&bosses, boss)?;
    let book = book::load(fights, game, Some(&boss.key), None, None)?;
    Ok((fights, book))
}

fn disagreements(book: &Book) -> Value {
    let doubtful = doubts::doubtful(book.entries.iter());
    let mut unclear = Vec::new();
    // How many swings each animation of each form has, and how many of them are unclear.
    let mut attacks: BTreeMap<(u32, u32), Share> = BTreeMap::new();
    for entry in &book.entries {
        let params: HashMap<u32, u32> = entry.story.bosses().collect();
        for stroke in entry.strokes.iter() {
            let param = params.get(&stroke.thing).copied().unwrap_or_default();
            let share = attacks.entry((param, stroke.animation)).or_default();
            share.add(!stroke.is_clear());
            if !stroke.is_clear() {
                unclear.push(json!({
                    "fight": entry.id,
                    "at": seconds(stroke.from),
                    "param": param,
                    "animation": stroke.animation,
                    "attacks": stroke.attacks,
                    "hit": stroke.hit,
                    "gap": stroke.gap,
                    "gap_to_all": stroke.gap_to_all,
                }));
            }
        }
    }
    let attacks = attacks.into_iter().filter(|(_, share)| share.some > 0);
    let attacks = attacks.map(|(of, share)| {
        json!({
            "param": of.0,
            "animation": of.1,
            "swings": share.all,
            "unclear": share.some,
            "left_out": doubtful.contains(&of),
        })
    });
    json!({
        "boss": book.boss.as_ref().map(|boss| &boss.name),
        "swings": book.entries.iter().map(|entry| entry.strokes.len()).sum::<usize>(),
        "unmeasured_fights": book.entries.iter().filter(|entry| entry.is_unmeasured).count(),
        "attacks": attacks.collect::<Vec<_>>(),
        "unclear": unclear,
    })
}

/// Everything noted in one attempt, in order.
pub(crate) fn timeline(id: i64) -> Result<Value> {
    let events = veyveytool_storage::fights_if_any()?
        .context("No fights were recorded")?
        .events(id)?;
    anyhow::ensure!(!events.is_empty(), "No recorded fight has the number {id}");
    let events: Vec<_> = events.iter().map(event).collect();
    Ok(json!({ "id": id, "events": events }))
}

fn event(Timed { at, event }: &Timed) -> Value {
    let (kind, mut about) = match event {
        Event::Mark(mark) => ("mark", json!({ "mark": format!("{mark:?}") })),
        Event::Thing(thing) => (
            "thing",
            json!({
                "thing": thing.number,
                "kind": format!("{:?}", thing.kind),
                "model": thing.model,
                "param": thing.param,
                "owner": thing.owner,
            }),
        ),
        Event::Animation {
            thing,
            id,
            from,
            length,
            over,
        } => (
            "animation",
            json!({ "thing": thing, "id": id, "from": from, "length": length, "over": over }),
        ),
        Event::Contact(contact) => (
            "contact",
            json!({
                "attacker": contact.attacker,
                "victim": contact.victim,
                "attack": contact.attack,
                "landed": contact.landed,
                "damage": contact.damage,
                "stamina_damage": contact.stamina_damage,
                "stagger": contact.stagger,
                "hp_before": contact.hp_before,
            }),
        ),
        Event::Act {
            thing,
            act,
            distance,
            angle,
            ..
        } => (
            "act",
            json!({ "thing": thing, "act": act, "distance": distance, "angle": angle }),
        ),
        Event::Changed {
            thing,
            value,
            detail,
            now,
        } => (
            "changed",
            json!({ "thing": thing, "value": format!("{value:?}"), "detail": detail, "now": now }),
        ),
        Event::Missed { hits, frames } => ("missed", json!({ "hits": hits, "frames": frames })),
    };
    about["event"] = json!(kind);
    about["at"] = json!(seconds(*at));
    about
}
