//! Which animations start the special effects a battle script waits for: the
//! signals its combo follow-ups react to.
use crate::{EnemyData, Flavor, Script};
use std::collections::{BTreeMap, BTreeSet};
use veyveytool_fight::Tree;

/// Animations of one set (`a002_003000`), by their number in the script.
const SET: u64 = 1_000_000;

/// The special effects every animation starts.
pub type Started = BTreeMap<u64, Vec<i64>>;

impl EnemyData {
    /// Play the enemy's own set of animations, for bosses that share a model
    /// and whose files don't say which is whose.
    pub(crate) fn use_own_set(&mut self) {
        let set = self.own_set();
        if let Some(tae) = &mut self.tae {
            if set > 0 {
                tae.shift(set * SET);
            }
            tae.fill_from_sets(SET);
        }
    }

    /// The set with the most of the moves the scripts ask for and of the
    /// signals they wait for. Many bosses change sets with their phases, so
    /// the first one only loses to a clearly better one.
    fn own_set(&self) -> u64 {
        const CLEARLY: usize = 2;
        let Some(tae) = &self.tae else {
            return 0;
        };
        if !matches!(tae.flavor, Flavor::Ds3 | Flavor::Sekiro) {
            return 0;
        }
        let moves: BTreeSet<u64> = (self.attacks().keys())
            .map(|id| u64::from(*id))
            .filter(|id| (3000..4000).contains(id))
            .collect();
        let started = self.started_effects();
        let watched = watched(&self.scripts);
        let mut found: BTreeMap<u64, usize> = BTreeMap::new();
        for animation in &tae.animations {
            if moves.contains(&(animation.id % SET)) {
                *found.entry(animation.id / SET).or_default() += 1;
            }
        }
        for (set, effects) in signals_by_set(&started, &watched) {
            *found.entry(set).or_default() += effects.len();
        }
        let first = found.get(&0).copied().unwrap_or(0);
        found
            .into_iter()
            .filter(|(set, count)| *set > 0 && *count >= first + CLEARLY)
            .max_by_key(|(set, count)| (*count, std::cmp::Reverse(*set)))
            .map_or(0, |(set, _)| set)
    }

    pub fn started_effects(&self) -> Started {
        let animations = self.tae.iter().flat_map(|tae| &tae.animations);
        let mut out = Started::new();
        for animation in animations {
            let known = out.entry(animation.id).or_default();
            for effect in self.effects_of(animation) {
                if !known.contains(&effect) {
                    known.push(effect);
                }
            }
        }
        out.retain(|_, effects| !effects.is_empty());
        out
    }

    /// The special effects one animation starts, each once.
    pub fn effects_of(&self, animation: &veyveytool_tae::Animation) -> Vec<i64> {
        // Dark Souls' scripts have no such follow-ups, and its events other
        // numbers.
        let known = (self.tae.as_ref())
            .is_some_and(|tae| matches!(tae.flavor, Flavor::Ds3 | Flavor::Sekiro));
        let mut out = Vec::new();
        for event in animation.events.iter().filter(|_| known) {
            if matches!(event.kind, 66 | 67 | 302 | 401)
                && let Some(effect) = event.param_i32(0).map(i64::from)
                && !out.contains(&effect)
            {
                out.push(effect);
            }
        }
        out
    }
}

/// Which of the `wanted` effects each set starts.
fn signals_by_set(started: &Started, wanted: &BTreeSet<i64>) -> BTreeMap<u64, BTreeSet<i64>> {
    let mut sets: BTreeMap<u64, BTreeSet<i64>> = BTreeMap::new();
    for (id, effects) in started {
        let effects = effects.iter().filter(|effect| wanted.contains(effect));
        sets.entry(id / SET).or_default().extend(effects);
    }
    sets
}

/// The effects the scripts watch for on the enemy itself.
fn watched(scripts: &[Script]) -> BTreeSet<i64> {
    let functions = scripts.iter().flat_map(|script| &script.functions);
    let statements = functions
        .flat_map(|function| &function.graph.blocks)
        .flat_map(|block| &block.stmts);
    statements
        .filter_map(|statement| {
            let (_, call) = statement
                .text
                .split_once("AddObserveSpecialEffectAttribute(")?;
            let (target, rest) = call.split_once(',')?;
            let effect = rest.split([')', ',']).next()?;
            (target.trim() == "TARGET_SELF").then(|| effect.trim().parse().ok())?
        })
        .collect()
}

/// `tree` with its follow-ups tied to the acts they come after.
///
/// Bosses that share a model may each have a set of animations: Margit's
/// are `a002`, Morgott's `a000`. The set that starts the most of the effects
/// this script reacts to is its own, with `a000` for what it lacks.
pub fn tie_follow_ups(tree: Tree, started: &Started) -> Tree {
    let wanted: BTreeSet<i64> = tree.combos.iter().map(|combo| combo.effect).collect();
    let own = (signals_by_set(started, &wanted).into_iter())
        .max_by_key(|(set, effects)| (effects.len(), std::cmp::Reverse(*set)))
        .map(|(set, _)| set);
    let own = own.unwrap_or(0);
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

    #[test]
    fn only_a_clearly_better_set_is_the_enemys_own() {
        let animation = |id| veyveytool_tae::Animation {
            id,
            motion: id,
            events: Vec::new(),
        };
        let sets = |animations: &[u64]| {
            let attack = |animation| crate::Attack {
                animation,
                goal: String::new(),
            };
            let mut data = EnemyData {
                goal_scripts: Default::default(),
                blows: Default::default(),
                enemy: crate::Enemy {
                    id: 1,
                    npc_param: None,
                    think_param: None,
                    behavior_variation: None,
                    chr: 6010,
                    names: Vec::new(),
                    alias: None,
                    boss: true,
                    battle_ids: Vec::new(),
                },
                scripts: vec![Script {
                    battle_id: 1,
                    binder: String::new(),
                    file: String::new(),
                    logic: false,
                    variant: None,
                    functions: Vec::new(),
                    lua: None,
                    acts: vec![crate::Act {
                        number: 1,
                        function: 0,
                        attacks: (3000..3004).map(attack).collect(),
                    }],
                    states: None,
                    code: None,
                    error: None,
                }],
                tae: Some(veyveytool_tae::Tae {
                    id: 0,
                    flavor: Flavor::Ds3,
                    animations: animations.iter().copied().map(animation).collect(),
                }),
                animations_from: None,
                parts: None,
                effects: vec![],
                radius: None,
                notes: Vec::new(),
            };
            data.use_own_set();
            [3000, 3001, 3002, 3003].map(|id| data.motion(id))
        };
        // One more is a phase with one more move.
        assert_eq!(
            sets(&[3000, 3001, 1_003_000, 1_003_001, 1_003_002]),
            [3000, 3001, 1_003_002, 3003]
        );
        assert_eq!(
            sets(&[3000, 3003, 1_003_000, 1_003_001, 1_003_002, 1_003_003]),
            [1_003_000, 1_003_001, 1_003_002, 1_003_003]
        );
    }
}
