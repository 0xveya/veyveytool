//! The questions a script puts in its own words, `ai:IsFinishTimer(3)`, as
//! the facts a chart shows: "Timer #3 over".
use super::{compared, plain, sign};
use crate::expr::{self, Bin, Expr};
use crate::places;

/// A fact and its opposite.
struct Fact(String, String);

impl Fact {
    fn new(yes: impl Into<String>, no: impl Into<String>) -> Self {
        Self(yes.into(), no.into())
    }

    /// "On a ladder" and "Not on a ladder", also of the player.
    fn is(who: &str, what: &str) -> Self {
        Self::new(capital(&format!("{who}{what}")), {
            capital(&format!("{who}not {what}"))
        })
    }
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn say(value: Option<&Expr>) -> String {
    value.map_or_else(String::new, |value| plain(&value.text()))
}

/// Whose it is, unless it is the enemy's.
fn who(target: Option<&Expr>) -> String {
    match target {
        Some(Expr::Name(name)) if name == "TARGET_SELF" => String::new(),
        Some(Expr::Name(name)) if name == "TARGET_ENE_0" => "player ".into(),
        other => format!("{} ", say(other)),
    }
}

fn side(dir: Option<&Expr>) -> String {
    let dir = say(dir);
    super::side(&dir).to_owned()
}

/// A place of the map by its name, or the number of its region.
fn region(id: Option<&Expr>) -> String {
    let known = match id {
        Some(Expr::Num(number)) => places::place(*number as i64),
        _ => None,
    };
    known.map_or_else(|| format!("in region {}", say(id)), str::to_owned)
}

/// `SP_EFFECT_TYPE_SLEEP` as "sleep".
fn ending(name: Option<&Expr>, start: &str) -> String {
    let name = say(name);
    name.strip_prefix(start)
        .map_or(name.clone(), |end| end.to_lowercase().replace('_', " "))
}

/// What is asked for a yes or no.
fn fact(asked: &Expr) -> Option<Fact> {
    let Expr::Method(_, name, args) = asked else {
        return None;
    };
    let (first, second, last) = (args.first(), args.get(1), args.last());
    Some(match name.as_str() {
        "IsFinishTimer" => {
            let timer = format!("Timer #{}", say(first));
            Fact::new(format!("{timer} over"), format!("{timer} running"))
        }
        "IsEventFlag" => {
            let flag = format!("Event flag {}", say(first));
            Fact::new(format!("{flag} on"), format!("{flag} off"))
        }
        "IsLadderAct" => Fact::is(&who(first), "on a ladder"),
        "IsRiding" => Fact::is(&who(first), "riding"),
        "IsTargetGuard" => Fact::is(&who(first), "guarding"),
        "IsBothHandMode" => Fact::is(&who(first), "two-handing"),
        "IsInsideTargetRegion" => Fact::is(&who(first), &region(second)),
        "IsInsideMsbRegion" => {
            let from = format!("{} m {}", say(args.get(2)), side(second));
            Fact::is(&who(first), &format!("{from}: {}", region(last)))
        }
        "IsInsideObserve" => {
            let area = format!("Watch area #{}", say(first));
            Fact::new(format!("{area} entered"), format!("{area} empty"))
        }
        "IsTargetOutOfRangeInterruptSlot" => {
            let range = format!("Range #{}", say(first));
            Fact::new(format!("{range} left"), format!("{range} not left"))
        }
        "HasSpecialEffectAttribute" => {
            let what = ending(second, "SP_EFFECT_TYPE_");
            let who = who(first);
            Fact::new(
                capital(&format!("{who}status: {what}")),
                capital(&format!("{who}status not: {what}")),
            )
        }
        _ => return None,
    })
}

/// The other way round: `3 < x` is `x > 3`.
fn turned(op: Bin) -> Bin {
    match op {
        Bin::Lt => Bin::Gt,
        Bin::Le => Bin::Ge,
        Bin::Gt => Bin::Lt,
        Bin::Ge => Bin::Le,
        op => op,
    }
}

pub(super) fn opposite(op: Bin) -> Option<Bin> {
    Some(match op {
        Bin::Lt => Bin::Ge,
        Bin::Le => Bin::Gt,
        Bin::Gt => Bin::Le,
        Bin::Ge => Bin::Lt,
        Bin::Eq => Bin::Ne,
        Bin::Ne => Bin::Eq,
        _ => return None,
    })
}

pub(super) fn written(op: Bin) -> &'static str {
    match op {
        Bin::Lt => "<",
        Bin::Le => sign("<="),
        Bin::Gt => ">",
        Bin::Ge => sign(">="),
        Bin::Ne => sign("~="),
        _ => sign("=="),
    }
}

/// The last weight of `fate <= Act01Per + Act02Per`: the ones before it were
/// asked for already.
fn weight(roll: &Expr, op: Bin, limit: &Expr) -> Option<String> {
    let Expr::Name(roll) = roll else { return None };
    if op != Bin::Le {
        return None;
    }
    let named = |part: &Expr| match part {
        Expr::Name(name) => Some(name.clone()),
        _ => None,
    };
    match limit {
        Expr::Bin(Bin::Add, before, last) => {
            let mut before = &**before;
            while let Expr::Bin(Bin::Add, rest, one) = before {
                named(one)?;
                before = rest;
            }
            named(before)?;
            named(last)
        }
        limit if roll.starts_with("fate") => named(limit),
        _ => None,
    }
}

/// What a value is called, and whether `:` stands for "is".
fn value(asked: &Expr) -> Option<(String, bool)> {
    let Expr::Method(_, name, args) = asked else {
        return None;
    };
    Some(match name.as_str() {
        "GetTeamOrder" => ("Group role".into(), true),
        "GetNpcThinkParamID" => ("Think param".into(), true),
        "GetSubGoalNum" => ("Moves left".into(), false),
        "GetTimer" => (format!("Timer #{}", say(args.first())), false),
        "GetExistMeshOnLineDistEx" | "GetExistMeshOnLineDist" => {
            let who = who(args.first());
            let room = format!("{who}room {}", side(args.get(1)));
            (capital(&room), false)
        }
        _ => return None,
    })
}

fn comparison(op: Bin, left: &Expr, right: &Expr, not: bool) -> Option<String> {
    let is_constant = matches!(left, Expr::Num(_) | Expr::Bool(_) | Expr::Neg(_));
    let (op, left, right) = match is_constant {
        true => (turned(op), right, left),
        false => (op, left, right),
    };
    if let Expr::Bool(wanted) = right {
        let same = match op {
            Bin::Eq => *wanted,
            Bin::Ne => !*wanted,
            _ => return None,
        };
        return said(left, same == not);
    }
    if let (Some(last), false) = (weight(left, op, right), not) {
        return Some(format!("Random: weight {last}"));
    }
    let flipped = opposite(op)?;
    let op = if not { flipped } else { op };
    let (name, is) = value(left).unwrap_or_else(|| (say(Some(left)), false));
    let zero = matches!(right, Expr::Num(number) if *number == 0.);
    if zero && name.starts_with("Timer") {
        match op {
            Bin::Le | Bin::Eq => return Some(format!("{name} over")),
            Bin::Gt | Bin::Ne => return Some(format!("{name} running")),
            _ => {}
        }
    }
    let right = match ending(Some(right), "ROLE_TYPE_") {
        role if is => capital(&role),
        _ => say(Some(right)),
    };
    Some(match op {
        Bin::Eq if is => format!("{name}: {right}"),
        op => format!("{name} {} {right}", written(op)),
    })
}

fn said(asked: &Expr, not: bool) -> Option<String> {
    match asked {
        Expr::Not(asked) => said(asked, !not),
        Expr::Bin(op, left, right) => comparison(*op, left, right, not),
        asked => {
            let Fact(yes, no) = fact(asked)?;
            Some(if not { no } else { yes })
        }
    }
}

/// The fact in `text`, or its opposite.
pub(super) fn asked(text: &str, not: bool) -> String {
    if let Some(fact) = super::states::asked(text, not) {
        return fact;
    }
    said(&expr::expr(text), not).unwrap_or_else(|| {
        let text = compared(&plain(text));
        if not { format!("Not: {text}") } else { text }
    })
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn calls_of_the_script_are_facts() {
        for (text, yes, no) in [
            ("ai:IsFinishTimer(3)", "Timer #3 over", "Timer #3 running"),
            (
                "ai:IsFinishTimer(3) == true",
                "Timer #3 over",
                "Timer #3 running",
            ),
            ("ai:GetTimer(3) <= 0", "Timer #3 over", "Timer #3 running"),
            ("0 < ai:GetTimer(3)", "Timer #3 running", "Timer #3 over"),
            (
                "ai:IsEventFlag(12) == false",
                "Event flag 12 off",
                "Event flag 12 on",
            ),
            (
                "ai:IsLadderAct(TARGET_SELF)",
                "On a ladder",
                "Not on a ladder",
            ),
            (
                "ai:IsRiding(TARGET_ENE_0)",
                "Player riding",
                "Player not riding",
            ),
            (
                "ai:IsInsideTargetRegion(TARGET_ENE_0, 7)",
                "Player in region 7",
                "Player not in region 7",
            ),
            (
                "ai:HasSpecialEffectAttribute(TARGET_SELF, SP_EFFECT_TYPE_SLEEP) == true",
                "Status: sleep",
                "Status not: sleep",
            ),
            (
                "ai:GetTeamOrder(ORDER_TYPE_Role) == ROLE_TYPE_Torimaki",
                "Group role: Torimaki",
                "Group role ≠ Torimaki",
            ),
            (
                "ai:GetNpcThinkParamID() ~= 528000",
                "Think param ≠ 528000",
                "Think param: 528000",
            ),
            (
                "3 <= ai:GetExistMeshOnLineDistEx(TARGET_SELF, AI_DIR_TYPE_B, 3, 1, 0)",
                "Room behind ≥ 3",
                "Room behind < 3",
            ),
        ] {
            assert_eq!(asked(text, false), yes, "{text}");
            assert_eq!(asked(text, true), no, "not {text}");
        }
    }

    #[test]
    fn a_roll_names_the_weight_it_can_hit() {
        assert_eq!(
            asked("fateAct <= Act01Per + Act02Per + Act03Per", false),
            "Random: weight Act03Per"
        );
        assert_eq!(
            asked("fateAct <= Act01Per", false),
            "Random: weight Act01Per"
        );
        assert_eq!(asked("R3 <= R4", false), "R3 ≤ R4");
    }

    #[test]
    fn what_is_not_known_stays_as_it_is() {
        assert_eq!(asked("CanStepB == 0", false), "CanStepB = 0");
        assert_eq!(asked("CanStepB == 0", true), "CanStepB ≠ 0");
        assert_eq!(asked("0 <= R3", false), "R3 ≥ 0");
        assert_eq!(asked("Some_Act(ai, goal)", true), "Not: Some_Act(ai, goal)");
    }
}
