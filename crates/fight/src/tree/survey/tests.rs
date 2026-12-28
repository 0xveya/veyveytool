use crate::{ComboSide, Fight, First, Situation, Step, Tree, human};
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
pub(in crate::tree) fn activate(cond: &str, yes: &str, no: &str) -> FunctionView {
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

pub(in crate::tree) fn attack(number: u32, animation: u32) -> FunctionView {
    let text = format!("goal:AddSubGoal(GOAL_COMMON_Attack, 10, {animation}, TARGET_ENE_0)");
    act(number, &[&text])
}

pub(in crate::tree) fn tree(functions: &[FunctionView]) -> Tree {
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
            "Whole fight | all around | Under 3.3 m | [1]",
            "Whole fight | all around | Over 3.3 m | [2]",
        ]
    );
    assert_eq!(tree.act_for_animation(3001), Some(2));
    assert!(tree.states[0].phases[0].first.is_empty() && !tree.incomplete);
    assert!(tree.states[0].when.is_empty());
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
            "Above 62% HP | all around | Any distance | [2]",
            "Below 62% HP | all around | Any distance | [1]",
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
fn an_act_that_steps_left_or_right_knows_both() {
    let step = |anim| {
        let step = format!("goal:AddSubGoal(GOAL_COMMON_SpinStep, 5, {anim}, TARGET_ENE_0, 0)");
        [step]
    };
    let (left, right) = (step(6002), step(6003));
    let sides = Exit::Branch {
        cond: "ai:IsInsideTarget(TARGET_ENE_0, AI_DIR_TYPE_R, 180)".into(),
        yes: 1,
        no: 2,
    };
    let tree = tree(&[
        activate("ai:GetNumber(5) == 0", "w[1] = 100", "w[1] = 100"),
        function(
            "Boss_Act01",
            &[
                (&[], sides),
                (&[&left[0]], Exit::Return),
                (&[&right[0]], Exit::Return),
            ],
        ),
    ]);
    let act = &tree.acts[&1];
    let steps = act.plan.iter().chain(&act.elsewhere);
    let mut steps: Vec<_> = steps
        .filter_map(|outcome| outcome.steps[0].animation())
        .collect();
    steps.sort_unstable();
    assert_eq!(steps, [6002, 6003]);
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
    let first = &tree.states[0].phases[0].first;
    assert_eq!(first[..], [once(1)]);
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [2]"]
    );
    // The opener keeps its own entry, with what it leads to.
    assert_eq!(tree.acts[&1].sets, [(5, 1.0)].into());
    assert_eq!(tree.acts[&1].next, [(2, 1.0)]);
    assert!(tree.acts[&2].next.is_empty());
}

/// An act it remembers it has done.
fn once(act: u32) -> First {
    First {
        act: Some(act),
        steps: Vec::new(),
        until: None,
    }
}

/// An `Activate` that tries `cases` in order: the first condition that
/// holds sets its weights, the last line is for when none does.
fn cases(cases: &[(&str, &str)], otherwise: &str) -> FunctionView {
    let last = cases.len() * 2 + 1;
    let mut blocks: Vec<(Vec<&str>, Exit)> = Vec::new();
    for (index, (cond, weights)) in cases.iter().enumerate() {
        let branch = Exit::Branch {
            cond: (*cond).into(),
            yes: index * 2 + 1,
            no: index * 2 + 2,
        };
        blocks.push((Vec::new(), branch));
        blocks.push((vec![weights], Exit::Goto(last)));
    }
    blocks.push((vec![otherwise], Exit::Goto(last)));
    let pick = "Common_Battle_Activate(ai, goal, w, f, after, d)";
    blocks.push((vec![pick], Exit::Return));
    let blocks: Vec<(&[&str], Exit)> = blocks
        .iter()
        .map(|(stmts, exit)| (&stmts[..], exit.clone()))
        .collect();
    function("Boss_Activate", &blocks)
}

const HURT: &str =
    "ai:GetHpRate(TARGET_SELF) <= 0.8 and not ai:HasSpecialEffectId(TARGET_SELF, 5020)";

#[test]
fn what_it_does_once_does_not_hide_the_rest_of_the_fight() {
    // Like Morgott: walks up once, then has a move that starts a phase.
    let tree = tree(&[
        cases(
            &[
                (
                    "ai:GetNumber(7) == 0",
                    "w[4], x = 90000, ai:SetNumber(7, 1)",
                ),
                (HURT, "w[3], w[1] = 10000000, 10"),
                ("ai:GetHpRate(TARGET_SELF) <= 0.8", "w[1], w[2] = 50, 50"),
            ],
            "w[1] = 100",
        ),
        attack(1, 3000),
        attack(2, 3001),
        attack(3, 3002),
        attack(4, 3003),
    ]);
    assert_eq!(
        outline(&tree, 0),
        [
            "Above 80% HP | all around | Any distance | [1]",
            "Below 80% HP | all around | Any distance | [1, 2]",
        ]
    );
    let phases = &tree.states[0].phases;
    assert_eq!(phases[0].first[..], [once(4)]);
    let [first] = &phases[1].first[..] else {
        panic!("{:?}", phases[1].first);
    };
    assert_eq!(first.act, Some(3));
    assert_eq!(first.label(), "First, until it has special effect 5020");
    assert_eq!(tree.acts.keys().copied().collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert_eq!(tree.states.len(), 1);
}

#[test]
fn an_opener_may_take_several_rounds() {
    let again = "w[1], x = 100, ai:SetNumber(5, ai:GetNumber(5) + 1)";
    let tree = tree(&[
        cases(&[("ai:GetNumber(5) <= 1", again)], "w[2], w[3] = 50, 50"),
        attack(1, 3000),
        attack(2, 3001),
        attack(3, 3002),
    ]);
    assert_eq!(tree.states[0].phases[0].first[..], [once(1)]);
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [2, 3]"]
    );
}

#[test]
fn openers_that_come_around_again_are_listed_once() {
    let tree = tree(&[
        cases(
            &[
                ("ai:GetNumber(1) == 0", "w[1], x = 100, ai:SetNumber(1, 1)"),
                ("ai:GetNumber(1) == 1", "w[2], x = 100, ai:SetNumber(1, 2)"),
            ],
            "w[3], x = 100, ai:SetNumber(1, 0)",
        ),
        attack(1, 3000),
        attack(2, 3001),
        attack(3, 3002),
    ]);
    assert_eq!(
        tree.states[0].phases[0].first[..],
        [once(1), once(2), once(3)]
    );
}

#[test]
fn a_phase_may_begin_with_an_attack_that_is_no_act() {
    // Like Midir at half health, and Friede's effect for a new form.
    let attack_only = "goal:AddSubGoal(GOAL_COMMON_ComboTunable, 20, 3014, TARGET_ENE_0)";
    let effect = |id: u32| format!("ai:HasSpecialEffectId(TARGET_SELF, {id})");
    let hurt = format!("ai:GetHpRate(TARGET_SELF) < 0.5 and not {}", effect(16581));
    let form = format!("{} and not {}", effect(5407), effect(5020));
    let mut activate = cases(
        &[
            (&hurt, attack_only),
            (&form, "w[41] = 100"),
            (&effect(5407), "w[42], w[43] = 50, 50"),
            (&effect(16582), "w[44] = 100"),
        ],
        "w[1] = 100",
    );
    // The attack comes without a pick.
    activate.graph.blocks[1].exit = Exit::Return;
    let tree = tree(&[
        activate,
        attack(1, 3000),
        attack(41, 3041),
        attack(42, 3042),
        attack(43, 3043),
        attack(44, 3044),
    ]);
    let begins = |state: usize, phase: usize| -> Vec<String> {
        let first = &tree.states[state].phases[phase].first;
        let text = |f: &First| format!("{}: {}", f.label(), f.describe());
        first.iter().map(text).collect()
    };
    assert_eq!(
        begins(0, 1),
        ["First, until it has special effect 16581: ComboTunable 3014"]
    );
    // An effect that leads to another form is no end of what it does now.
    let states: Vec<(String, Vec<String>)> = (1..tree.states.len())
        .map(|state| (tree.states[state].label(), outline(&tree, state)))
        .collect();
    let line = |hp: &str, acts: &str| format!("{hp} | all around | Any distance | {acts}");
    let both = |acts| vec![line("Above 50% HP", acts), line("Below 50% HP", acts)];
    let expected = [
        ("16582", both("[44]")),
        ("5407", both("[41]")),
        ("5407 and it has special effect 5020", both("[42, 43]")),
    ];
    assert_eq!(states.len(), expected.len(), "{states:#?}");
    for ((label, lines), (effect, acts)) in states.iter().zip(&expected) {
        assert_eq!(*label, format!("When it has special effect {effect}"));
        assert_eq!(lines, acts, "{label}");
        assert!(begins(1, 0).is_empty());
    }
}

#[test]
fn an_act_it_always_picks_is_no_opener() {
    let tree = tree(&[
        activate("ai:GetNumber(9) == 5", "w[2] = 100", "w[1] = 100"),
        act(1, &["ai:SetNumber(9, ai:GetNumber(9) + 0)"]),
    ]);
    assert!(tree.states[0].phases[0].first.is_empty());
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [1]"]
    );
}

#[test]
fn answers_that_reveal_moves_become_states_next_to_the_usual_fight() {
    // Like the Taurus Demon's tower: two questions, the second only asked
    // when the first is a yes.
    let tower = "ai:IsInsideTargetRegion(TARGET_ENE_0, 12)";
    let boss = "ai:IsInsideTargetRegion(TARGET_SELF, 13)";
    let both = format!("{tower} and {boss}");
    let tree = tree(&[
        cases(
            &[
                (&both, "w[9] = 100"),
                ("ai:IsTargetGuard(TARGET_ENE_0)", "w[1], w[3] = 50, 50"),
                ("ai:IsFinishTimer(2) == false", "w[1], w[2] = 20, 80"),
            ],
            "w[1], w[2] = 50, 50",
        ),
        attack(1, 3000),
        attack(2, 3001),
        attack(3, 3002),
        attack(9, 3008),
    ]);
    let labels: Vec<String> = tree.states.iter().map(|state| state.label()).collect();
    assert_eq!(
        labels,
        [
            "Usually",
            "When you are guarding",
            "When you are in region 12 and it is in region 13",
        ]
    );
    for (state, acts) in [(0, "[1, 2]"), (1, "[1, 3]"), (2, "[9]")] {
        let line = format!("Whole fight | all around | Any distance | {acts}");
        assert_eq!(outline(&tree, state), [line]);
    }
    // It only shifts the odds: a toggle, not a tree of its own.
    let toggles: Vec<&String> = tree.assumptions.keys().collect();
    assert_eq!(toggles, ["IsFinishTimer(2)"]);
}

#[test]
fn a_state_only_repeats_the_phases_that_differ() {
    let tree = tree(&[
        cases(
            &[
                (
                    "ai:GetHpRate(TARGET_SELF) <= 0.5 and ai:IsTargetGuard(TARGET_ENE_0)",
                    "w[3], w[2] = 50, 50",
                ),
                ("ai:GetHpRate(TARGET_SELF) <= 0.5", "w[2] = 100"),
            ],
            "w[1] = 100",
        ),
        attack(1, 3000),
        attack(2, 3001),
        attack(3, 3002),
    ]);
    assert_eq!(outline(&tree, 0).len(), 2);
    assert_eq!(
        outline(&tree, 1),
        ["Below 50% HP | all around | Any distance | [2, 3]"]
    );
    assert_eq!(tree.places_label(&[(0, 0), (0, 1), (1, 0)]), None);
    assert_eq!(
        tree.places_label(&[(0, 1), (1, 0)]).as_deref(),
        Some("Usually · Below 50% HP / When you are guarding")
    );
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
        [("HasSpecialEffectId(TARGET_SELF, 500)".into(), true)]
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
    assert_eq!(tree.states[1].when, [("IsFinishTimer(3)".into(), false)]);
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
    assert!(tree.combos[0].sides[0].is_all_around());
    let ranges = &tree.combos[0].sides[0].ranges;
    assert_eq!(ranges[0].label(), "Under 5 m");
    assert_eq!(
        ranges[0].outcomes[0].steps[0].animation(),
        Some(3010),
        "{ranges:?}"
    );
    assert_eq!(ranges[1].label(), "Over 5 m");
    assert!(ranges[1].outcomes[0].steps.is_empty());
    let chained = &tree.combos[1].sides[0].ranges;
    assert_eq!(chained.len(), 1);
    assert!(matches!(
        chained[0].outcomes[0].steps[..],
        [Step::Attack { anim: 3020, .. }]
    ));
}

/// An `Interrupt` that returns after the first of `cases` that holds.
fn interrupt(cases: &[(&str, &str)]) -> FunctionView {
    let last = cases.len() * 2;
    let mut blocks: Vec<(Vec<&str>, Exit)> = Vec::new();
    for (index, (cond, does)) in cases.iter().enumerate() {
        let branch = Exit::Branch {
            cond: (*cond).into(),
            yes: index * 2 + 1,
            no: if index + 1 == cases.len() {
                last
            } else {
                index * 2 + 2
            },
        };
        blocks.push((Vec::new(), branch));
        blocks.push((vec![does], Exit::Return));
    }
    blocks.push((Vec::new(), Exit::Return));
    let blocks: Vec<(&[&str], Exit)> = blocks
        .iter()
        .map(|(stmts, exit)| (&stmts[..], exit.clone()))
        .collect();
    function("Boss_Interrupt", &blocks)
}

#[test]
fn follow_ups_watched_for_from_the_start_belong_to_the_animation_that_starts_them() {
    let started = "ai:IsInterupt(INTERUPT_ActivateSpecialEffect) and ai:GetSpecialEffectActivateInterruptType(0) == 5026";
    let other = "ai:IsInterupt(INTERUPT_ActivateSpecialEffect) and ai:GetSpecialEffectActivateInterruptId(5027)";
    let behind = format!("{other} and ai:IsInsideTarget(TARGET_ENE_0, AI_DIR_TYPE_B, 180)");
    let tree = tree(&[
        cases(
            &[],
            "w[1], w[2], x, y = 50, 50, ai:AddObserveSpecialEffectAttribute(TARGET_SELF, 5026), ai:AddObserveSpecialEffectAttribute(TARGET_SELF, 5027)",
        ),
        attack(1, 3000),
        attack(2, 3001),
        attack(20, 3020),
        interrupt(&[
            (
                "ai:IsInterupt(INTERUPT_Damaged)",
                "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 666, TARGET_ENE_0)",
            ),
            (started, "Boss_Act20(ai, goal, paramTbl)"),
            (
                &behind,
                "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3021, TARGET_ENE_0)",
            ),
            (other, "ai:Replaning()"),
        ]),
    ]);
    // Which act they come after is not in the script.
    assert_eq!(tree.watches, [5026, 5027]);
    assert!(tree.acts.values().all(|act| act.observes.is_empty()));
    let combo = |effect: i64| tree.combos.iter().find(|c| c.effect == effect).unwrap();
    let does = |side: &ComboSide| -> Vec<String> {
        let steps = side
            .ranges
            .iter()
            .flat_map(|r| &r.outcomes)
            .flat_map(|o| &o.steps);
        steps.map(Step::describe).collect()
    };
    // The act it calls by name is what follows.
    let [all] = &combo(5026).sides[..] else {
        panic!("{:?}", combo(5026).sides);
    };
    assert_eq!(does(all), ["Attack 3020"]);
    let sides: Vec<(String, Vec<String>)> = combo(5027)
        .sides
        .iter()
        .map(|side| (side.label(), does(side)))
        .collect();
    assert_eq!(
        sides,
        [
            ("Front".to_owned(), vec!["Picks a new act".to_owned()]),
            ("Behind".to_owned(), vec!["Attack 3021".to_owned()]),
        ]
    );

    let signals = [(3000, vec![5026, 9]), (3020, vec![5027]), (3001, vec![9])].into();
    let tree = tree.with_signals(&signals);
    assert_eq!(tree.acts[&1].observes, [5026]);
    assert!(tree.acts[&2].observes.is_empty());
    assert_eq!(tree.follow_effects(1), [5026]);
    assert!(tree.follow_effects(2).is_empty());
    assert_eq!(tree.started_by(&[3020]), [5027]);
    let [after] = &tree.follow_ups(&[5026], 0.5)[..] else {
        panic!("{:?}", tree.follow_ups(&[5026], 0.5));
    };
    assert_eq!(after.states, [0]);
    assert!(after.sides[0].contains(90.) && after.sides[0].ranges[0].contains(3.));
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

#[test]
fn a_place_is_in_one_side_one_range_and_one_phase() {
    use crate::tree::{Phase, Range, Side};
    let side = |spans| Side {
        spans,
        ranges: vec![],
    };
    let front = side(vec![(315., 45.)]);
    assert!(front.contains(0.) && front.contains(315.) && front.contains(44.));
    assert!(!front.contains(45.) && !front.contains(180.));
    assert!(side(vec![(0., 360.)]).contains(359.9));
    let range = |from, to| Range {
        from,
        to,
        acts: vec![],
        none: 0.,
        idle: None,
    };
    assert!(range(0., Some(5.)).contains(4.9) && !range(0., Some(5.)).contains(5.));
    assert!(range(5., None).contains(5.));
    let phase = |hp_from, hp_to| Phase {
        hp_from,
        hp_to,
        first: vec![],
        sides: vec![],
    };
    assert!(phase(1., 1.).contains(1.) && !phase(1., 1.).contains(0.99));
    assert!(phase(0.65, 1.).contains(1.) && !phase(0.65, 1.).contains(0.65));
    assert!(phase(0., 0.65).contains(0.65) && phase(0., 0.65).contains(0.));
}

#[test]
fn a_fight_starts_with_the_effects_the_boss_starts_with() {
    // Like the Godskin Noble, who trades one effect for the next.
    let effect = |id: u32| format!("ai:HasSpecialEffectId(TARGET_SELF, {id})");
    let fight = Fight::new(&[
        cases(
            &[
                (&effect(15501), "w[2] = 100"),
                (&effect(15500), "w[1] = 100"),
            ],
            "x = 0",
        ),
        attack(1, 3000),
        attack(2, 3001),
    ]);
    let tree = fight.tree(&Situation {
        effects: [15500].into(),
        ..Situation::default()
    });
    let labels: Vec<String> = tree.states.iter().map(|state| state.label()).collect();
    assert_eq!(
        labels,
        ["Usually", "When it has special effect 15501"],
        "{tree:#?}"
    );
    assert_eq!(
        outline(&tree, 0),
        ["Whole fight | all around | Any distance | [1]"]
    );
}

#[test]
fn a_phase_shows_even_if_a_later_one_has_all_of_its_acts() {
    // Like the Tree Sentinel, who dashes at you once, and gets all of his
    // attacks only later.
    let effect = |id: u32| format!("ai:HasSpecialEffectId(TARGET_SELF, {id})");
    let behind = "ai:IsInsideTargetCustom(TARGET_SELF, TARGET_ENE_0, AI_DIR_TYPE_B, 90, 180, 100)";
    let attacks = (1..=6).map(|act| attack(act, 3000 + act));
    let sources: Vec<FunctionView> = [cases(
        &[
            (
                &effect(13771),
                "w[1], w[2], w[3], w[4], w[5] = 20, 20, 20, 20, 20",
            ),
            (&effect(13770), "w[1], w[2], w[3], w[4] = 25, 25, 25, 25"),
            (behind, "w[4] = 100"),
        ],
        "w[6] = 100",
    )]
    .into_iter()
    .chain(attacks)
    .collect();
    let labels = |tree: &Tree| -> Vec<String> {
        let labels = tree.states.iter().map(|state| state.label());
        labels.collect()
    };
    let late = "When it has special effect 13771";
    let early = "When it has special effect 13770";
    assert_eq!(labels(&tree(&sources)), ["Usually", early, late]);
    let tree = tree(&sources).with_signals(&[(3006, vec![13770])].into());
    assert_eq!(labels(&tree), ["Usually", late]);
    let usual = &tree.states[0].phases[0];
    assert_eq!(usual.first[0].act, Some(6));
    assert_eq!(usual.sides[0].ranges[0].acts.len(), 4);
}

#[test]
fn the_fight_after_its_opener_is_the_usual_one() {
    // Like Midra, who has nothing but one move until that gives him an effect.
    let effect = "ai:HasSpecialEffectId(TARGET_SELF, 20010260)";
    let fight = || {
        tree(&[
            cases(&[(effect, "w[1], w[2] = 50, 50")], "w[8] = 100"),
            attack(1, 3000),
            attack(2, 3001),
            attack(8, 3009),
        ])
    };
    let labels =
        |tree: &Tree| -> Vec<String> { tree.states.iter().map(|state| state.label()).collect() };
    let apart = ["Usually", "When it has special effect 20010260"];
    assert_eq!(labels(&fight()), apart);
    // Another animation gives it: a phase of its own.
    let other = fight().with_signals(&[(3020, vec![20_010_260])].into());
    assert_eq!(labels(&other), apart);
    let own = fight().with_signals(&[(3009, vec![20_010_260])].into());
    assert_eq!(labels(&own), ["Usually"]);
    assert_eq!(
        outline(&own, 0),
        ["Whole fight | all around | Any distance | [1, 2]"]
    );
    let [first] = &own.states[0].phases[0].first[..] else {
        panic!("{own:#?}");
    };
    assert_eq!(first.act, Some(8));
    assert_eq!(first.label(), "First, until it has special effect 20010260");
}
