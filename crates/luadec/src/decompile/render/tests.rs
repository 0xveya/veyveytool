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

fn block(id: usize, stmt: &str, exit: Exit) -> Block {
    Block {
        id,
        start: id,
        end: id + 1,
        stmts: (!stmt.is_empty())
            .then(|| Stmt {
                text: stmt.into(),
                attacks: Vec::new(),
            })
            .into_iter()
            .collect(),
        exit,
    }
}

fn branch(cond: &str, yes: usize, no: usize) -> Exit {
    Exit::Branch {
        cond: cond.into(),
        yes,
        no,
    }
}

#[test]
fn chained_tests_read_as_elseif_unless_something_runs_between() {
    let chain = |between: &str| {
        Graph {
            blocks: vec![
                block(0, "", branch("a", 1, 2)),
                block(1, "one()", Exit::Goto(5)),
                block(2, between, branch("b", 3, 4)),
                block(3, "two()", Exit::Goto(5)),
                block(4, "three()", Exit::Goto(5)),
                block(5, "done()", Exit::Return),
            ],
        }
        .source()
    };
    assert_eq!(
        chain(""),
        "if a then\n    one()\nelseif b then\n    two()\nelse\n    three()\nend\ndone()\n"
    );
    assert_eq!(
        chain("x()"),
        "if a then\n    one()\nelse\n    x()\n    if b then\n        two()\n    else\n        three()\n    end\nend\ndone()\n"
    );
}

#[test]
fn an_empty_then_arm_is_negated() {
    let g = Graph {
        blocks: vec![
            block(0, "", branch("a", 2, 1)),
            block(1, "f()", Exit::Goto(2)),
            block(2, "done()", Exit::Return),
        ],
    };
    assert_eq!(g.source(), "if not (a) then\n    f()\nend\ndone()\n");
}

#[test]
fn back_edges_become_labels_and_gotos() {
    let g = Graph {
        blocks: vec![
            block(0, "f()", branch("a", 1, 0)),
            block(1, "g()", branch("b", 1, 2)),
            block(2, "h()", Exit::Goto(0)),
        ],
    };
    assert_eq!(
        g.source(),
        "::L0::\nf()\nif not (a) then goto L0 end\n::L1::\ng()\nif b then goto L1 end\nh()\ngoto L0\n"
    );
}

#[test]
fn labels_on_one_line_go_in_block_order_and_unreachable_code_goes_last() {
    let g = Graph {
        blocks: vec![
            // Emits no line of its own, so its label shares the next one's.
            block(0, "", Exit::Goto(1)),
            block(1, "f()", branch("a", 0, 2)),
            block(2, "", branch("b", 1, 3)),
            block(3, "", Exit::Return),
            block(4, "lost()", Exit::Goto(3)),
            block(5, "", Exit::Return),
        ],
    };
    let mut text = String::new();
    g.write_source_into(&mut text, 1);
    assert_eq!(
        text,
        "    ::L0::\n    ::L1::\n    f()\n    if a then goto L0 end\n    if b then goto L1 end\n    ::L3::\n    ::L4::\n    lost()\n    goto L3\n"
    );
}

#[test]
fn deep_nesting_indents_past_the_prepared_spaces() {
    let mut out = String::new();
    push_indent(&mut out, 17);
    assert_eq!(out, " ".repeat(68));
}

#[test]
fn an_empty_graph_has_no_source() {
    let mut g = Graph {
        blocks: vec![block(0, "", Exit::Return)],
    };
    assert_eq!(g.source(), "");
    g.blocks[0].exit = Exit::Goto(0);
    assert_eq!(g.source(), "::L0::\ngoto L0\n");
}

#[test]
fn branches_nested_too_deep_become_gotos() {
    // Each `if` holds the next one, and all of them end at the last block.
    let nested = |count: usize| Graph {
        blocks: (0..=count)
            .map(|id| {
                let exit = if id < count {
                    branch("c", id + 1, count)
                } else {
                    Exit::Return
                };
                block(id, &format!("s{id}()"), exit)
            })
            .collect(),
    };
    assert!(!nested(150).source().contains("goto"));
    let source = nested(50_000).source();
    assert!(source.contains("if c then goto L"));
    assert_eq!(source.matches("()\n").count(), 50_001, "every block once");
}

#[test]
fn a_state_machines_blocks_are_read_in_the_order_they_run() {
    // Numbered as `veyveytool-esd` does: states, then checks, then what a
    // check does on the way. The last state runs where both arms join.
    let mut g = Graph {
        blocks: vec![
            block(0, "first()", Exit::Goto(2)),
            block(1, "last()", Exit::Return),
            block(2, "", branch("a", 3, 4)),
            block(3, "yes()", Exit::Goto(1)),
            block(4, "no()", Exit::Goto(1)),
        ],
    };
    for (block, start) in g.blocks.iter_mut().zip([0, 4, 1, 2, 3]) {
        block.start = start;
    }
    assert_eq!(
        g.source(),
        "first()\nif a then\n    yes()\nelse\n    no()\nend\nlast()\n"
    );
    assert_eq!(g.layout(), [(0, 0), (0, 3), (0, 1), (0, 2), (1, 2)]);
}

#[test]
fn a_graph_without_blocks_has_no_source() {
    assert_eq!(Graph::default().source(), "");
    assert!(Graph::default().layout().is_empty());
}
