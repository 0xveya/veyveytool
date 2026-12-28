use crate::chunk::{Chunk, Constant, Function, Layout, Local};
use crate::decompile::{Attack, Exit, FunctionView, all, walk};
use crate::op::{Decoder, MAXSTACK, Op};
use veyveytool_formats::budget::Budget;

const LAYOUT: Layout = Layout {
    size_t: 4,
    int: 4,
    op: 6,
    a: 8,
    b: 9,
    c: 9,
    number: 8,
};

fn code(op: Op) -> u32 {
    (0..35)
        .find(|code| Op::from(*code) == op)
        .expect("a known opcode")
}

fn abc(op: Op, a: usize, b: usize, c: usize) -> u32 {
    code(op) | (c as u32) << 6 | (b as u32) << 15 | (a as u32) << 24
}

fn bx(op: Op, a: usize, bx: usize) -> u32 {
    code(op) | (bx as u32) << 6 | (a as u32) << 24
}

fn jump(op: Op, a: usize, by: i64) -> u32 {
    bx(op, a, (by + 0x1FFFF) as usize)
}

fn k(index: usize) -> usize {
    MAXSTACK + index
}

fn text(s: &str) -> Constant {
    Constant::String(s.into())
}

fn function(constants: Vec<Constant>, code: Vec<u32>) -> Function {
    Function {
        source: String::new(),
        line: 0,
        upvalue_count: 0,
        params: 0,
        vararg: false,
        max_stack: 8,
        locals: Vec::new(),
        upvalues: Vec::new(),
        constants,
        functions: Vec::new(),
        code,
    }
}

fn local(name: &str, start: usize, end: usize) -> Local {
    Local {
        name: name.into(),
        start,
        end,
    }
}

fn views(main: Function) -> Vec<FunctionView> {
    all(&Chunk {
        layout: LAYOUT,
        main,
    })
    .expect("not too much text")
}

#[test]
fn text_that_doubles_ends_the_script() {
    let doubled = |times| {
        let mut code = vec![bx(Op::GetGlobal, 0, 0)];
        code.extend([abc(Op::Add, 0, 0, 0)].repeat(times));
        code.push(abc(Op::Return, 0, 2, 0));
        all(&Chunk {
            layout: LAYOUT,
            main: function(vec![text("x")], code),
        })
    };
    let source = doubled(2).unwrap()[0].source();
    assert_eq!(source, "return x + x + (x + x)\n");
    assert!(doubled(60).is_err());

    // A table in one of its own fields only takes its name.
    let mut code = vec![abc(Op::NewTable, 0, 0, 0)];
    code.extend([abc(Op::SetTable, 0, k(0), 0)].repeat(2));
    assert_eq!(
        self::source(function(vec![text("x")], code)),
        "R0 = {}\nR0.x = R0\nR0.x = R0\n"
    );
}

/// A long string in every condition, which only conditions hold.
#[test]
fn conditions_count_as_text() {
    let code = [abc(Op::Eq, 0, k(0), k(0)), jump(Op::Jmp, 0, 0)].repeat(20);
    let main = function(vec![text(&"x".repeat(100))], code);
    let limited = |limit| {
        let (decoder, mut out) = (Decoder::new(&LAYOUT), Vec::new());
        walk(
            &main,
            (&LAYOUT, decoder),
            &Budget::new(limit),
            "main".into(),
            0,
            &mut out,
        )
    };
    assert!(limited(5000).is_ok());
    assert!(limited(2000).is_err());
}

fn source(main: Function) -> String {
    views(main)[0].source()
}

const END: fn() -> u32 = || abc(Op::Return, 0, 1, 0);

#[test]
fn locals_are_declared_once_and_then_assigned() {
    let mut f = function(
        vec![Constant::Number(3.0), Constant::Number(4.5)],
        vec![bx(Op::LoadK, 0, 0), bx(Op::LoadK, 0, 1), END()],
    );
    f.locals = vec![local("x", 1, 3)];
    assert_eq!(source(f), "local x = 3\nx = 4.5\n");
}

/// Only the first 262 constants fit in the instruction for a method.
#[test]
fn a_method_with_a_late_name_keeps_it() {
    let mut constants: Vec<_> = (0..300).map(|n| Constant::Number(f64::from(n))).collect();
    constants.push(text("IsReady"));
    constants.push(text("ai"));
    let f = function(
        constants,
        vec![
            bx(Op::GetGlobal, 0, 301),
            bx(Op::LoadK, 2, 300),
            abc(Op::SelfOp, 0, 0, 2),
            bx(Op::LoadK, 2, 5),
            abc(Op::Call, 0, 3, 1),
            END(),
        ],
    );
    assert_eq!(source(f), "ai:IsReady(5)\n");
}

#[test]
fn unread_calls_are_statements_and_read_ones_are_inlined() {
    let f = function(
        vec![text("f"), text("g")],
        vec![
            bx(Op::GetGlobal, 0, 0),
            abc(Op::Call, 0, 1, 1),
            // g(f()), passing on every result.
            bx(Op::GetGlobal, 0, 1),
            bx(Op::GetGlobal, 1, 0),
            abc(Op::Call, 1, 1, 0),
            abc(Op::Call, 0, 0, 1),
            // Keeps one result that nothing reads before it is overwritten.
            bx(Op::GetGlobal, 0, 1),
            abc(Op::Call, 0, 1, 2),
            abc(Op::Close, 0, 0, 0),
            bx(Op::GetGlobal, 0, 0),
            abc(Op::Call, 0, 1, 1),
            END(),
        ],
    );
    assert_eq!(source(f), "f()\ng(f())\ng()\nf()\n");
}

#[test]
fn values_nothing_reads_come_before_the_return() {
    let f = function(
        vec![text("f"), Constant::Number(3.0)],
        vec![
            bx(Op::GetGlobal, 0, 0),
            abc(Op::Call, 0, 1, 2),
            bx(Op::LoadK, 1, 1),
            abc(Op::Return, 1, 2, 0),
        ],
    );
    let source = source(f);
    let lines: Vec<_> = source.lines().collect();
    assert_eq!(lines.last(), Some(&"return 3"), "{source}");
    assert!(lines[0].contains("f()"), "{source}");
}

#[test]
fn several_results_go_to_locals_or_registers() {
    let call = |locals| {
        let mut f = function(
            vec![text("f")],
            vec![bx(Op::GetGlobal, 1, 0), abc(Op::Call, 1, 1, 4), END()],
        );
        f.locals = locals;
        source(f)
    };
    assert_eq!(call(Vec::new()), "R1, R2, R3 = f()\n");
    assert_eq!(
        call(vec![local("me", 0, 3), local("x", 2, 3), local("y", 2, 3)]),
        "local x, y, R3 = f()\n"
    );
}

#[test]
fn method_calls_hide_the_receiver_and_link_their_attack() {
    let mut f = function(
        vec![
            text("AddSubGoal"),
            text("GOAL_COMMON_Attack"),
            Constant::Number(10.0),
            Constant::Number(3000.0),
        ],
        vec![
            abc(Op::SelfOp, 1, 0, k(0)),
            bx(Op::GetGlobal, 3, 1),
            bx(Op::LoadK, 4, 2),
            bx(Op::LoadK, 5, 3),
            abc(Op::Call, 1, 5, 1),
            END(),
        ],
    );
    f.params = 1;
    f.locals = vec![local("goal", 0, 6)];
    let view = &views(f)[0];
    assert_eq!(
        view.source(),
        "goal:AddSubGoal(GOAL_COMMON_Attack, 10, 3000)\n"
    );
    assert_eq!(
        view.attacks,
        [Attack {
            animation: 3000,
            goal: "GOAL_COMMON_Attack".into()
        }]
    );
}

#[test]
fn a_new_table_collects_fields_until_it_is_stored() {
    let f = function(
        vec![
            text("hp"),
            Constant::Number(7.0),
            text("t"),
            text("not ident"),
        ],
        vec![
            abc(Op::NewTable, 0, 0, 0),
            abc(Op::SetTable, 0, k(0), k(1)),
            abc(Op::LoadBool, 1, 1, 0),
            abc(Op::LoadNil, 2, 2, 0),
            bx(Op::SetList, 0, 1),
            bx(Op::SetGlobal, 0, 2),
            bx(Op::GetGlobal, 0, 2),
            abc(Op::SetTable, 0, k(0), k(1)),
            bx(Op::GetGlobal, 0, 2),
            abc(Op::SetTable, 0, k(3), k(1)),
            END(),
        ],
    );
    assert_eq!(
        source(f),
        "t = {hp = 7, true, nil}\nt.hp = 7\nt[\"not ident\"] = 7\n"
    );
}

#[test]
fn an_open_list_takes_everything_the_call_returned() {
    let f = function(
        vec![text("f"), text("t")],
        vec![
            abc(Op::NewTable, 0, 0, 0),
            abc(Op::LoadBool, 1, 0, 0),
            bx(Op::GetGlobal, 2, 0),
            abc(Op::Call, 2, 1, 0),
            bx(Op::SetListO, 0, 1),
            bx(Op::SetGlobal, 0, 1),
            END(),
        ],
    );
    assert_eq!(source(f), "t = {false, f()}\n");
}

#[test]
fn operators_keep_their_grouping() {
    let result = |code: &[u32]| {
        let mut f = function(vec![Constant::Number(2.0)], code.to_vec());
        f.params = 3;
        f.code.extend([abc(Op::Return, 4, 2, 0), END()]);
        source(f)
    };
    assert_eq!(
        result(&[abc(Op::Add, 4, 0, 1), abc(Op::Mul, 4, 4, k(0))]),
        "return (arg0 + arg1) * 2\n"
    );
    assert_eq!(
        result(&[abc(Op::Sub, 4, 1, 2), abc(Op::Sub, 4, 0, 4)]),
        "return arg0 - (arg1 - arg2)\n"
    );
    assert_eq!(
        result(&[abc(Op::Sub, 4, 0, 1), abc(Op::Sub, 4, 4, 2)]),
        "return arg0 - arg1 - arg2\n"
    );
    assert_eq!(
        result(&[abc(Op::Pow, 4, 0, k(0)), abc(Op::Unm, 4, 4, 0)]),
        "return -arg0 ^ 2\n"
    );
    assert_eq!(
        result(&[
            abc(Op::Add, 4, 0, 1),
            abc(Op::Move, 5, 2, 0),
            abc(Op::Concat, 4, 4, 5)
        ]),
        "return arg0 + arg1 .. arg2\n"
    );
}

#[test]
fn comparisons_read_as_the_condition_of_the_then_arm() {
    let condition = |op, a| {
        let mut f = function(
            vec![text("f")],
            vec![
                abc(op, a, 0, 1),
                jump(Op::Jmp, 0, 2),
                bx(Op::GetGlobal, 3, 0),
                abc(Op::Call, 3, 1, 1),
                END(),
            ],
        );
        f.params = 2;
        source(f)
    };
    for (op, a, symbol) in [
        (Op::Eq, 0, "=="),
        (Op::Eq, 1, "~="),
        (Op::Lt, 0, "<"),
        (Op::Lt, 1, ">="),
        (Op::Le, 0, "<="),
        (Op::Le, 1, ">"),
    ] {
        assert_eq!(
            condition(op, a),
            format!("if arg0 {symbol} arg1 then\n    f()\nend\n")
        );
    }
}

#[test]
fn a_call_result_tested_and_read_again_is_named_first() {
    let f = function(
        vec![text("f"), text("x")],
        vec![
            bx(Op::GetGlobal, 0, 0),
            abc(Op::Call, 0, 1, 2),
            abc(Op::Test, 0, 0, 0),
            jump(Op::Jmp, 0, 1),
            bx(Op::SetGlobal, 0, 1),
            END(),
        ],
    );
    assert_eq!(source(f), "R0 = f()\nif R0 then\n    x = R0\nend\n");
}

/// A number and a sum that the first block already reads for its test.
#[test]
fn what_a_later_block_reads_again_is_assigned() {
    let f = function(
        vec![text("f"), Constant::Number(3.0), text("x")],
        vec![
            bx(Op::LoadK, 0, 1),
            bx(Op::GetGlobal, 1, 2),
            abc(Op::Add, 1, 1, 0),
            abc(Op::Lt, 0, 1, 0),
            jump(Op::Jmp, 0, 4),
            bx(Op::GetGlobal, 2, 0),
            abc(Op::Move, 3, 1, 0),
            abc(Op::Move, 4, 0, 0),
            abc(Op::Call, 2, 3, 1),
            END(),
        ],
    );
    assert_eq!(
        source(f),
        "R0 = 3\nR1 = x + 3\nif R1 < 3 then\n    f(R1, R0)\nend\n"
    );
}

/// A roll that is read twice must stay one roll.
#[test]
fn a_call_read_twice_runs_once() {
    let f = function(
        vec![text("roll"), text("x"), text("y")],
        vec![
            bx(Op::GetGlobal, 0, 0),
            abc(Op::Call, 0, 1, 2),
            bx(Op::SetGlobal, 0, 1),
            bx(Op::SetGlobal, 0, 2),
            END(),
        ],
    );
    assert_eq!(source(f), "R0 = roll()\nx = R0\ny = R0\n");
}

#[test]
fn stored_functions_are_named_and_their_upvalue_words_skipped() {
    let mut child = function(Vec::new(), vec![END()]);
    child.upvalue_count = 1;
    child.params = 1;
    child.vararg = true;
    child.line = 12;
    let mut f = function(
        vec![text("Goal_Activate"), text("Goal"), text("Update")],
        vec![
            bx(Op::Closure, 0, 0),
            // Names the captured register; run as code it would write R5.
            abc(Op::Move, 5, 3, 0),
            bx(Op::SetGlobal, 0, 0),
            bx(Op::GetGlobal, 1, 1),
            bx(Op::Closure, 0, 1),
            abc(Op::Move, 5, 3, 0),
            abc(Op::SetTable, 1, k(2), 0),
            bx(Op::Closure, 0, 2),
            abc(Op::Move, 5, 3, 0),
            END(),
        ],
    );
    f.functions = vec![child.clone(), child.clone(), child];
    let views = views(f);
    let names: Vec<_> = views.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        ["main chunk", "Goal_Activate", "Goal.Update", "function@12"]
    );
    assert_eq!(
        views[0].source(),
        "function Goal_Activate(arg0, ...) … end\nGoal.Update = function(arg0, ...) … end\n"
    );
    assert_eq!(
        views[1].source(),
        "function Goal_Activate(arg0, ...)\nend\n"
    );
}

#[test]
fn returns_list_fixed_and_open_ended_values() {
    let mut f = function(
        vec![text("f")],
        vec![
            abc(Op::Test, 0, 0, 0),
            jump(Op::Jmp, 0, 3),
            abc(Op::Move, 2, 0, 0),
            abc(Op::LoadNil, 3, 3, 0),
            abc(Op::Return, 2, 3, 0),
            bx(Op::GetGlobal, 3, 0),
            abc(Op::Call, 3, 1, 0),
            abc(Op::Return, 3, 0, 0),
            END(),
        ],
    );
    f.params = 1;
    assert_eq!(
        source(f),
        "if arg0 then\n    return arg0, nil\nelse\n    return f()\nend\n"
    );
}

#[test]
fn loops_jump_back_to_their_body() {
    let four_params = |code| {
        let mut f = function(vec![text("f")], code);
        f.params = 4;
        f
    };
    let numeric = vec![
        bx(Op::GetGlobal, 4, 0),
        abc(Op::Call, 4, 1, 1),
        jump(Op::ForLoop, 0, -3),
        END(),
    ];
    assert_eq!(
        source(four_params(numeric)),
        "::L0::\nf()\nif for arg0 … arg1, step arg2 then goto L0 end\n"
    );
    let generic = vec![
        jump(Op::TForPrep, 0, 2),
        bx(Op::GetGlobal, 4, 0),
        abc(Op::Call, 4, 1, 1),
        abc(Op::TForLoop, 0, 0, 2),
        jump(Op::Jmp, 0, -4),
        END(),
    ];
    let view = &views(four_params(generic))[0];
    let Exit::Branch { cond, yes, no } = &view.graph.blocks[2].exit else {
        panic!("the loop test should branch: {:?}", view.graph.blocks[2]);
    };
    assert_eq!((cond.as_str(), *yes, *no), ("for arg2, arg3 in arg0", 3, 4));
    assert!(matches!(view.graph.blocks[3].exit, Exit::Goto(1)));
}

#[test]
fn malformed_code_still_decompiles() {
    // Jumps past the end, constants, functions and upvalues that do not
    // exist, and a register above `max_stack`.
    let f = function(
        Vec::new(),
        vec![
            bx(Op::LoadK, 100, 9),
            bx(Op::GetGlobal, 1, 9),
            abc(Op::GetUpval, 2, 5, 0),
            bx(Op::Closure, 3, 7),
            63,
            jump(Op::Jmp, 0, 50),
        ],
    );
    let source = source(f);
    assert!(source.contains("-- unknown opcode 63"), "{source}");
    assert!(
        source.contains("R1 = _G[?]\nR2 = U5\nR100 = ?\n"),
        "{source}"
    );
    assert_eq!(self::source(function(Vec::new(), Vec::new())), "");
}
