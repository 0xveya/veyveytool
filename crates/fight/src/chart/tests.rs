use super::*;
use veyveytool_luadec::{Block as LuaBlock, Exit as Jump, FunctionView, Graph, Stmt};

fn block(i: usize, statements: &[&str], exit: Jump) -> LuaBlock {
    LuaBlock {
        id: i,
        start: i * 4,
        end: i * 4 + 4,
        stmts: statements
            .iter()
            .map(|s| Stmt {
                text: s.to_string(),
                attacks: vec![],
            })
            .collect(),
        exit,
    }
}

fn branch(cond: &str, yes: usize, no: usize) -> Jump {
    Jump::Branch {
        cond: cond.to_owned(),
        yes,
        no,
    }
}

fn page(function: &str, blocks: Vec<LuaBlock>) -> FunctionView {
    FunctionView {
        name: function.into(),
        line: 3,
        depth: 1,
        params: vec![],
        graph: Graph { blocks },
        attacks: vec![],
    }
}

#[test]
fn shared_tail_changes_the_weight_on_each_path() {
    let chart = Chart::from_lua(&[page(
        "Goal.Activate",
        vec![
            block(
                0,
                &["d = ai:GetDist(TARGET_ENE_0)"],
                branch("3.00001 < d", 1, 3),
            ),
            block(1, &[], branch("ai:Unknown(17)", 2, 3)),
            block(2, &["w[1] = 9", "w[2] = 10"], Jump::Goto(4)),
            block(3, &["w[1] = 0"], Jump::Goto(4)),
            block(
                4,
                &[
                    "w[2] = 3",
                    "w[1] = SetCoolTime(ai, goal, 3210, 4, w[1], 1)",
                    "Common_Battle_Activate(ai, goal, w, f)",
                ],
                Jump::Return,
            ),
        ],
    )]);
    let p = &chart.pages[chart.neutral.unwrap()];
    let Exit::Branch {
        condition,
        yes: 2,
        no: 3,
        tests,
    } = &p.blocks[&0].exit
    else {
        panic!()
    };
    assert_eq!(tests.len(), 2);
    assert_eq!(
        condition.label(),
        "TARGET_ENE_0 distance > 3.00001 m and ai:Unknown(17)"
    );
    let pick = |path, cooling| {
        let mut w = Weights::default();
        for n in [0, path, 4] {
            w.apply(&p.blocks[&n], |_, _| cooling, |_| None);
        }
        w.odds()
    };
    assert!(pick(2, None).is_none());
    assert_eq!(pick(2, Some(false)).unwrap()[0].chance, 0.75);
    assert_eq!(pick(2, Some(true)).unwrap()[0].chance, 0.25);
    assert_eq!(pick(3, Some(true)).unwrap()[0].act, 2);
}

#[test]
fn a_global_watch_links_an_interrupt_to_its_animation() {
    let mut chart = Chart::from_lua(&[
        page(
            "Goal.Activate",
            vec![block(
                0,
                &["ai:AddObserveSpecialEffectAttribute(TARGET_SELF, 55)"],
                Jump::Return,
            )],
        ),
        page(
            "Goal.Interrupt",
            vec![
                block(
                    0,
                    &["r = ai:GetRandam_Int(1, 100)"],
                    branch("not ai:HasSpecialEffectId(TARGET_SELF, 55)", 1, 2),
                ),
                block(1, &[], branch("r < 60", 2, 3)),
                block(
                    2,
                    &["goal:AddSubGoal(GOAL_COMMON_ComboRepeat, 5, 3100, TARGET_ENE_0, 4, 0, 90)"],
                    Jump::Return,
                ),
                block(3, &[], Jump::Return),
            ],
        ),
    ]);
    chart.tie_signals(&[(2_003_001, vec![55])].into());
    assert_eq!(chart.signals[0].animations, [3001]);
    let b = chart.block(chart.signals[0].at).unwrap();
    let Exit::Branch {
        condition: Condition::Any(parts),
        ..
    } = &b.exit
    else {
        panic!()
    };
    assert!(matches!(parts[1], Condition::Random { percent: 59., .. }));
    let Action::Goal {
        animation: Some(3100),
        args,
        ..
    } = &chart.pages[1].blocks[&2].steps[0].action
    else {
        panic!()
    };
    assert_eq!(args.last().unwrap(), "90");
}

#[test]
fn cooldown_reads_its_argument_even_when_writing_another_act() {
    let chart = Chart::from_lua(&[page(
        "Goal.Activate",
        vec![block(
            0,
            &[
                "w[1] = 60",
                "w[2] = 5",
                "w[2] = SetCoolTime(ai, goal, 3210, 4, w[1], 0)",
                "Common_Battle_Activate(ai, goal, w, f)",
            ],
            Jump::Return,
        )],
    )]);
    let mut weights = Weights::default();
    weights.apply(&chart.pages[0].blocks[&0], |_, _| Some(false), |_| None);
    assert_eq!(weights.odds().unwrap()[1].chance, 0.5);
}

#[test]
fn inline_table_fields_keep_their_order() {
    let chart = Chart::from_lua(&[page(
        "Goal.Activate",
        vec![block(
            0,
            &[
                "Common_Battle_Activate(ai, goal, {[1] = 3, [1] = SetCoolTime(ai, goal, 3005, 5, {[1] = 3}[1], 1)}, {[1] = REGIST_FUNC(ai, goal, Boss_Act01)})",
            ],
            Jump::Return,
        )],
    )]);
    let mut weights = Weights::default();
    weights.apply(&chart.pages[0].blocks[&0], |_, _| Some(true), |_| None);
    assert_eq!(weights.values[&1], Some(1.));
    assert_eq!(weights.functions[&1], "Boss_Act01");
}

#[test]
fn a_second_question_about_a_roll_knows_the_first() {
    let chart = Chart::from_lua(&[page(
        "Goal.Activate",
        vec![
            block(
                0,
                &["r = ai:GetRandam_Int(1, 100)"],
                branch("r <= 30", 1, 2),
            ),
            block(1, &[], Jump::Return),
            block(2, &[], branch("r <= 65", 3, 4)),
            block(3, &["ai:SetNumber(0, 1)"], branch("r <= 20", 4, 5)),
            block(
                4,
                &["r = ai:GetRandam_Int(1, 100)"],
                branch("r <= 65", 5, 5),
            ),
            block(5, &[], Jump::Return),
        ],
    )]);
    let percent = |block| match &chart.pages[0].blocks[&block].exit {
        Exit::Branch {
            condition: Condition::Random { percent, .. },
            ..
        } => percent.round(),
        exit => panic!("{exit:?}"),
    };
    assert_eq!([0, 2, 3, 4].map(percent), [30., 50., 0., 65.]);
}
