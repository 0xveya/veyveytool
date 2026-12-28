//! The animations of goals that move an enemy without naming one: walking,
//! strafing, backing off, stepping and turning.
use crate::EnemyData;
use veyveytool_fight::{Outcome, Step};

/// Front, back, left and right since Bloodborne, then in the older games.
const WALK: [[u64; 4]; 2] = [[2000, 2001, 2002, 2003], [200, 201, 202, 203]];
const RUN: [u64; 2] = [2100, 500];
const STEP: [[u64; 4]; 2] = [[6000, 6001, 6002, 6003], [700, 701, 702, 703]];
/// 90° to the left and right, then 180°, as the behavior files name them:
/// `TurnBattle_Left90`.
const TURN: [[u64; 4]; 2] = [[5000, 5001, 5002, 5003], [602, 603, 604, 605]];

/// What `step` can play, of the animations the enemy `has`: either side for a
/// strafe, as the script leaves open which.
fn animations(step: &Step, has: impl Fn(u64) -> bool) -> Vec<u64> {
    let ways = |sets: [[u64; 4]; 2], ways: &[usize]| {
        let set = sets.into_iter().find(|set| set.iter().any(|id| has(*id)));
        let ids = set
            .into_iter()
            .flat_map(|set| ways.iter().map(move |way| set[*way]));
        ids.filter(|id| has(*id)).collect::<Vec<_>>()
    };
    let goal = match step {
        Step::Attack { anim, .. } => return vec![u64::from(*anim)],
        Step::Move {
            anim: Some(anim), ..
        } => {
            // A step by its new number in an older game.
            let (new, way) = (u64::from(*anim), (*anim as usize).wrapping_sub(6000));
            return if way < 4 && !has(new) {
                ways(STEP, &[way])
            } else {
                vec![new]
            };
        }
        Step::Approach { run_from, .. } => {
            let mut ids = ways(WALK, &[0]);
            if run_from.is_some_and(|from| from < 100.) {
                ids.extend(RUN.into_iter().find(|id| has(*id)));
            }
            return ids;
        }
        Step::Move { goal, anim: None } => goal.as_str(),
        _ => return Vec::new(),
    };
    let is = |parts: &[&str]| parts.iter().any(|part| goal.contains(part));
    if is(&["StepFront"]) {
        ways(STEP, &[0])
    } else if goal.ends_with("StepBack") {
        ways(STEP, &[1])
    } else if goal.ends_with("StepLR") {
        ways(STEP, &[2, 3])
    } else if is(&["StepSafety", "SpinStep", "StepBLR"]) {
        ways(STEP, &[1, 2, 3, 0])
    } else if is(&["SidewayMove", "SideWayMove", "WalkAround", "ApproachAround"]) {
        ways(WALK, &[2, 3])
    } else if is(&["LeaveTarget", "KeepDist"]) {
        ways(WALK, &[1])
    } else if is(&["Approach", "MoveToSomewhere"]) {
        ways(WALK, &[0])
    } else if is(&["TurnAround"]) {
        ways(TURN, &[2, 3])
    } else if is(&["Turn"]) {
        ways(TURN, &[0, 1])
    } else {
        Vec::new()
    }
}

/// Whether this animation is a step to one of the four sides.
pub fn is_step(animation: u64) -> bool {
    STEP.iter().flatten().any(|id| *id == animation)
}

/// Whether `step` only moves the enemy, by whichever number.
fn moves(step: &Step) -> bool {
    match step {
        Step::Attack { .. } => false,
        Step::Move {
            anim: Some(anim), ..
        } => is_step(u64::from(*anim)),
        _ => true,
    }
}

/// What `steps` play one after another, each to one side, but for the way to you.
fn in_order(steps: &[Step], has: impl Fn(u64) -> bool) -> Vec<u64> {
    let stays = |step: &&Step| !matches!(step, Step::Approach { .. });
    let first = |step| animations(step, &has).first().copied();
    steps.iter().filter(stays).filter_map(first).collect()
}

impl EnemyData {
    fn has_animation(&self, id: u64) -> bool {
        let mut animations = self.tae.iter().flat_map(|tae| &tae.animations);
        animations.any(|animation| animation.id == id)
    }

    /// What `step` can play: either side when the script leaves open which.
    pub fn step_plays(&self, step: &Step) -> Vec<u64> {
        animations(step, |id| self.has_animation(id))
    }

    /// The attacks of `outcome` in order, without how it moves.
    pub fn attack_plays(&self, outcome: &Outcome) -> Vec<u64> {
        let attacks = outcome.steps.iter().filter(|step| !moves(step));
        attacks.flat_map(|step| self.step_plays(step)).collect()
    }

    /// All of `outcome` in order, with the turns, strafes and steps between the
    /// attacks, each to one side. Only the way to you isn't in it.
    pub fn sequence(&self, outcome: &Outcome) -> Vec<u64> {
        let all = in_order(&outcome.steps, |id| self.has_animation(id));
        if all.is_empty() {
            return self.plays(outcome);
        }
        all
    }

    /// The attacks and steps of `outcome` in order, or how it moves when that
    /// is all it does.
    pub fn plays(&self, outcome: &Outcome) -> Vec<u64> {
        let of = |step: &Step| self.step_plays(step);
        let named = |step: &&Step| step.animation().is_some();
        let chain: Vec<u64> = outcome.steps.iter().filter(named).flat_map(of).collect();
        if !chain.is_empty() {
            return chain;
        }
        let mut moves: Vec<u64> = Vec::new();
        for id in outcome.steps.iter().flat_map(of) {
            if !moves.contains(&id) {
                moves.push(id);
            }
        }
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::{Step, animations, in_order, moves};

    fn goal(name: &str) -> Step {
        Step::from_goal(name, None, &[])
    }

    #[test]
    fn a_strafe_goes_either_way() {
        let step = goal("GOAL_COMMON_SidewayMove");
        let of = |has: &[u64]| animations(&step, |id| has.contains(&id));
        assert_eq!(of(&[2000, 2001, 2002, 2003]), [2002, 2003]);
        assert_eq!(of(&[200, 201, 202, 203]), [202, 203], "Dark Souls 1");
        assert!(of(&[3000]).is_empty(), "it can't walk");
    }

    #[test]
    fn a_turn_goes_either_way_and_around() {
        let of = |name: &str, has: &[u64]| animations(&goal(name), |id| has.contains(&id));
        let new = [5000, 5001, 5002, 5003];
        assert_eq!(of("GOAL_COMMON_Turn", &new), [5000, 5001]);
        assert_eq!(of("GOAL_COMMON_TurnAround", &new), [5002, 5003]);
        assert_eq!(of("GOAL_COMMON_Turn", &[602, 603, 604]), [602, 603]);
    }

    #[test]
    fn a_strafe_between_attacks_keeps_its_place() {
        let attack = |anim| Step::from_goal("GOAL_COMMON_ComboFinal", Some(anim), &[]);
        let approach = Step::Approach {
            stop: Some(3.),
            run_from: None,
            guard: None,
        };
        let strafe = goal("GOAL_COMMON_SidewayMove");
        let steps = [approach, attack(3000.), strafe, attack(3005.)];
        assert_eq!(in_order(&steps, |_| true), [3000, 2002, 3005]);
    }

    #[test]
    fn a_step_moves_and_an_attack_does_not() {
        let step = |anim| Step::from_goal("GOAL_COMMON_SpinStep", Some(anim), &[]);
        assert!(moves(&step(6001.)) && moves(&step(701.)));
        assert!(moves(&goal("GOAL_COMMON_Turn")));
        let attack = Step::from_goal("GOAL_COMMON_AttackTunableSpin", Some(3000.), &[]);
        assert!(!moves(&attack));
    }

    #[test]
    fn a_step_plays_the_number_its_game_has() {
        let back = Step::Move {
            goal: "StepSafety".into(),
            anim: Some(6001),
        };
        let of = |has: &[u64]| animations(&back, |id| has.contains(&id));
        assert_eq!(of(&[6001, 6002]), [6001]);
        assert_eq!(of(&[701, 702]), [701]);
    }

    #[test]
    fn an_approach_runs_only_when_the_script_lets_it() {
        let approach = |run_from| Step::Approach {
            stop: Some(3.),
            run_from,
            guard: None,
        };
        let of = |step| animations(&step, |id| [2000, 2100].contains(&id));
        assert_eq!(of(approach(Some(8.))), [2000, 2100]);
        assert_eq!(of(approach(None)), [2000]);
        assert_eq!(of(approach(Some(999.))), [2000]);
    }
}
