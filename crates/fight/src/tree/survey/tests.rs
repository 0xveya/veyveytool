use crate::{Fight, Situation, Step, Tree, human};
use veyveytool_luadec::{Block, Exit, FunctionView, Graph, Stmt};

/// A function of the given blocks: their statements and where they lead.
fn function(name: &str, blocks: &[(&[&str], Exit)]) -> FunctionView {
    let blocks = blocks
        .iter()
        .enumerate()
        .map(|(id, (stmts, exit))| Block {
            id,
            start: id,
            end: id + 1,
            stmts: stmts
                .iter()
                .map(|s| Stmt {
                    text: (*s).to_owned(),
                    attacks: Vec::new(),
                })
                .collect(),
            exit: exit.clone(),
        })
        .collect();
    FunctionView {
        name: name.into(),
        params: Vec::new(),
        line: 0,
        depth: 1,
        graph: Graph { blocks },
        attacks: Vec::new(),
    }
}

/// An `Activate` that sets one line of weights when `cond` holds and
/// another when it does not.
fn activate(cond: &str, yes: &str, no: &str) -> FunctionView {
    let branch = Exit::Branch {
        cond: cond.into(),
        yes: 1,
        no: 2,
    };
    function(
        "Boss_Activate",
        &[
            (
                &[
                    "f[1] = REGIST_FUNC(ai, goal, Boss_Act01)",
                    "f[2] = REGIST_FUNC(ai, goal, Boss_Act02)",
                    "w[1] = 0",
                ],
                branch,
            ),
            (&[yes], Exit::Goto(3)),
            (&[no], Exit::Goto(3)),
            (
                &["Common_Battle_Activate(ai, goal, w, f, after, d)"],
                Exit::Return,
            ),
        ],
    )
}

fn act(number: u32, stmts: &[&str]) -> FunctionView {
    function(&format!("Boss_Act{number:02}"), &[(stmts, Exit::Return)])
}

fn attack(number: u32, animation: u32) -> FunctionView {
    let text = format!("goal:AddSubGoal(GOAL_COMMON_Attack, 10, {animation}, TARGET_ENE_0)");
    act(number, &[&text])
}

fn tree(functions: &[FunctionView]) -> Tree {
    Fight::new(functions).tree(&Situation::default())
}

/// `from-to: acts` of every range on every side of every phase.
fn outline(tree: &Tree, state: usize) -> Vec<String> {
    let mut out = Vec::new();
    for phase in &tree.states[state].phases {
        for side in &phase.sides {
            for range in &side.ranges {
                let acts: Vec<u32> = range.acts.iter().map(|(act, _)| *act).collect();
                out.push(format!(
                    "{} | {} | {} | {acts:?}",
                    phase.label(),
                    side.degrees(),
                    range.label()
                ));
            }
        }
    }
    out
}

#[test]
fn distance_splits_where_the_script_compares_it() {
    let tree = tree(&[
        activate(
            "ai:GetDist(TARGET_ENE_0) <= 3.3",
            "w[1] = 100",
            "w[2] = 100",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    assert_eq!(
        outline(&tree, 0),
        [
            "Whole fight | all around | distance < 3.3 | [1]",
            "Whole fight | all around | 3.3 ≤ distance | [2]",
        ]
    );
    assert_eq!(tree.act_for_animation(3001), Some(2));
    assert!(tree.opener.is_none() && !tree.incomplete);
    assert!(tree.states[0].when.is_none());
}

#[test]
fn hp_phases_change_at_the_exact_value() {
    let tree = tree(&[
        activate(
            "ai:GetHpRate(TARGET_SELF) <= 0.62",
            "w[1] = 100",
            "w[2] = 100",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    assert_eq!(
        outline(&tree, 0),
        [
            "HP > 62% | all around | Any distance | [2]",
            "HP ≤ 62% | all around | Any distance | [1]",
        ]
    );
}

#[test]
fn sides_group_the_directions_that_pick_the_same() {
    let tree = tree(&[
        activate(
            "ai:IsInsideTarget(TARGET_ENE_0, AI_DIR_TYPE_B, 90)",
            "w[1] = 100",
            "w[2] = 100",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    assert_eq!(
        outline(&tree, 0),
        [
            "Whole fight | 225°–135° | Any distance | [2]",
            "Whole fight | 135°–225° | Any distance | [1]",
        ]
    );
}

#[test]
fn an_opener_is_picked_once_and_left_out_of_the_tree() {
    let tree = tree(&[
        activate("ai:GetNumber(5) == 0", "w[1] = 100", "w[2] = 100"),
        act(
            1,
            &[
                "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0)",
                "ai:SetNumber(5, 1)",
            ],
        ),
        attack(2, 3001),
    ]);
    assert_eq!(tree.opener, Some(1));
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [2]"]
    );
    // The opener keeps its own entry, with what it leads to.
    assert_eq!(tree.acts[&1].sets, [(5, 1.0)].into());
    assert_eq!(tree.acts[&1].next, [(2, 1.0)]);
    assert!(tree.acts[&2].next.is_empty());
}

#[test]
fn a_fight_that_waits_for_an_effect_gets_a_state_for_it() {
    let tree = tree(&[
        activate(
            "ai:HasSpecialEffectId(TARGET_SELF, 500)",
            "w[1] = 100",
            "w[2] = 0",
        ),
        attack(1, 3000),
    ]);
    assert_eq!(tree.states.len(), 1);
    assert_eq!(
        tree.states[0].when,
        Some(("HasSpecialEffectId(TARGET_SELF, 500)".into(), true))
    );
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [1]"]
    );
}

#[test]
fn assumed_timers_are_listed_for_toggling() {
    let tree = tree(&[
        activate("ai:IsFinishTimer(3)", "w[1] = 50", "w[3] = 100"),
        attack(1, 3000),
    ]);
    // With the timer still running it picks something else: a state.
    assert_eq!(
        tree.states[0].when,
        Some(("IsFinishTimer(3)".into(), false))
    );
    assert!(tree.assumptions.is_empty());
    let same = self::tree(&[
        activate("ai:IsFinishTimer(3)", "w[1], w[2] = 50, 50", "w[1] = 100"),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    assert_eq!(same.states.len(), 1);
    assert_eq!(
        same.assumptions,
        [("IsFinishTimer(3)".to_owned(), true)].into()
    );
}

#[test]
fn a_question_nobody_can_answer_is_not_quietly_a_yes() {
    // However the script asks, the usual moves are the ones for "no", and
    // the question is there to answer differently.
    for (cond, yes, no) in [
        ("ai:IsInsideTargetRegion(TARGET_ENE_0, 1012743)", 90, 10),
        (
            "ai:IsInsideTargetRegion(TARGET_ENE_0, 1012743) == true",
            90,
            10,
        ),
        (
            "ai:IsInsideTargetRegion(TARGET_ENE_0, 1012743) == false",
            10,
            90,
        ),
        ("not ai:IsInsideTargetRegion(TARGET_ENE_0, 1012743)", 10, 90),
    ] {
        let line = |second: u32| format!("w[1], w[2] = {}, {second}", 100 - second);
        let fight = Fight::new(&[
            activate(cond, &line(yes), &line(no)),
            attack(1, 3000),
            attack(2, 3001),
        ]);
        let chance = |sit: &Situation| fight.odds(sit).acts[0].act;
        let usual = Situation::default();
        assert_eq!(chance(&usual), 1, "{cond}");
        let question = "IsInsideTargetRegion(TARGET_ENE_0, 1012743)";
        assert_eq!(
            fight.tree(&usual).assumptions,
            [(question.to_owned(), false)].into(),
            "{cond}"
        );
        let there = Situation {
            flags: [(question.to_owned(), true)].into(),
            ..usual
        };
        assert_eq!(chance(&there), 2, "{cond}");
    }
}

#[test]
fn there_is_room_and_no_event_unless_told_otherwise() {
    for (cond, question, text) in [
        (
            "SpaceCheck(ai, goal, 180, 3)",
            "SpaceCheck(180, 3)",
            "there is room for 3 m at 180°",
        ),
        (
            "ai:GetEventRequest() ~= 10",
            "GetEventRequest() ~= 10",
            "an event request is not 10",
        ),
        (
            "20 <= ai:GetAttackPassedTime(3017)",
            "GetAttackPassedTime(3017) >= 20",
            "the time since attack 3017 ≥ 20",
        ),
    ] {
        let tree = tree(&[
            activate(cond, "w[1], w[2] = 90, 10", "w[1], w[2] = 10, 90"),
            attack(1, 3000),
            attack(2, 3001),
        ]);
        assert_eq!(
            tree.states[0].phases[0].sides[0].ranges[0].acts[0].0, 1,
            "{cond}"
        );
        assert_eq!(tree.assumptions, [(question.to_owned(), true)].into());
        assert_eq!(human::question(question), text);
    }
}

#[test]
fn combos_split_by_distance_and_chain() {
    let interrupt = function(
        "Boss_Interrupt",
        &[
            (
                &[],
                Exit::Branch {
                    cond: "ai:HasSpecialEffectId(TARGET_SELF, 77)".into(),
                    yes: 1,
                    no: 4,
                },
            ),
            (
                &[],
                Exit::Branch {
                    cond: "ai:GetDist(TARGET_ENE_0) <= 5".into(),
                    yes: 2,
                    no: 3,
                },
            ),
            (
                &[
                    "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3010, TARGET_ENE_0)",
                    "ai:AddObserveSpecialEffectAttribute(TARGET_SELF, 78)",
                ],
                Exit::Return,
            ),
            (&[], Exit::Return),
            (
                &["goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3020, TARGET_ENE_0)"],
                Exit::Return,
            ),
        ],
    );
    let tree = tree(&[
        activate("ai:GetHpRate(TARGET_SELF) > 0", "w[1] = 100", "w[1] = 100"),
        act(
            1,
            &[
                "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0)",
                "ai:AddObserveSpecialEffectAttribute(TARGET_SELF, 77)",
            ],
        ),
        interrupt,
    ]);
    assert_eq!(tree.acts[&1].observes, [77]);
    let effects: Vec<i64> = tree.combos.iter().map(|c| c.effect).collect();
    assert_eq!(effects, [77, 78], "78 is only watched by the first combo");
    let ranges = &tree.combos[0].ranges;
    assert_eq!(ranges[0].label(), "distance < 5");
    assert_eq!(
        ranges[0].outcomes[0].steps[0].animation(),
        Some(3010),
        "{ranges:?}"
    );
    assert_eq!(ranges[1].label(), "5 ≤ distance");
    assert!(ranges[1].outcomes[0].steps.is_empty());
    let chained = &tree.combos[1].ranges;
    assert_eq!(chained.len(), 1);
    assert!(matches!(
        chained[0].outcomes[0].steps[..],
        [Step::Attack { anim: 3020, .. }]
    ));
}

#[test]
fn a_script_without_an_activate_gives_an_empty_tree() {
    let tree = tree(&[]);
    assert!(tree.acts.is_empty() && tree.combos.is_empty());
    assert_eq!(tree.states.len(), 1);
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | []"]
    );
}
