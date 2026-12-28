use super::Condition;
use crate::expr::{Bin, Expr};
use std::collections::BTreeMap;

pub(super) type Bindings = BTreeMap<String, Expr>;

pub(super) fn resolve<'a>(e: &'a Expr, names: &'a Bindings) -> &'a Expr {
    if let Expr::Name(n) = e
        && let Some(value) = names.get(n)
    {
        return value;
    }
    e
}

// Expr::text is for the old overview and rounds numbers to three decimals.
pub(super) fn text(e: &Expr) -> String {
    fn part(e: &Expr) -> String {
        if matches!(e, Expr::Bin(..)) {
            format!("({})", text(e))
        } else {
            text(e)
        }
    }
    let list = |a: &[Expr]| a.iter().map(text).collect::<Vec<_>>().join(", ");
    match e {
        Expr::Num(n) => n.to_string(),
        Expr::Bin(op, a, b) => format!("{} {} {}", part(a), op.text(), part(b)),
        Expr::Not(x) => format!("not {}", part(x)),
        Expr::Neg(x) => format!("-{}", part(x)),
        Expr::Len(x) => format!("#{}", part(x)),
        Expr::Method(o, m, a) => format!("{}:{m}({})", part(o), list(a)),
        Expr::Call(f, a) => format!("{}({})", part(f), list(a)),
        Expr::Index(t, k) if !matches!(**k, Expr::Str(_)) => format!("{}[{}]", part(t), text(k)),
        Expr::Table(fields) => {
            let fields: Vec<_> = fields
                .iter()
                .map(|(k, v)| match k {
                    Some(k) => format!("[{}] = {}", text(k), text(v)),
                    None => text(v),
                })
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        _ => e.text(),
    }
}

pub(super) fn number(e: &Expr) -> Option<f64> {
    match e {
        Expr::Num(n) => Some(*n),
        Expr::Neg(x) => Some(-number(x)?),
        _ => None,
    }
}

pub(super) fn id(e: &Expr) -> Option<u32> {
    text(e).parse().ok()
}

impl Condition {
    pub(super) fn negate(self) -> Self {
        match self {
            Self::Not(c) => *c,
            c => Self::Not(Box::new(c)),
        }
    }

    pub(super) fn parse(e: &Expr, names: &Bindings) -> Self {
        let read = |x| Self::parse(x, names);
        match e {
            Expr::Not(x) => read(x).negate(),
            Expr::Bin(Bin::And, a, b) => Self::All(vec![read(a), read(b)]),
            Expr::Bin(Bin::Or, a, b) => Self::Any(vec![read(a), read(b)]),
            Expr::Bin(op @ (Bin::Eq | Bin::Ne), x, y) if matches!(**y, Expr::Bool(_)) => {
                let c = read(x);
                // nil and zero make "x == false" different from "not x".
                if matches!(c, Self::Other(_)) {
                    return Self::Other(text(e));
                }
                if matches!(**y, Expr::Bool(true)) == (*op == Bin::Eq) {
                    c
                } else {
                    c.negate()
                }
            }
            Expr::Bin(op, a, b) => comparison(a, *op, b, names)
                .or_else(|| comparison(b, flip(*op)?, a, names))
                .unwrap_or_else(|| Self::Other(text(e))),
            _ => predicate(resolve(e, names), names).unwrap_or_else(|| Self::Other(text(e))),
        }
    }

    /// Compact rendering, without changing numeric precision or boolean grouping.
    pub fn label(&self) -> String {
        use Condition::*;
        match self {
            All(cs) | Any(cs) => {
                let sep = if matches!(self, All(_)) {
                    " and "
                } else {
                    " or "
                };
                cs.iter()
                    .map(|c| match c {
                        All(_) | Any(_) => format!("({})", c.label()),
                        _ => c.label(),
                    })
                    .collect::<Vec<_>>()
                    .join(sep)
            }
            Not(c) => format!("not ({})", c.label()),
            Distance { who, op, value } => format!("{who} distance {op} {value} m"),
            Angle {
                who,
                target,
                dir,
                width,
                start,
                extra,
                min,
                max,
            } => {
                let start = start.map(|n| format!(" {n}°")).unwrap_or_default();
                let mut s = format!("{who} → {target} {dir}{start}, width {width}°");
                if let Some(extra) = extra {
                    s.push_str(&format!(", {extra}"));
                }
                if let Some(min) = min {
                    s.push_str(&format!(", min {min} m"));
                }
                if let Some(max) = max {
                    s.push_str(&format!(", max {max} m"));
                }
                s
            }
            HpShare { who, op, value } => format!("{who} HP {op} {value}"),
            HasEffect { who, id } => format!("{who} effect {id}"),
            Cooldown {
                animation,
                remaining,
                op,
                value,
            } => {
                let kind = if *remaining { "remaining" } else { "elapsed" };
                format!("{animation} {kind} {op} {value} s")
            }
            Counter { key, op, value } => format!("Number({key}) {op} {value}"),
            Random {
                roll,
                op,
                value,
                percent,
            } => format!("{roll} {op} {value} ({percent}%)"),
            Space { who, dir, distance } => format!("{who} {dir} {distance} m"),
            EventRequest { op, value } => format!("EventRequest {op} {value}"),
            Interrupt(name) | Other(name) => name.clone(),
            Activated(id) => format!("effect {id} activated"),
        }
    }
}

fn predicate(e: &Expr, names: &Bindings) -> Option<Condition> {
    use Condition::*;
    if let Expr::Call(f, args) = e
        && let Expr::Name(name) = &**f
    {
        let get = |i| Some(text(resolve(args.get(i)?, names)));
        return match name.as_str() {
            "InsideRange" | "InsideDir" if matches!(args.len(), 4 | 6) => {
                let dir = get(2)?;
                let start = dir.parse::<i32>().ok().map(|n| n.rem_euclid(360) as u16);
                Some(Angle {
                    who: "TARGET_SELF".into(),
                    target: "TARGET_ENE_0".into(),
                    dir,
                    start,
                    width: get(3)?,
                    min: get(4).map(String::into_boxed_str),
                    max: get(5),
                    extra: None,
                })
            }
            "SpaceCheck" if args.len() == 4 => Some(Space {
                who: "TARGET_SELF".into(),
                dir: get(2)?,
                distance: get(3)?,
            }),
            _ => None,
        };
    }
    let Expr::Method(_, method, args) = e else {
        return None;
    };
    let get = |i| Some(text(resolve(args.get(i)?, names)));
    Some(match method.as_str() {
        "IsInsideTarget" | "IsInsideTargetEx" | "IsInsideTargetCustom" => {
            let i = usize::from(method != "IsInsideTarget");
            let who = if i == 0 {
                "TARGET_SELF".to_string()
            } else {
                get(0)?
            };
            let rest = args.get(i + 3..)?;
            if rest.len() > 2 {
                return None;
            }
            Angle {
                who,
                target: get(i)?,
                dir: get(i + 1)?,
                width: get(i + 2)?,
                start: ["F", "FR", "R", "BR", "B", "BL", "L", "FL"]
                    .iter()
                    .position(|&d| {
                        get(i + 1)
                            .as_deref()
                            .and_then(|n| n.strip_prefix("AI_DIR_TYPE_"))
                            == Some(d)
                    })
                    .map(|n| n as u16 * 45),
                min: None,
                extra: (rest.len() == 2).then(|| text(&rest[0])),
                max: rest.last().map(|v| text(resolve(v, names))),
            }
        }
        "HasSpecialEffectId" => HasEffect {
            who: get(0)?,
            id: get(1)?.parse().ok()?,
        },
        "IsExistMeshOnLine" if args.len() == 3 => Space {
            who: get(0)?,
            dir: get(1)?,
            distance: get(2)?,
        },
        "IsInterupt" | "IsInterrupt" => Interrupt(get(0)?),
        "GetSpecialEffectActivateInterruptId" => Activated(get(0)?.parse().ok()?),
        _ => return None,
    })
}

fn flip(op: Bin) -> Option<Bin> {
    Some(match op {
        Bin::Lt => Bin::Gt,
        Bin::Gt => Bin::Lt,
        Bin::Le => Bin::Ge,
        Bin::Ge => Bin::Le,
        Bin::Eq | Bin::Ne => op,
        _ => return None,
    })
}

fn comparison(left: &Expr, bin: Bin, right: &Expr, names: &Bindings) -> Option<Condition> {
    use Condition::*;
    flip(bin)?;
    let Expr::Method(_, method, args) = resolve(left, names) else {
        return None;
    };
    let first = || Some(text(resolve(args.first()?, names)));
    let op = bin.text().to_owned();
    let right = resolve(right, names);
    let value = text(right);
    Some(match method.as_str() {
        "GetDist" => Distance {
            who: first()?,
            op,
            value,
        },
        "GetHpRate" => HpShare {
            who: first()?,
            op,
            value,
        },
        "GetNumber" | "GetStringIndexedNumber" => Counter {
            key: first()?,
            op,
            value,
        },
        "GetEventRequest" if args.is_empty() => EventRequest { op, value },
        "GetSpecialEffectActivateInterruptType" if bin == Bin::Eq => Activated(value.parse().ok()?),
        "GetRemainingAttackCoolTime" | "GetAttackPassedTime" => Cooldown {
            animation: first()?.parse().ok()?,
            remaining: method == "GetRemainingAttackCoolTime",
            op,
            value,
        },
        "GetRandam_Int" | "GetRandam_Float" => {
            let a = number(args.first()?)?;
            let b = number(args.get(1)?)?;
            let range = (a.min(b), a.max(b), method == "GetRandam_Int");
            let chance = crate::eval::chance(range, bin, number(right)?);
            Random {
                roll: text(left),
                op,
                value,
                percent: (chance * 1e10).round() / 1e8,
            }
        }
        _ => return None,
    })
}
