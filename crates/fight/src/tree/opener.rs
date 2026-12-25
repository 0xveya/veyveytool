//! A fight that begins with one move: until that has put its effect on the
//! boss nothing else is picked, so the fight with the effect is the usual one.
use super::{First, State, Tree};
use crate::Step;
use std::collections::BTreeSet;

/// The effect whose presence on itself is all that `state` asks for.
fn effect_of(state: &State) -> Option<i64> {
    let [(question, true)] = &state.when[..] else {
        return None;
    };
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

/// The act a state consists of.
fn only_act(state: &State) -> Option<u32> {
    let always = (state.phases.iter()).all(|phase| {
        let mut ranges = phase.sides.iter().flat_map(|side| &side.ranges);
        phase.first.is_empty() && ranges.all(|range| range.none == 0. && range.acts.len() == 1)
    });
    let acts = acts(state);
    acts.first().copied().filter(|_| always && acts.len() == 1)
}

impl Tree {
    /// Makes the state its opener leads to the usual fight, now that the
    /// effects its attacks start are known.
    pub(super) fn after_its_opener(mut self) -> Self {
        let Some(act) = (self.states.first())
            .filter(|usual| usual.when.is_empty())
            .and_then(only_act)
        else {
            return self;
        };
        let plan = (self.acts.get(&act).into_iter()).flat_map(|node| &node.plan);
        let attacks: Vec<u32> = plan
            .flat_map(|outcome| &outcome.steps)
            .filter_map(Step::animation)
            .collect();
        let gives = |effect: i64| {
            let from = self.starts.get(&effect);
            from.is_some_and(|from| from.iter().any(|attack| attacks.contains(attack)))
        };
        let leads_to = |state: &State| {
            // Phases that are like the opener's are left out of a state.
            let whole = state.phases.first().is_some_and(|phase| phase.hp_to == 1.)
                && state.phases.last().is_some_and(|phase| phase.hp_from == 0.)
                && state
                    .phases
                    .windows(2)
                    .all(|two| two[0].hp_from == two[1].hp_to);
            whole && acts(state).len() > 1 && effect_of(state).is_some_and(gives)
        };
        let Some(next) = self.states.iter().position(leads_to) else {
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
