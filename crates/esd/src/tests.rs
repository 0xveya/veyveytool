use super::*;
use veyveytool_luadec::Exit;

/// Original stack-of-Strings decompiler kept in tests to verify exact output equivalence.
fn decompile_reference(code: &[u8]) -> String {
    fn trim(v: f64) -> String {
        if v.fract() == 0.0 && v.abs() < 1e9 {
            format!("{}", v as i64)
        } else {
            format!("{v:.3}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        }
    }
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    let pop = |s: &mut Vec<String>| s.pop().unwrap_or_else(|| "?".into());
    while i < code.len() {
        let b = code[i];
        i += 1;
        match b {
            0x00..=0x7F => stack.push(((b as i32) - 64).to_string()),
            0x80 => {
                if let Some(v) = code.get(i..i + 4) {
                    stack.push(trim(f32::from_le_bytes(v.try_into().unwrap()) as f64));
                }
                i += 4;
            }
            0x81 => {
                if let Some(v) = code.get(i..i + 8) {
                    stack.push(trim(f64::from_le_bytes(v.try_into().unwrap())));
                }
                i += 8;
            }
            0x82 => {
                if let Some(v) = code.get(i..i + 4) {
                    stack.push(i32::from_le_bytes(v.try_into().unwrap()).to_string());
                }
                i += 4;
            }
            0x84..=0x8A => {
                let n = (b - 0x84) as usize;
                let mut args: Vec<String> = (0..n).map(|_| pop(&mut stack)).collect();
                args.reverse();
                let f = pop(&mut stack);
                stack.push(format!("f{f}({})", args.join(", ")));
            }
            0x8C | 0x8E..=0x96 | 0x98 | 0x99 => {
                let op = match b {
                    0x8C => "+",
                    0x8E => "-",
                    0x8F => "*",
                    0x90 => "/",
                    0x91 => "<",
                    0x92 => ">",
                    0x93 => "<=",
                    0x94 => ">=",
                    0x95 => "==",
                    0x96 => "!=",
                    0x98 => "&&",
                    _ => "||",
                };
                let rhs = pop(&mut stack);
                let lhs = pop(&mut stack);
                let wrap = |s: String| {
                    if s.contains(' ') && !(s.starts_with('(') && s.ends_with(')')) {
                        format!("({s})")
                    } else {
                        s
                    }
                };
                stack.push(format!("{} {op} {}", wrap(lhs), wrap(rhs)));
            }
            0x8D => {
                let v = pop(&mut stack);
                stack.push(format!("-{v}"));
            }
            0x9A => {
                let v = pop(&mut stack);
                stack.push(format!("!({v})"));
            }
            0xA1 => break,
            0xA5 => {
                let mut units = Vec::new();
                while let Some(c) = code.get(i..i + 2) {
                    i += 2;
                    let u = u16::from_le_bytes([c[0], c[1]]);
                    if u == 0 {
                        break;
                    }
                    units.push(u);
                }
                stack.push(format!("\"{}\"", String::from_utf16_lossy(&units)));
            }
            0xA6 | 0xB7 => {}
            0xA7..=0xAE => {
                let v = pop(&mut stack);
                stack.push(format!("r{} = {v}", b - 0xA7));
            }
            0xAF..=0xB6 => stack.push(format!("r{}", b - 0xAF)),
            0xB8 => {
                let v = pop(&mut stack);
                stack.push(format!("id({v})"));
            }
            0xB9 => stack.push("call_result".into()),
            0xBA => stack.push("call_ongoing".into()),
            other => stack.push(format!("?{other:02x}")),
        }
    }
    match stack.len() {
        0 => String::new(),
        1 => stack.pop().unwrap_or_default(),
        _ => stack.join("; "),
    }
}

#[test]
fn expressions() {
    // f(5)(3) >= 2 : push 5 (0x45), push 3 (0x43), call 1 arg, push 2, >, end
    assert_eq!(
        decompile(&[0x45, 0x43, 0x85, 0x42, 0x92, 0xA1]),
        "f5(3) > 2"
    );
    assert_eq!(decompile(&[0x82, 0xB8, 0x0B, 0, 0, 0xA1]), "3000");
}

#[test]
fn decompile_ast_matches_reference_on_complex_cases() {
    let mut str_code = vec![0xA5];
    for u in "hello world".encode_utf16() {
        str_code.extend_from_slice(&u.to_le_bytes());
    }
    str_code.extend_from_slice(&[0, 0, 0x41, 0x95, 0xA1]);

    let mut float_code = vec![0x80];
    float_code.extend_from_slice(&1.25f32.to_le_bytes());
    float_code.push(0x81);
    float_code.extend_from_slice(&42.0f64.to_le_bytes());
    float_code.extend_from_slice(&[0x8C, 0xA7, 0xAF, 0x98, 0xA1]);

    let cases: &[&[u8]] = &[
        &[],
        // (1 + 2) && (3 + 4) || 5 — tests already-parenthesized binary expression behavior
        &[0x41, 0x42, 0x8C, 0x43, 0x44, 0x8C, 0x98, 0x45, 0x99, 0xA1],
        // Multi-arg call wrapped in binary op
        &[0x45, 0x41, 0x42, 0x86, 0x43, 0x95, 0xA1],
        // Negation, Not, Id, call_result, call_ongoing, unknown, multi-item stack
        &[0x41, 0x42, 0x8C, 0x8D, 0x9A, 0xB8, 0xB9, 0xBA, 0xFF, 0xA1],
        // Underflow `?`
        &[0x8C, 0x85, 0xA1],
        &str_code,
        &float_code,
    ];
    for case in cases {
        assert_eq!(
            decompile(case),
            decompile_reference(case),
            "mismatch for {case:02x?}"
        );
    }
}

#[test]
fn random_code_matches_the_reference() {
    // Mostly operators and small numbers, so expressions nest, with cut-off
    // operands, unterminated strings and underflow along the way.
    const BYTES: [u8; 44] = [
        0x00, 0x3F, 0x40, 0x41, 0x45, 0x7F, 0x80, 0x81, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x8A,
        0x8B, 0x8C, 0x8D, 0x8E, 0x8F, 0x90, 0x91, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99,
        0x9A, 0xA5, 0xA6, 0xA7, 0xAE, 0xAF, 0xB6, 0xB7, 0xB8, 0xB9, 0xBA, 0xFF, 0x20, 0x20,
    ];
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for _ in 0..20_000 {
        let len = next() as usize % 24;
        let code: Vec<u8> = (0..len)
            .map(|_| BYTES[next() as usize % BYTES.len()])
            .collect();
        assert_eq!(
            decompile(&code),
            decompile_reference(&code),
            "mismatch for {code:02x?}"
        );
    }
}

#[test]
fn command_arguments_name_animations_in_any_number_format() {
    let attacks = |args: Vec<Vec<u8>>| {
        let c = Command {
            bank: 1,
            id: 7,
            args,
        };
        let stmt = scratch_small(|arena| command(arena, &c, &|id| id == 3000));
        (stmt.text, stmt.attacks.len())
    };
    let int = [&[0x82][..], &3000i32.to_le_bytes()].concat();
    let float = [&[0x80][..], &3000f32.to_le_bytes(), &[0xA1]].concat();
    let double = [&[0x81][..], &3000f64.to_le_bytes(), &[0xA1]].concat();
    assert_eq!(
        attacks(vec![int, float, double]),
        ("cmd 1:7(3000, 3000, 3000)".into(), 3)
    );
    // A string, a negative number, a fraction and an expression are not ids.
    let text = [&[0xA5][..], b"3\x000\x000\x000\x00", &[0, 0, 0xA1]].concat();
    let negative = [&[0x82][..], &(-3000i32).to_le_bytes()].concat();
    let fraction = [&[0x80][..], &3000.5f32.to_le_bytes()].concat();
    let sum = [&[0x82][..], &3000i32.to_le_bytes(), &[0x41, 0x8C]].concat();
    assert_eq!(
        attacks(vec![text, negative, fraction, sum, Vec::new()]),
        ("cmd 1:7(\"3000\", -3000, 3000.5, 3000 + 1, )".into(), 0)
    );
    // One-byte numbers go from -64 to 63.
    let small = attacks(vec![vec![0x3F, 0xA1], vec![0x40], vec![0x7F, 0xA1]]);
    assert_eq!(small, ("cmd 1:7(-1, 0, 63)".into(), 0));
}

#[test]
fn functions_flattens_conditions_and_extracts_attacks() {
    let mut states = BTreeMap::new();
    states.insert(
        0,
        State {
            id: 0,
            entry: vec![Command {
                bank: 1,
                id: 16,
                args: vec![vec![0x82, 0xB8, 0x0B, 0, 0, 0xA1]], // 3000
            }],
            during: vec![],
            exit: vec![],
            conditions: vec![Condition {
                target: None,
                pass: vec![],
                evaluator: vec![0x45, 0x84, 0x41, 0x95, 0xA1], // f5() == 1
                subconditions: vec![
                    Condition {
                        target: Some(1),
                        pass: vec![Command {
                            bank: 6,
                            id: 99,
                            args: vec![vec![0x42, 0xA1]], // 2
                        }],
                        evaluator: vec![0x43, 0x44, 0x93, 0xA1], // 3 <= 4
                        subconditions: vec![],
                    },
                    Condition {
                        target: Some(0),
                        pass: vec![],
                        evaluator: vec![0x41, 0xA1], // 1 (omitted)
                        subconditions: vec![],
                    },
                ],
            }],
        },
    );
    states.insert(
        1,
        State {
            id: 1,
            entry: vec![],
            during: vec![],
            exit: vec![],
            conditions: vec![],
        },
    );
    let mut groups = BTreeMap::new();
    groups.insert(10, states);
    let esd = Esd {
        name: Some("test".into()),
        groups,
    };
    let fns = functions(&esd, &|id| id == 3000);
    assert_eq!(fns.len(), 1);
    assert_eq!(fns[0].name, "StateGroup_10");
    assert_eq!(fns[0].attacks.len(), 1);
    assert_eq!(fns[0].attacks[0].animation, 3000);
    assert_eq!(fns[0].attacks[0].goal, "cmd 1:16");
    assert_eq!(fns[0].graph.blocks[0].stmts[2].text, "cmd 1:16(3000)");
    // First branch checks `f5() == 1 && 3 <= 4`
    assert!(matches!(
        &fns[0].graph.blocks[3].exit,
        Exit::Branch { cond, .. } if cond == "f5() == 1 && 3 <= 4"
    ));
    // Second branch checks `f5() == 1` (backtracked cleanly!)
    assert!(matches!(
        &fns[0].graph.blocks[4].exit,
        Exit::Branch { cond, .. } if cond == "f5() == 1"
    ));
}

/// A script with one state, whose condition has the next one 64 times, and so
/// on down `depth` levels.
fn nested(depth: usize) -> Vec<u8> {
    const BASE: usize = 0x6C;
    const MANY: usize = 64;
    let mut data = vec![0; 0x400 - BASE];
    let put = |data: &mut Vec<u8>, at: usize, fields: &[usize]| {
        let bytes: Vec<u8> = fields
            .iter()
            .flat_map(|field| (*field as u32).to_le_bytes())
            .collect();
        data.resize(data.len().max(at + bytes.len()), 0);
        data[at..at + bytes.len()].copy_from_slice(&bytes);
    };
    let condition = |level: usize| 0x200 + level * 0x200;
    // The table of groups, the group and its state.
    put(&mut data, 20, &[0x40]);
    put(&mut data, 0x40, &[1, 0x60, 1]);
    put(&mut data, 0x60, &[7, 0x90, 1]);
    put(&mut data, 0x90, &[condition(0)]);
    for level in 0..depth {
        let list = condition(level) + 0x40;
        let below = if level + 1 < depth { MANY } else { 0 };
        put(
            &mut data,
            condition(level),
            &[0x60, 0, 0, list, below, 0, 0],
        );
        put(&mut data, list, &[condition(level + 1); MANY]);
    }
    let mut file = vec![0; BASE];
    file[..4].copy_from_slice(b"fSSL");
    file[0x28] = 1;
    file.extend(data);
    file
}

#[test]
fn a_small_script_never_unfolds_into_a_huge_one() {
    let esd = parse(&nested(2)).unwrap();
    let state = &esd.groups[&1][&7];
    assert_eq!(state.conditions[0].target, Some(7));
    assert_eq!(state.conditions[0].subconditions.len(), 64);
    let error = parse(&nested(12)).unwrap_err();
    assert!(error.to_string().contains("too often"), "{error}");
}

#[test]
fn a_name_before_the_file_is_an_error() {
    let mut script = nested(1);
    let name = 0x6C + 20 + 2 * 4;
    script[name + 4] = 1;
    assert!(parse(&script).is_ok());
    script[name..name + 4].copy_from_slice(&(-200i32).to_le_bytes());
    assert!(parse(&script).is_err());
}

#[test]
fn an_expression_too_deep_to_write_ends_in_dots() {
    // 1, then "-" over and over.
    let negated = |times: usize| {
        let mut code = vec![0x41];
        code.resize(times + 1, 0x8D);
        decompile(&code)
    };
    assert_eq!(negated(200), format!("{}1", "-".repeat(200)));
    let endless = negated(1_000_000);
    assert!(endless.ends_with('…') && endless.len() < 500, "{endless}");
}
