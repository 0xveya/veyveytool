//! Recorded fights as JSON, for `veyveytool agent`.
use super::{Action, State, Status, summary};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use veyveytool_fights::{
    Ticks,
    attempt::Cause,
    record::{Event, Mode, Timed},
};
use veyveytool_games::Game;

/// What `record <game> …` is told to do. `None` only shows how it is going.
pub(crate) fn parse(value: Option<&str>) -> Result<Option<Action>> {
    Ok(match value {
        None | Some("") => None,
        Some("on") => Some(Action::Record(true)),
        Some("off") => Some(Action::Record(false)),
        Some("attempt") => Some(Action::Mode(Mode::Attempt)),
        Some("practice") => Some(Action::Mode(Mode::Practice)),
        Some("retry") => Some(Action::Retry),
        Some(other) => bail!("record {other}: use on, off, attempt, practice or retry"),
    })
}

fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Attempt => "attempt",
        Mode::Practice => "practice",
    }
}

fn seconds(ticks: Ticks) -> f64 {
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
    let boss = bosses
        .iter()
        .find(|boss| boss.key == wanted || boss.name.eq_ignore_ascii_case(wanted))
        .with_context(|| format!("No recorded fights against {wanted:?}"))?;
    let categories = fights.categories()?;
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
                "phases": verdict.phases.len(),
                "complete": attempt.complete,
                "movement_bytes": attempt.movement,
            }))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(json!({ "boss": boss.key, "name": boss.name, "attempts": attempts }))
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
