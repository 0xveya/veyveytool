use super::functions;
use crate::{Command, Condition, Esd, State};
use veyveytool_luadec::{Exit, Graph};

fn run(id: i32) -> Command {
    Command {
        bank: 1,
        id,
        args: Vec::new(),
    }
}

/// A condition that checks for `value` with a one-byte constant.
fn when(value: u8, target: Option<i64>) -> Condition {
    Condition {
        target,
        pass: Vec::new(),
        subconditions: Vec::new(),
        evaluator: vec![0x40 + value, 0xA1],
    }
}

fn state(id: i64, conditions: Vec<Condition>) -> (i64, State) {
    let state = State {
        id,
        conditions,
        entry: Vec::new(),
        exit: Vec::new(),
        during: Vec::new(),
    };
    (id, state)
}

fn chart<const N: usize>(states: [(i64, State); N]) -> Graph {
    let esd = Esd {
        name: None,
        groups: [(1, states.into())].into(),
    };
    functions(&esd, &|_| false).remove(0).graph
}

/// Each block's lines and where it leads.
fn blocks(graph: &Graph) -> Vec<(String, String)> {
    graph
        .blocks
        .iter()
        .map(|b| {
            let lines: Vec<_> = b.stmts.iter().map(|s| s.text.as_str()).collect();
            let exit = match &b.exit {
                Exit::Return => "return".to_owned(),
                Exit::Goto(t) => format!("goto {t}"),
                Exit::Branch { cond, yes, no } => format!("{cond} ? {yes} : {no}"),
            };
            (lines.join("; "), exit)
        })
        .collect()
}

fn expect(graph: &Graph, expected: &[(&str, &str)]) {
    let found = blocks(graph);
    let found: Vec<_> = found
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn a_state_lists_its_commands_by_when_they_run() {
    let mut busy = state(4, Vec::new());
    busy.1.entry = vec![run(1), run(2)];
    busy.1.exit = vec![run(3)];
    expect(
        &chart([busy]),
        &[(
            "-- state 4; -- on entry; cmd 1:1(); cmd 1:2(); -- on exit; cmd 1:3()",
            "return",
        )],
    );
}

#[test]
fn conditions_are_checked_in_order_and_stay_when_none_passes() {
    let graph = chart([
        state(10, vec![when(2, Some(20)), when(3, Some(10))]),
        state(20, Vec::new()),
    ]);
    expect(
        &graph,
        &[
            ("-- state 10", "goto 2"),
            ("-- state 20", "return"),
            ("", "2 ? 1 : 3"),
            ("", "3 ? 0 : 0"),
        ],
    );
}

#[test]
fn passing_commands_get_a_block_on_the_way() {
    let mut parent = when(2, Some(20));
    parent.pass = vec![run(1)];
    let mut child = when(3, Some(10));
    child.pass = vec![run(2)];
    parent.subconditions = vec![child];
    let graph = chart([
        // The second condition must not inherit anything from the first.
        state(10, vec![parent, when(4, Some(20))]),
        state(20, Vec::new()),
    ]);
    expect(
        &graph,
        &[
            ("-- state 10", "goto 3"),
            ("-- state 20", "return"),
            ("cmd 1:1()", "goto 1"),
            ("", "2 ? 2 : 5"),
            ("cmd 1:1(); cmd 1:2()", "goto 0"),
            ("", "2 && 3 ? 4 : 6"),
            ("", "4 ? 1 : 0"),
        ],
    );
}

#[test]
fn a_condition_without_a_known_target_ends_the_group() {
    let mut always = when(1, None);
    always.evaluator.clear();
    let graph = chart([state(0, vec![always, when(1, Some(99))])]);
    expect(
        &graph,
        &[
            ("-- state 0", "goto 2"),
            ("", "return"),
            ("", "true ? 1 : 4"),
            ("", "return"),
            ("", "true ? 3 : 0"),
        ],
    );
}

#[test]
fn blocks_are_numbered_from_the_entry_with_unreachable_ones_last() {
    let graph = chart([
        state(0, vec![when(2, Some(2))]),
        state(1, vec![when(3, Some(0))]),
        state(2, Vec::new()),
    ]);
    let starts: Vec<_> = graph.blocks.iter().map(|b| b.start).collect();
    // Block 3 checks state 0 and block 4 state 1, which nothing enters.
    assert_eq!(starts, [0, 4, 2, 1, 7]);
    assert!(graph.blocks.iter().all(|b| b.end == b.start));
}

#[test]
fn an_empty_group_is_an_empty_chart() {
    assert!(chart([]).blocks.is_empty());
}
