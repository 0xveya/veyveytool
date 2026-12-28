//! `tests/*.lua` compiled with Lua 5.0.2 (`luac -s`) has to read the same
//! again: `v1` is the first variable of a function that nothing names, `arg0`
//! its first parameter.
use super::*;

const ACTS: &[u8] = include_bytes!("tests/acts.luac");

#[test]
fn reads_like_what_was_compiled() {
    for (source, compiled) in [
        (
            include_str!("tests/blocks.lua"),
            &include_bytes!("tests/blocks.luac")[..],
        ),
        (
            include_str!("tests/values.lua"),
            include_bytes!("tests/values.luac"),
        ),
        (include_str!("tests/acts.lua"), ACTS),
        (
            include_str!("tests/roles.lua"),
            include_bytes!("tests/roles.luac"),
        ),
        (
            include_str!("tests/loops.lua"),
            include_bytes!("tests/loops.luac"),
        ),
        (
            include_str!("tests/chances.lua"),
            include_bytes!("tests/chances.luac"),
        ),
        (
            include_str!("tests/long.lua"),
            include_bytes!("tests/long.luac"),
        ),
        (
            include_str!("tests/layout.lua"),
            include_bytes!("tests/layout.luac"),
        ),
    ] {
        let text = read(compiled).unwrap().whole().text;
        for (line, (read, written)) in text.lines().zip(source.lines()).enumerate() {
            assert_eq!(read, written, "line {}", line + 1);
        }
        assert_eq!(text, source);
    }
}

#[test]
fn the_whole_script_links_to_the_same_function_as_one_line() {
    let mut script = read(include_bytes!("tests/values.luac")).unwrap();
    // Two definitions of the same global still link to the first one.
    script.functions[2].name = script.functions[1].name.clone();
    for text in [script.whole(), script.text(0)] {
        let mark = text
            .marks
            .iter()
            .find(|mark| &text.text[mark.span.clone()] == "pick")
            .unwrap();
        assert_eq!(mark.kind, Kind::Function(1));
    }
}

#[test]
fn a_name_hides_no_other() {
    let local = |name: &str| Local {
        name: name.into(),
        known: false,
    };
    let declare = |local, value| Stat {
        code: 0..0,
        kind: StatKind::Local {
            locals: vec![local],
            values: vec![value],
        },
    };
    let distance = || {
        Expr::Call(Box::new(Call {
            callee: Expr::Global("ai".into()),
            method: Some("GetDist".into()),
            args: vec![Expr::Global("TARGET_ENE_0".into())],
        }))
    };
    let inside = |body| Stat {
        code: 0..0,
        kind: StatKind::Do(body),
    };
    let function = Function {
        name: "test".into(),
        line: 0,
        depth: 0,
        params: 0,
        vararg: false,
        locals: ["v1", "v2", "v3", "v4"].map(local).to_vec(),
        upvalues: vec![],
        // Two blocks beside each other can use the same name, one inside of
        // another can't.
        body: vec![
            inside(vec![
                declare(0, distance()),
                inside(vec![declare(1, distance())]),
            ]),
            inside(vec![declare(2, distance())]),
            declare(3, Expr::Number(5.)),
        ],
    };
    let mut functions = [function];
    super::locals::name(&mut functions);
    let names: Vec<&str> = functions[0]
        .locals
        .iter()
        .map(|local| &*local.name)
        .collect();
    assert_eq!(names, ["distance", "distance2", "distance", "_"]);
}

#[test]
fn numbers_say_what_they_stand_for() {
    let script = read(ACTS).unwrap();
    let marks = |index: usize| {
        let text = script.text(index);
        let marks = text.marks.into_iter();
        marks
            .map(|mark| (text.text[mark.span].to_owned(), mark.kind))
            .collect::<Vec<_>>()
    };
    let weight = |act, value| Kind::Weight { act, value };
    let expected = [
        ("16203", Kind::SpEffect(16203)),
        ("1", Kind::Act(1)),
        ("20", weight(1, 20.0)),
        ("13", Kind::Act(13)),
        ("80", weight(13, 80.0)),
        ("1", Kind::Act(1)),
        ("3026", Kind::Animation(3026)),
        (
            "15",
            Kind::Cooldown {
                animation: 3026,
                seconds: 15.0,
            },
        ),
        ("1", Kind::Act(1)),
        ("\"Run_Odds\"", Kind::StringNumber("Run_Odds".into())),
        ("13", Kind::Act(13)),
        ("Test_Act13", Kind::Act(13)),
    ];
    assert_eq!(
        marks(1),
        expected.map(|(text, kind)| (text.to_owned(), kind))
    );
    let goal = |name: &str| Kind::Goal(name.into());
    let expected = [
        ("Test_Act13", Kind::Act(13)),
        // Through the variable and the table that hold them.
        ("3026", Kind::Animation(3026)),
        ("5", Kind::Number(5)),
        (
            "GOAL_COMMON_ComboTunable_SuccessAngle180",
            goal("GOAL_COMMON_ComboTunable_SuccessAngle180"),
        ),
        ("animation", Kind::Animation(3026)),
        ("GOAL_COMMON_ComboFinal", goal("GOAL_COMMON_ComboFinal")),
        ("v2[2]", Kind::Animation(3028)),
        // Waits 3000 of something else.
        ("GOAL_COMMON_Wait", goal("GOAL_COMMON_Wait")),
    ];
    assert_eq!(
        marks(2),
        expected.map(|(text, kind)| (text.to_owned(), kind))
    );
}

#[test]
fn lines_know_their_function_and_blocks() {
    let script = read(ACTS).unwrap();
    let views = crate::decompile_chunk(ACTS).unwrap();
    for (index, view) in views.iter().enumerate() {
        let text = script.text(index);
        let mut seen = vec![false; view.graph.blocks.len()];
        for line in &text.lines {
            assert_eq!(line.function, index);
            let words = text.text[line.span.clone()].trim();
            let blocks = view.graph.blocks_at(&line.code);
            let code = !matches!(words, "" | "end" | "else") && !words.starts_with("function ");
            assert!(!code || !blocks.is_empty(), "{words}");
            blocks.into_iter().for_each(|block| seen[block] = true);
        }
        // Only the return at the end of every function has no line.
        assert!(seen.iter().filter(|seen| !**seen).count() <= 1);
    }
    let text = script.text(2);
    let at = text.text.find("ComboFinal").unwrap();
    let line = &text.lines[text.line_at(at)];
    assert!(text.text[line.span.clone()].contains("ComboFinal"));
    assert_eq!(text.marks_on(line).len(), 2);
    // The same lines in the whole script belong to the same functions.
    let whole = script.whole();
    let at = whole.text.find("ComboFinal").unwrap();
    assert_eq!(whole.lines[whole.line_at(at)].function, 2);
}

#[test]
fn a_function_that_makes_no_sense_leaves_the_others() {
    let mut chunk = chunk::parse(ACTS).unwrap();
    // A return in the middle of an expression.
    chunk.main.functions[1].code.swap(0, 5);
    let script = lift(&chunk);
    assert!(matches!(
        script.functions[2].body.as_slice(),
        [Stat {
            kind: StatKind::Unread(_),
            ..
        }]
    ));
    assert_eq!(script.functions[1], read(ACTS).unwrap().functions[1]);
}
