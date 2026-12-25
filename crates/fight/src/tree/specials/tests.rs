use super::{Cause, Special};
use crate::tree::survey::tests::{activate, attack, tree};

#[test]
fn a_move_that_takes_over_is_told_with_its_cause() {
    let tree = tree(&[
        activate(
            "ai:HasSpecialEffectId(TARGET_ENE_0, 30)",
            "w[1], w[2] = 10, 90",
            "w[1], w[2] = 90, 10",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    let question = "HasSpecialEffectId(TARGET_ENE_0, 30)".to_owned();
    assert_eq!(
        tree.specials,
        [Special {
            cause: Cause::Answer(question, true),
            or: vec![],
            acts: vec![(2, 0.9)],
        }]
    );
    assert_eq!(tree.specials[0].cause.label(), "When you are down");
}

#[test]
fn moves_it_counts_are_told_by_their_number() {
    let tree = tree(&[
        activate(
            "4 < ai:GetNumber(5)",
            "w[1], w[2] = 0, 100, ai:SetNumber(5, ai:GetNumber(5) + 1)",
            "w[1], w[2] = 100, 0, ai:SetNumber(5, ai:GetNumber(5) + 1)",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    let [special] = &tree.specials[..] else {
        panic!("{:?}", tree.specials);
    };
    assert_eq!(special.acts, [(2, 1.)]);
    assert_eq!(special.cause.label(), "After 5 moves");
}

#[test]
fn memory_that_counts_nothing_keeps_its_number() {
    let tree = tree(&[
        activate(
            "ai:GetNumber(1) == 1",
            "w[1], w[2] = 0, 100",
            "w[1], w[2] = 100, 0",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    let labels: Vec<_> = tree.specials.iter().map(|s| s.cause.label()).collect();
    assert_eq!(labels, ["When #1 = 1"]);
}
