//! Plain-English conditions of a fight.
use crate::eval;
use crate::expr::{self, Bin, Expr};
use crate::places;

fn target(e: Option<&Expr>) -> &'static str {
    match e {
        Some(Expr::Name(n)) if n == "TARGET_SELF" => "it",
        Some(Expr::Name(n)) if n.starts_with("TARGET_ENE") => "you",
        _ => "its target",
    }
}

/// Whether an effect, a region or a wall has to do with `it` or with `you`.
fn target_is(e: Option<&Expr>) -> String {
    match target(e) {
        "you" => "you are".into(),
        other => format!("{other} is"),
    }
}

fn dir(e: Option<&Expr>) -> String {
    match e {
        Some(Expr::Name(n)) => match n.as_str() {
            "AI_DIR_TYPE_F" => "front".into(),
            "AI_DIR_TYPE_B" => "back".into(),
            "AI_DIR_TYPE_L" => "left".into(),
            "AI_DIR_TYPE_R" => "right".into(),
            "AI_DIR_TYPE_FR" => "front-right".into(),
            "AI_DIR_TYPE_FL" => "front-left".into(),
            "AI_DIR_TYPE_BR" => "back-right".into(),
            "AI_DIR_TYPE_BL" => "back-left".into(),
            other => other.trim_start_matches("AI_DIR_TYPE_").to_lowercase(),
        },
        Some(other) => other.text(),
        None => "?".into(),
    }
}

fn n(e: Option<&Expr>) -> String {
    match e {
        Some(Expr::Num(x)) => expr::num(*x),
        Some(other) => other.text(),
        None => "?".into(),
    }
}

/// Where a region of the map is, to follow "you are".
fn region(e: Option<&Expr>) -> String {
    let known = match e {
        Some(Expr::Num(number)) => places::place(*number as i64),
        _ => None,
    };
    known.map_or_else(|| format!("in region {}", n(e)), str::to_owned)
}

/// The opposite of a question in words.
pub fn negated(text: &str) -> String {
    let subjects = ["you are ", "it is ", "someone is "];
    let subject = subjects.into_iter().find(|start| text.starts_with(start));
    match subject {
        Some(subject) => format!("{subject}not {}", &text[subject.len()..]),
        None => format!("not ({text})"),
    }
}

/// A question from [`crate::Odds::assumptions`] in words.
pub fn question(key: &str) -> String {
    let text = condition(&expr::expr(&format!("ai:{key}")));
    if text.is_empty() {
        return key.to_owned();
    }
    match text.strip_suffix(" > 0") {
        Some(timer) if timer.starts_with("timer #") => format!("{timer} runs"),
        _ => text,
    }
}

/// Words for an AI query such as `ai:GetDist(TARGET_ENE_0)`.
pub fn query(e: &Expr) -> Option<String> {
    let Expr::Method(_, name, a) = e else {
        return None;
    };
    Some(match name.as_str() {
        "GetDist" | "GetDistXZ" => "your distance".into(),
        "GetDistY" | "GetDistYSigned" => "your height difference".into(),
        "GetHpRate" if target(a.first()) == "it" => "its HP".into(),
        "GetHpRate" => "your HP".into(),
        "GetRandam_Int" | "GetRandam_Float" => format!("a roll {}–{}", n(a.first()), n(a.get(1))),
        "InsideRange" | "InsideDir" => String::new(),
        // How the chart asks a Dark Souls II state machine, which has no Lua.
        "IsInMode" => format!("it is in mode {}", n(a.first())),
        "IsInsideTarget" => match a.get(3) {
            Some(d) => format!(
                "you are in its {} {}° within {} m",
                dir(a.get(1)),
                n(a.get(2)),
                n(Some(d))
            ),
            None => format!("you are in its {} {}°", dir(a.get(1)), n(a.get(2))),
        },
        "IsInsideTargetEx" | "IsInsideTargetCustom" => format!(
            "you are in its {} {}° within {} m",
            dir(a.get(2)),
            n(a.get(3)),
            n(a.last())
        ),
        // Elden Ring's scripts keep the answer as "EnemyDown_Flg".
        "HasSpecialEffectId"
            if target(a.first()) == "you"
                && matches!(n(a.get(1)).as_str(), "30" | "90" | "6992") =>
        {
            "you are down".into()
        }
        "HasSpecialEffectId" => format!(
            "{} {} special effect {}",
            target(a.first()),
            if target(a.first()) == "you" {
                "have"
            } else {
                "has"
            },
            n(a.get(1))
        ),
        "HasSpecialEffectAttribute" => {
            format!("{} has effect attribute {}", target(a.first()), n(a.get(1)))
        }
        "GetNumber" => format!("AI memory #{}", n(a.first())),
        "GetStringIndexedNumber" => match a.first() {
            Some(Expr::Str(s)) => format!("AI value \"{s}\""),
            other => format!("AI value {}", n(other)),
        },
        "IsFinishTimer" => format!("timer #{} has run out", n(a.first())),
        "GetTimer" => format!("timer #{}", n(a.first())),
        "IsTargetGuard" => "you are guarding".into(),
        "IsBothHandMode" => "you are two-handing".into(),
        "IsInterupt" => match a.first() {
            Some(Expr::Name(i)) => interrupt(i),
            other => format!("interrupt {}", n(other)),
        },
        "GetEventRequest" => "an event request".into(),
        "GetMapHitRadius" => "its body radius".into(),
        "IsRiding" => "you are on Torrent".into(),
        "IsInsideTargetRegion" => {
            format!("{} {}", target_is(a.first()), region(a.get(1)))
        }
        "IsInsideMsbRegion" => format!(
            "{} {}, {} m to the {}",
            target_is(a.first()),
            region(a.last()),
            n(a.get(2)),
            dir(a.get(1))
        ),
        // It can have several, counted from 0.
        "IsInsideObserve" => match n(a.first()).parse::<u32>() {
            Ok(area @ 1..) => format!("someone is in its watch area {}", area + 1),
            _ => "someone is in its watch area".into(),
        },
        "IsEventFlag" => format!("event flag {} is on", n(a.first())),
        "SpaceCheck" => format!("there is room for {} m at {}°", n(a.get(1)), n(a.first())),
        "IsExistMeshOnLine" | "IsOnNearMeshByPos" => format!(
            "there is floor for {} m to its {}",
            n(a.get(2)),
            dir(a.get(1))
        ),
        "IsRideLargeSpaceFlag" => format!("{} in the open", target_is(a.first())),
        "GetTeamOrder" => "its part in the group".into(),
        "GetPartsDmg" => match a.first() {
            Some(Expr::Name(part)) => format!(
                "the damage to its {}",
                part.trim_start_matches("PARTS_IDX_").to_lowercase()
            ),
            other => format!("the damage to its part {}", n(other)),
        },
        "GetRemainingAttackCoolTime" => format!("the cooldown of attack {}", n(a.first())),
        "GetAttackPassedTime" => format!("the time since attack {}", n(a.first())),
        "GetSpecialEffectActivateInterruptType" => "the effect that started".into(),
        "GetSpecialEffectActivateInterruptId" => format!("effect {} started", n(a.first())),
        "GetNpcThinkParamID" => "its AI variant".into(),
        "IsVisibleTarget" => "it can see you".into(),
        "CheckDoesExistPath" => "it has a path to you".into(),
        "GetExcelParam" => match a.first() {
            Some(Expr::Name(p)) => format!(
                "AI param {}",
                p.trim_start_matches("AI_EXCEL_THINK_PARAM_TYPE__")
            ),
            other => format!("AI param {}", n(other)),
        },
        other => split_camel(other),
    })
}

pub fn interrupt(name: &str) -> String {
    let s = name.trim_start_matches("INTERUPT_");
    match s {
        "FindAttack" => "you start an attack".into(),
        "UseItem" => "you use an item".into(),
        "Shoot" => "you shoot".into(),
        "Damaged" => "it gets hit".into(),
        "GuardBreak" => "its guard is broken".into(),
        "MissSwing" => "your swing misses".into(),
        "SuccessGuard" => "it blocks your attack".into(),
        "ShootImpact" => "a shot lands near it".into(),
        "Inside_ObserveArea" => "you step into its watch area".into(),
        "ParryTiming" => "you could be parried".into(),
        "TargetOutOfRange" => "you get out of range".into(),
        "ActivateSpecialEffect" => "a watched special effect starts".into(),
        "GuardFinish" => "you lower your guard".into(),
        "LoseSightTarget" => "it loses sight of you".into(),
        other => split_camel(other).to_lowercase(),
    }
}

fn split_camel(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c == '_' {
            out.push(' ');
            continue;
        }
        if i > 0 && c.is_ascii_uppercase() && !out.ends_with(' ') {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// A condition as a question ("you are within 4 m?").
pub fn condition(e: &Expr) -> String {
    match e {
        Expr::Not(x) => match &**x {
            Expr::Not(inner) => condition(inner),
            Expr::Bin(Bin::Eq, l, r) if matches!(**r, Expr::Bool(false)) => condition(l),
            Expr::Bin(Bin::Eq, l, r) if matches!(**r, Expr::Bool(true)) => {
                format!("not ({})", condition(l))
            }
            _ => format!("not ({})", condition(x)),
        },
        Expr::Bin(Bin::And, x, y) => format!("{} and {}", condition(x), condition(y)),
        Expr::Bin(Bin::Or, x, y) => format!("{} or {}", condition(x), condition(y)),
        Expr::Bin(op @ (Bin::Eq | Bin::Ne), x, y) if matches!(**y, Expr::Bool(_)) => {
            let Expr::Bool(v) = **y else { unreachable!() };
            let positive = v == (*op == Bin::Eq);
            let inner = condition(x);
            if positive {
                inner
            } else {
                format!("not ({inner})")
            }
        }
        Expr::Bin(op @ (Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne), x, y) => {
            let (x, y, op) = match (&**x, &**y) {
                (l @ Expr::Num(_), r) => (r, l, flip(*op)),
                (l, r) => (l, r, *op),
            };
            let value = match y {
                Expr::Num(v) => expr::num(*v),
                other => term(other),
            };
            let subject = term(x);
            if let Expr::Method(_, m, a) = x {
                if m == "GetRandam_Int"
                    && let (Some(Expr::Num(lo)), Some(Expr::Num(hi)), Expr::Num(c)) =
                        (a.first(), a.get(1), y)
                {
                    let chance = eval::chance((lo.min(*hi), lo.max(*hi), true), op, *c);
                    return format!("{}% chance", expr::num((chance * 100.0).round()));
                }
                if m == "GetDist" || m == "GetDistXZ" {
                    return format!("distance {} {value}", sym(op));
                }
                if m == "GetHpRate" {
                    let pct = match y {
                        Expr::Num(v) => format!("{}%", expr::num(v * 100.0)),
                        other => other.text(),
                    };
                    return format!("{subject} {} {pct}", sym(op));
                }
            }
            format!("{subject} {} {value}", sym(op))
        }
        Expr::Call(f, a) if matches!(&**f, Expr::Name(n) if n == "InsideRange" || n == "InsideDir") =>
        {
            let side = |deg: f64| match deg.rem_euclid(360.0) {
                d if d < 22.5 || d >= 337.5 => "front",
                d if d < 67.5 => "front-right",
                d if d < 112.5 => "right",
                d if d < 157.5 => "back-right",
                d if d < 202.5 => "back",
                d if d < 247.5 => "back-left",
                d if d < 292.5 => "left",
                _ => "front-left",
            };
            let num = |e: Option<&Expr>| match e {
                Some(Expr::Num(x)) => Some(*x),
                Some(Expr::Neg(x)) => match &**x {
                    Expr::Num(x) => Some(-x),
                    _ => None,
                },
                _ => None,
            };
            match (num(a.get(2)), num(a.get(3))) {
                (Some(c), Some(w)) => {
                    let (c, w) = (&c, &w);
                    let max = a
                        .get(5)
                        .map(|m| format!(" within {} m", term(m)))
                        .unwrap_or_default();
                    format!("you are in its {} {}°{max}", side(*c), expr::num(*w))
                }
                _ => e.text(),
            }
        }
        other => term(other),
    }
}

fn sym(op: Bin) -> &'static str {
    match op {
        Bin::Lt => "<",
        Bin::Le => "≤",
        Bin::Gt => ">",
        Bin::Ge => "≥",
        Bin::Eq => "is",
        Bin::Ne => "is not",
        _ => op.text(),
    }
}

fn flip(op: Bin) -> Bin {
    match op {
        Bin::Lt => Bin::Gt,
        Bin::Le => Bin::Ge,
        Bin::Gt => Bin::Lt,
        Bin::Ge => Bin::Le,
        o => o,
    }
}

fn term(e: &Expr) -> String {
    match e {
        Expr::Name(name) if name == "ROLE_TYPE_Torimaki" => return "to surround you".into(),
        Expr::Name(name) if name == "ROLE_TYPE_Kankyaku" => return "to look on".into(),
        Expr::Name(name) if name.starts_with("PARTS_DMG_") => {
            return name.trim_start_matches("PARTS_DMG_").to_lowercase();
        }
        _ => {}
    }
    query(e).unwrap_or_else(|| e.text())
}

/// A state group id as people write it. Ids just below `i32::MAX` are the shared
/// subroutine machines that ESD tools (esdtool) call `x0`, `x1`, … (`0x7FFFFFFF - n`).
pub fn esd_group(id: &str) -> String {
    match id.parse::<i64>() {
        Ok(n) if (0x7FFF_FF00..=0x7FFF_FFFF).contains(&n) => format!("x{}", 0x7FFF_FFFF - n),
        _ => id.to_owned(),
    }
}

#[cfg(test)]
mod esd_tests {
    use super::*;

    #[test]
    fn shared_state_groups_have_short_names() {
        assert_eq!(esd_group("2147483647"), "x0");
        assert_eq!(esd_group("12"), "12");
    }
}
