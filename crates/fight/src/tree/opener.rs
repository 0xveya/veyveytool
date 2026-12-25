//! A fight that begins with one move: until that has put its effect on the
//! boss it only gets into place for it, so the fight with the effect is the
//! usual one.
use super::{First, State, Tree};
use crate::Step;
use std::collections::BTreeSet;

/// The effect whose presence on itself is all that `state` asks for.
fn effect_of(state: &State) -> Option<i64> {
    let [(question, true)] = &state.when[..] else {
        return None;
    };
    own_effect(question)
}

/// The effect a question asks for on the boss itself.
pub(super) fn own_effect(question: &str) -> Option<i64> {
    let id = question.strip_prefix("HasSpecialEffectId(TARGET_SELF,")?;
    id.strip_suffix(')')?.trim().parse().ok()
}

fn acts(state: &State) -> BTreeSet<u32> {
    let sides = state.phases.iter().flat_map(|phase| &phase.sides);
    let ranges = sides.flat_map(|side| &side.ranges);
    ranges
        .flat_map(|range| range.acts.iter().map(|(act, _)| *act))
        .collect()
}

/// The act `usual` has besides those of `next`, if it always does it where it
/// can. An only act counts even if `next` has it too.
fn opener(usual: &State, next: &State) -> Option<u32> {
    let usually = acts(usual);
    let next = acts(next);
    let mut own = usually.iter().filter(|act| !next.contains(act));
    let act = match (own.next(), own.next()) {
        // In a later phase it's what begins the next one instead.
        (Some(act), None) if usually.len() == 1 || usual.phases.len() == 1 => *act,
        (None, _) if usually.len() == 1 => *usually.first()?,
        _ => return None,
    };
    let always = (usual.phases.iter()).all(|phase| {
        let mut ranges = phase.sides.iter().flat_map(|side| &side.ranges);
        phase.first.is_empty()
            && ranges.all(|range| {
                let has_it = range.acts.iter().any(|(other, _)| *other == act);
                range.none == 0. && (!has_it || range.acts.len() == 1)
            })
    });
    always.then_some(act)
}

impl Tree {
    /// Makes the state its opener leads to the usual fight, now that the
    /// effects its attacks start are known.
    pub(super) fn after_its_opener(mut self) -> Self {
        let Some(usual) = self.states.first().filter(|usual| usual.when.is_empty()) else {
            return self;
        };
        let gives = |act: u32, effect: i64| {
            let plan = (self.acts.get(&act).into_iter()).flat_map(|node| &node.plan);
            let steps = plan.flat_map(|outcome| &outcome.steps);
            let from = self.starts.get(&effect);
            from.is_some_and(|from| {
                (steps.filter_map(Step::animation)).any(|attack| from.contains(&attack))
            })
        };
        let leads_to = |state: &State| {
            // Phases that are like the opener's are left out of a state.
            let whole = state.phases.first().is_some_and(|phase| phase.hp_to == 1.)
                && state.phases.last().is_some_and(|phase| phase.hp_from == 0.)
                && state
                    .phases
                    .windows(2)
                    .all(|two| two[0].hp_from == two[1].hp_to);
            let act = opener(usual, state).filter(|_| whole && acts(state).len() > 1)?;
            gives(act, effect_of(state)?).then_some(act)
        };
        let next = (self.states.iter().enumerate().skip(1))
            .find_map(|(next, state)| Some((next, leads_to(state)?)));
        let Some((next, act)) = next else {
            return self;
        };
        let mut usual = self.states.remove(next);
        let until = usual.when.pop();
        usual.phases[0].first.insert(
            0,
            First {
                act: Some(act),
                steps: Vec::new(),
                until,
            },
        );
        self.states[0] = usual;
        for combo in &mut self.combos {
            for (state, phase) in &mut combo.places {
                (*state, *phase) = match *state {
                    0 => (0, 0),
                    state if state == next => (0, *phase),
                    state if state > next => (state - 1, *phase),
                    state => (state, *phase),
                };
            }
            combo.places.sort_unstable();
            combo.places.dedup();
        }
        self
    }
}
