//! Plain-English conditions and statements for the fight flowchart.
use crate::eval;
use crate::expr::{self, Bin, Expr, Stmt};
use crate::places;
use std::collections::HashMap;

/// Names bound to a sensor or roll anywhere in the function
/// (`targetDist = ai:GetDist(TARGET_ENE_0)`), substituted into conditions.
pub type Bindings = HashMap<String, Expr>;

pub fn bindings(texts: impl Iterator<Item = String>) -> Bindings {
    let mut out = Bindings::new();
    for t in texts {
        if let Stmt::Assign(targets, values) = expr::stmt(&t) {
            for (target, value) in targets.iter().zip(values) {
                if let Expr::Name(n) = target
                    && matches!(value, Expr::Method(..) | Expr::Call(..))
                {
                    out.entry(n.clone()).or_insert(value);
                }
            }
        }
    }
    out
}

fn resolve<'a>(e: &'a Expr, b: &'a Bindings) -> &'a Expr {
    match e {
        Expr::Name(n) => b.get(n).unwrap_or(e),
        _ => e,
    }
}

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
    let text = condition(&expr::expr(&format!("ai:{key}")), &Bindings::new());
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
pub fn condition(e: &Expr, b: &Bindings) -> String {
    match e {
        Expr::Not(x) => match &**x {
            Expr::Not(inner) => condition(inner, b),
            Expr::Bin(Bin::Eq, l, r) if matches!(**r, Expr::Bool(false)) => condition(l, b),
            Expr::Bin(Bin::Eq, l, r) if matches!(**r, Expr::Bool(true)) => {
                format!("not ({})", condition(l, b))
            }
            _ => format!("not ({})", condition(x, b)),
        },
        Expr::Bin(Bin::And, x, y) => format!("{} and {}", condition(x, b), condition(y, b)),
        Expr::Bin(Bin::Or, x, y) => format!("{} or {}", condition(x, b), condition(y, b)),
        Expr::Bin(op @ (Bin::Eq | Bin::Ne), x, y) if matches!(**y, Expr::Bool(_)) => {
            let Expr::Bool(v) = **y else { unreachable!() };
            let positive = v == (*op == Bin::Eq);
            let inner = condition(x, b);
            if positive {
                inner
            } else {
                format!("not ({inner})")
            }
        }
        Expr::Bin(op @ (Bin::Lt | Bin::Le | Bin::Gt | Bin::Ge | Bin::Eq | Bin::Ne), x, y) => {
            let (x, y, op) = match (resolve(x, b), resolve(y, b)) {
                (l @ Expr::Num(_), r) => (r, l, flip(*op)),
                (l, r) => (l, r, *op),
            };
            let value = match y {
                Expr::Num(v) => expr::num(*v),
                other => term(other, b),
            };
            let subject = term(x, b);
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
                        .map(|m| format!(" within {} m", term(m, b)))
                        .unwrap_or_default();
                    format!("you are in its {} {}°{max}", side(*c), expr::num(*w))
                }
                _ => e.text(),
            }
        }
        other => term(resolve(other, b), b),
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

fn term(e: &Expr, b: &Bindings) -> String {
    let e = resolve(e, b);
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

/// A statement as a flowchart line, or `None` when it is bookkeeping.
pub fn statement(text: &str, weights: Option<&str>, b: &Bindings) -> Option<String> {
    match expr::stmt(text) {
        Stmt::Assign(targets, values) => {
            let (t, v) = (targets.first()?, values.first()?);
            if let (Expr::Index(tab, k), Some(w)) = (t, weights)
                && matches!(&**tab, Expr::Name(n) if n == w)
            {
                let act = match &**k {
                    Expr::Num(x) if *x >= 0. && x.fract() == 0. => format!("{:02}", *x as u32),
                    _ => k.text(),
                };
                return Some(match v {
                    Expr::Call(f, a) if matches!(&**f, Expr::Name(n) if n == "SetCoolTime") => {
                        format!(
                            "Act {} not within {}s after {}",
                            act,
                            n(a.get(3)),
                            n(a.get(2))
                        )
                    }
                    Expr::Num(x) if *x <= 0.0 => return None,
                    Expr::Num(x) => format!("Act {act} · relative weight {}", expr::num(*x)),
                    other => format!("Act {act} · relative weight {}", term(other, b)),
                });
            }
            if let Expr::Method(_, m, a) = v
                && m == "SetNumber"
            {
                return Some(format!("Remember #{} = {}", n(a.first()), n(a.get(1))));
            }
            None
        }
        Stmt::Call(Expr::Method(_, m, a)) => match m.as_str() {
            "AddSubGoal" | "AddTopGoal" => {
                let goal = match a.first() {
                    Some(Expr::Name(g)) => g.clone(),
                    _ => String::new(),
                };
                let anim = match a.get(2) {
                    Some(Expr::Num(x)) => Some(*x),
                    _ => None,
                };
                Some(crate::Step::from_goal(&goal, anim, &[]).describe())
            }
            "SetNumber" => Some(format!("Remember #{} = {}", n(a.first()), n(a.get(1)))),
            "SetTimer" => Some(format!("Start timer #{} ({}s)", n(a.first()), n(a.get(1)))),
            "Replanning" => Some("Re-plan".into()),
            _ => None,
        },
        Stmt::Call(Expr::Call(f, a)) => {
            let name = match &*f {
                Expr::Name(n) => n.clone(),
                other => other.text(),
            };
            match name.as_str() {
                "Approach_Act" | "Approach_and_Attack_Act" => {
                    let mut s =
                        format!("Close to {} m (runs beyond {} m)", n(a.get(2)), n(a.get(3)));
                    if name == "Approach_and_Attack_Act" {
                        s.push_str(&format!(", then attack {}", n(a.get(5))));
                    }
                    Some(s)
                }
                "Approach_Act_Flex" => Some(format!("Close to {} m", term(a.get(2)?, b))),
                n if n.ends_with("Battle_Activate") => Some("Pick an act by weight".into()),
                n if n.contains("_Act") => Some(format!("Run {n}")),
                _ => None,
            }
        }
        _ => None,
    }
}

/// DS2 AI query names from ESDLang's ESDScriptingDocumentation_AI.json.
/// https://github.com/thefifthmatt/ESDLang/blob/master/dist/ESDScriptingDocumentation_AI.json
fn esd_query(id: &str) -> Option<&'static str> {
    Some(match id {
        "f1" => "Random value",
        "f2" => "Timer",
        "f3" => "Time in this state",
        "f6" => "Event flag",
        "f5000" => "Ready to attack",
        "f5001" => "Under attack",
        "f5003" => "Dodging",
        "f5004" => "Defending",
        "f5005" => "Taking damage",
        "f5006" => "Attacking",
        "f5011" => "Waiting",
        "f5023" => "Stunned",
        "f5072" => "Has special effect",
        "f5200" => "HP",
        "f5621" => "Grounded",
        "f5900" => "Shared flag",
        "f5901" => "Substate",
        "f5902" => "NPC action",
        "f5910" => "Boss battle active",
        "f7001" | "f7006" => "distance",
        "f7002" => "Target angle",
        "f7007" => "Target height difference",
        "f7008" => "Target HP",
        "f7082" => "Wall in front",
        "f7302" => "Locked on",
        _ => return None,
    })
}

/// DS2 conditions use C-style operators and temporary expression registers.
pub fn esd_condition(text: &str) -> String {
    fn describe(e: &Expr) -> String {
        match e {
            Expr::Bin(op @ (Bin::Eq | Bin::Ne), l, r)
                if matches!(&**r, Expr::Num(n) if *n == 0.)
                    && matches!(
                        &**l,
                        Expr::Bin(
                            Bin::Eq
                                | Bin::Ne
                                | Bin::Lt
                                | Bin::Le
                                | Bin::Gt
                                | Bin::Ge
                                | Bin::And
                                | Bin::Or,
                            ..
                        )
                    ) =>
            {
                let text = describe(l);
                if *op == Bin::Ne {
                    text
                } else {
                    format!("not ({text})")
                }
            }
            Expr::Bin(op @ (Bin::Eq | Bin::Ne), l, r)
                if matches!(&**r, Expr::Num(n) if *n == 0.)
                    && matches!(&**l, Expr::Call(f, _) if matches!(&**f, Expr::Name(n) if matches!(n.as_str(), "f5000" | "f5001" | "f5003" | "f5004" | "f5005" | "f5006" | "f5011" | "f5023" | "f5621" | "f5910" | "f7082" | "f7302"))) =>
            {
                let text = describe(l);
                if *op == Bin::Ne {
                    text
                } else {
                    format!("not ({text})")
                }
            }
            Expr::Bin(Bin::And, l, r) => format!("{} and {}", describe(l), describe(r)),
            Expr::Bin(Bin::Or, l, r) => format!("{} or {}", describe(l), describe(r)),
            Expr::Bin(op, l, r) => format!("{} {} {}", describe(l), sym(*op), describe(r)),
            Expr::Call(f, a) => {
                if let Expr::Name(name) = &**f
                    && let Some(label) = esd_query(name)
                {
                    if matches!(name.as_str(), "f6" | "f5900") {
                        return format!("{label} #{}", n(a.first()));
                    }
                    return label.into();
                }
                e.text()
            }
            Expr::Not(x) => format!("not ({})", describe(x)),
            other => other.text(),
        }
    }
    let mut normalized = text
        .replace("&&", " and ")
        .replace("||", " or ")
        .replace("!=", "~=");
    for i in 0..8 {
        normalized = normalized.replace(&format!("r{i} = "), "");
    }
    let parsed = expr::expr(&normalized);
    if matches!(parsed, Expr::Opaque(_)) {
        let mut text = normalized;
        // Keep unfamiliar expressions intact, but name the queries we know.
        for id in [
            "f1", "f2", "f3", "f6", "f5000", "f5001", "f5003", "f5004", "f5005", "f5006", "f5011",
            "f5023", "f5072", "f5200", "f5621", "f5900", "f5901", "f5902", "f5910", "f7001",
            "f7002", "f7006", "f7007", "f7008", "f7082", "f7302",
        ] {
            text = text.replace(
                &format!("{id}("),
                &format!("{} (", esd_query(id).expect("known query")),
            );
        }
        text
    } else {
        describe(&parsed)
    }
}

/// A state group id as people write it. Ids just below `i32::MAX` are the shared
/// subroutine machines that ESD tools (esdtool) call `x0`, `x1`, … (`0x7FFFFFFF - n`).
pub fn esd_group(id: &str) -> String {
    match id.parse::<i64>() {
        Ok(n) if (0x7FFF_FF00..=0x7FFF_FFFF).contains(&n) => format!("x{}", 0x7FFF_FFFF - n),
        _ => id.to_owned(),
    }
}

pub fn esd_statement(text: &str) -> String {
    if let Some(call) = text.strip_prefix("StateGroup_")
        && let Some((id, args)) = call.split_once('(')
    {
        let args = args.trim_end_matches(')');
        let group = esd_group(id);
        return if id == "2147483645" {
            format!("Go to state group {}", esd_group(args))
        } else if args.is_empty() {
            format!("Run state group {group}")
        } else {
            format!("Run state group {group} ({args})")
        };
    }
    text.to_owned()
}

#[cfg(test)]
mod esd_tests {
    use super::*;

    #[test]
    fn state_conditions_and_group_transfers() {
        assert_eq!(
            esd_condition("((f5900(0) == 0) != 0) && ((r0 = f5621()) != 0)"),
            "Shared flag #0 is 0 and Grounded"
        );
        assert_eq!(esd_condition("f7001(0) <= 5"), "distance ≤ 5");
        assert_eq!(
            esd_statement("StateGroup_2147483645(10)"),
            "Go to state group 10"
        );
        assert_eq!(
            esd_statement("StateGroup_2147483642()"),
            "Run state group x5"
        );
        assert_eq!(esd_group("2147483647"), "x0");
        assert_eq!(esd_group("12"), "12");
    }
}
