use super::*;

#[test]
fn finds_attacks() {
    veyveytool_arena::scratch_small(|arena| {
        let none = arena.map::<String, f64>();
        let a = attacks_of_in(
            "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000, TARGET_ENE_0, DIST_Middle, 0)",
            &none,
            arena,
        );
        assert_eq!(
            a,
            vec![Attack {
                animation: 3000,
                goal: "GOAL_COMMON_Attack".into()
            }]
        );
        assert!(
            attacks_of_in(
                "goal:AddSubGoal(GOAL_COMMON_ApproachTarget, 5, TARGET_ENE_0, 2, TARGET_SELF, false, -1)",
                &none,
                arena
            )
            .is_empty()
        );
        let mut values = arena.map::<String, f64>();
        values.insert("AttID".to_owned(), 3005.0);
        let b = attacks_of_in(
            "Approach_and_Attack_Act(ai, goal, AppDist, DashDist, Odds_Guard, AttID, AttDist)",
            &values,
            arena,
        );
        assert_eq!(b[0].animation, 3005);
        let c = attacks_of_in(
            "defFuncParamTbl[3] = {Att3002_Dist_max, 0, 3002, DIST_Middle}",
            &none,
            arena,
        );
        assert_eq!(c[0].animation, 3002);
    });
}

#[test]
fn ipdom_matches_diamond_and_nested_if() {
    let g = Graph {
        blocks: vec![
            Block {
                id: 0,
                start: 0,
                end: 1,
                stmts: vec![],
                exit: Exit::Branch {
                    cond: "a".into(),
                    yes: 1,
                    no: 2,
                },
            },
            Block {
                id: 1,
                start: 1,
                end: 2,
                stmts: vec![],
                exit: Exit::Goto(3),
            },
            Block {
                id: 2,
                start: 2,
                end: 3,
                stmts: vec![],
                exit: Exit::Goto(3),
            },
            Block {
                id: 3,
                start: 3,
                end: 4,
                stmts: vec![],
                exit: Exit::Return,
            },
        ],
    };
    veyveytool_arena::scratch_small(|arena| {
        let ip = g.ipdom_in(arena);
        assert_eq!(ip.as_slice(), &[Some(3), Some(3), Some(3), None]);
    });
}
