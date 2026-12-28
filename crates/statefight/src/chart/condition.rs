use std::collections::BTreeMap;
use veyveytool_esd::{Binary, Op, operations};
use veyveytool_fight::chart::Condition as C;

type Rolls = BTreeMap<String, (i64, i64)>;

pub(super) fn phase(c: &C) -> bool {
    match c {
        C::HpShare { .. } => true,
        C::Counter { key, .. } => key == "f5901()" || key == "f5100()",
        C::All(cs) | C::Any(cs) => cs.iter().any(phase),
        C::Not(c) => phase(c),
        _ => false,
    }
}
pub(super) fn opener(c: &C) -> bool {
    match c {
        C::All(cs) | C::Any(cs) => cs.iter().any(opener),
        C::Not(c) => opener(c),
        C::Other(s) => s.starts_with("f5072("),
        _ => false,
    }
}

// Decode stack operations so a compound predicate keeps its actual grouping.
// Leave unsupported operations (including cross-state register reads) to the
// ESD decompiler. The original expression is always available on the branch.
pub(super) fn read(code: &[u8], rolls: &Rolls) -> Option<C> {
    let mut stack: Vec<C> = Vec::new();
    let mut registers: [Option<C>; 8] = Default::default();
    for op in operations(code) {
        let v = match op {
            Op::Store(i) => {
                registers[i as usize] = Some(stack.last()?.clone());
                continue;
            }
            Op::Load(i) => registers[i as usize]
                .clone()
                .unwrap_or_else(|| C::Other(format!("r{i}"))),
            Op::Number(n) => C::Other(n.to_string()),
            Op::Argument => C::Other(format!("id({})", stack.pop()?.label())),
            Op::Not => C::Not(Box::new(stack.pop()?)),
            Op::Negate => C::Other(format!("-({})", stack.pop()?.label())),
            Op::Call(n) => {
                let args: Vec<_> = stack
                    .split_off(stack.len().checked_sub(n.into())?)
                    .iter()
                    .map(C::label)
                    .collect();
                match (stack.pop()?.label().as_str(), args.as_slice()) {
                    ("7018", [lo, hi]) => C::All(vec![distance(">=", lo), distance("<", hi)]),
                    ("7003", [lo, hi]) => {
                        let from = lo.parse::<f64>().ok()?;
                        let width = (hi.parse::<f64>().ok()? - from).rem_euclid(360.);
                        let center = (from + width / 2.).rem_euclid(360.);
                        C::Angle {
                            who: "TARGET_SELF".into(),
                            target: "TARGET_ENE_0".into(),
                            dir: center.to_string(),
                            start: (center.fract() == 0.).then_some(center as u16),
                            width: width.to_string(),
                            extra: None,
                            min: None,
                            max: None,
                        }
                    }
                    (id, _) => C::Other(format!("f{id}({})", args.join(", "))),
                }
            }
            Op::Binary(bin) => {
                let b = stack.pop()?;
                let a = stack.pop()?;
                combine(a, bin, b, rolls)?
            }
            _ => return None,
        };
        stack.push(v);
    }
    if stack.len() != 1 {
        return None;
    }
    stack.pop()
}

fn distance(op: &str, value: &str) -> C {
    C::Distance {
        who: "TARGET_ENE_0".into(),
        op: op.into(),
        value: value.into(),
    }
}

fn combine(a: C, bin: Binary, b: C, rolls: &Rolls) -> Option<C> {
    use Binary::*;
    let op = match bin {
        And => return Some(C::All(vec![a, b])),
        Or => return Some(C::Any(vec![a, b])),
        AtMost => "<=",
        AtLeast => ">=",
        Less => "<",
        Greater => ">",
        Equal => "==",
        NotEqual => "!=",
        Add | Subtract | Multiply | Divide => {
            let symbol = match bin {
                Add => "+",
                Subtract => "-",
                Multiply => "*",
                _ => "/",
            };
            return Some(C::Other(format!("({} {symbol} {})", a.label(), b.label())));
        }
    };
    let value = b.label();
    if !matches!(a, C::Other(_)) {
        return match (bin, value.as_str()) {
            (NotEqual, "0") | (Equal, "1") => Some(a),
            (NotEqual, "1") | (Equal, "0") => Some(C::Not(Box::new(a))),
            _ => None,
        };
    }
    let key = a.label();
    match key.as_str() {
        "f7001()" => Some(distance(op, &value)),
        "f5200()" => Some(C::HpShare {
            who: "TARGET_SELF".into(),
            op: op.into(),
            value: (value.parse::<f64>().ok()? / 100.).to_string(),
        }),
        "f5901()" | "f5100()" => Some(C::Counter {
            key,
            op: op.into(),
            value,
        }),
        _ if key.starts_with("f5900(") => Some(C::Counter {
            key,
            op: op.into(),
            value,
        }),
        _ if key.starts_with("f1(") => {
            let Some(&(lo, hi)) = rolls.get(key.strip_prefix("f1(")?.strip_suffix(')')?) else {
                return Some(C::Other(format!("{key} {op} {value}")));
            };
            if hi <= lo {
                return None;
            }
            // The state-machine evaluator splits a continuous interval.
            let fraction =
                ((value.parse::<f64>().ok()? - lo as f64) / (hi as f64 - lo as f64)).clamp(0., 1.);
            let chance = match bin {
                Less | AtMost => fraction,
                Greater | AtLeast => 1. - fraction,
                _ => return None,
            };
            Some(C::Random {
                roll: key,
                op: op.into(),
                value,
                percent: chance * 100.,
            })
        }
        _ => Some(C::Other(format!("{key} {op} {value}"))),
    }
}
