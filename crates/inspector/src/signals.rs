//! Which animations start the special effects a battle script waits for: the
//! signals its combo follow-ups react to.
use crate::{EnemyData, Flavor};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_fight::Tree;

/// Animations of one set (`a002_003000`), by their number in the script.
const SET: u64 = 1_000_000;

/// The special effects every animation starts.
pub type Started = BTreeMap<u64, Vec<i64>>;

impl EnemyData {
    pub fn started_effects(&self) -> Started {
        let mut out = Started::new();
        let Some(tae) = &self.tae else {
            return out;
        };
        // Dark Souls' scripts have no such follow-ups, and its events other
        // numbers.
        if !matches!(tae.flavor, Flavor::Ds3 | Flavor::Sekiro) {
            return out;
        }
        for animation in &tae.animations {
            for event in &animation.events {
                if matches!(event.kind, 66 | 67 | 302 | 401)
                    && let Some(effect) = event.param_i32(0)
                {
                    let effects = out.entry(animation.id).or_default();
                    if !effects.contains(&i64::from(effect)) {
                        effects.push(effect.into());
                    }
                }
            }
        }
        out
    }
}

/// `tree` with its follow-ups tied to the acts they come after.
///
/// Bosses that share a model may each have a set of animations: Margit's
/// are `a002`, Morgott's `a000`. The set that starts the most of the effects
/// this script reacts to is its own, with `a000` for what it lacks.
pub fn tie_follow_ups(tree: Tree, started: &Started) -> Tree {
    let wanted: BTreeSet<i64> = tree.combos.iter().map(|combo| combo.effect).collect();
    let sets: BTreeSet<u64> = started.keys().map(|id| id / SET).collect();
    let own = sets.into_iter().max_by_key(|set| {
        let effects: BTreeSet<i64> = started
            .iter()
            .filter(|(id, _)| *id / SET == *set)
            .flat_map(|(_, effects)| effects.iter().copied())
            .filter(|effect| wanted.contains(effect))
            .collect();
        (effects.len(), std::cmp::Reverse(*set))
    });
    let Some(own) = own else {
        return tree;
    };
    let mut signals: BTreeMap<u32, Vec<i64>> = BTreeMap::new();
    for set in [0, own] {
        for (id, effects) in started.iter().filter(|(id, _)| *id / SET == set) {
            signals.insert((id % SET) as u32, effects.clone());
        }
    }
    tree.with_signals(&signals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_fight::Combo;

    #[test]
    fn bosses_that_share_a_model_keep_their_own_animations() {
        let started: Started = [
            (3000, vec![5025]),
            (3013, vec![16226]),
            (3014, vec![16220]),
            (20009, vec![16219]),
            (2_003_000, vec![5025, 16213]),
            (2_003_014, vec![5031]),
        ]
        .into();
        let signals = |effects: &[i64]| {
            let combo = |effect: &i64| Combo {
                places: vec![(0, 0)],
                effect: *effect,
                sides: Vec::new(),
            };
            let tree = Tree {
                combos: effects.iter().map(combo).collect(),
                ..Default::default()
            };
            tie_follow_ups(tree, &started).signals
        };
        let margit = signals(&[5025, 5031, 16213, 16219]);
        assert_eq!(margit[&3014], [5031]);
        assert_eq!(margit[&3000], [5025, 16213]);
        assert_eq!(margit[&20009], [16219]);
        let morgott = signals(&[5025, 16220, 16226]);
        assert_eq!(morgott[&3014], [16220]);
        assert_eq!(morgott[&3000], [5025]);
    }
}
