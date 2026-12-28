//! What the code of a state machine calls its groups, states and memory.
use super::{Kind, Scope};
use std::ops::Bound;

const GROUP: &str = "StateGroup_";
/// Groups that run others count down from here: `x0`, `x1`, …
const PARTS: i64 = 0x7FFF_FFFF;
/// Groups up to here are modes.
const MODES: i64 = 1_000_000;

/// Whether the functions of the script are groups of states.
pub(crate) fn are_in(scope: &Scope) -> bool {
    let from = (Bound::Included(GROUP), Bound::Unbounded);
    let first = scope.functions.range::<str, _>(from).next();
    first.is_some_and(|name| name.starts_with(GROUP))
}

/// `StateGroup_2147483618` as people write it: `x29`, and `Mode 10` for the
/// ones an enemy is in by itself.
pub fn group_name(raw: &str) -> String {
    let raw = raw.trim_start_matches(GROUP);
    match raw.parse::<i64>() {
        Ok(id) if id < MODES => format!("Mode {id}"),
        Ok(id) if (0..256).contains(&(PARTS - id)) => format!("x{}", PARTS - id),
        _ => raw.to_owned(),
    }
}

/// The symbol a name in the code stands for, with its raw name.
pub(crate) fn symbol(scope: &Scope, name: &str) -> Option<(Kind, String)> {
    let at = name.find(|c: char| c.is_ascii_digit())?;
    let (word, digits) = name.split_at(at);
    let number: i64 = digits.parse().ok()?;
    let group = |id: i64| {
        let raw = format!("{GROUP}{id}");
        let known = scope.functions.contains(&raw);
        known.then_some((Kind::StateGroup, raw))
    };
    match word {
        "x" => group(PARTS - number).or_else(|| group(number)),
        "Mode" => group(number),
        // As in the words of the chart: "Counter #5".
        "counter" => Some((Kind::Memory, digits.to_owned())),
        "timer" => Some((Kind::Timer, digits.to_owned())),
        "state" => Some((Kind::State, digits.to_owned())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::{Book, Kind, Scope, symbols};

    fn scope() -> Scope {
        Scope {
            game: "ds2".into(),
            script: "318000:ai318000.esd".into(),
            function: Some("StateGroup_2147483618".into()),
            locals: ["distance".to_owned()].into(),
            functions: ["StateGroup_10", "StateGroup_2147483618"]
                .map(str::to_owned)
                .into(),
        }
    }

    #[test]
    fn names_stay_in_the_code_of_states() {
        let scope = scope();
        let mut book = Book::default();
        for (kind, raw, name) in [
            (Kind::StateGroup, "StateGroup_2147483618", "CloseCombat"),
            (Kind::StateGroup, "StateGroup_10", "Idle"),
            (Kind::Memory, "5", "spent"),
            (Kind::Timer, "3", "since roar"),
            (Kind::State, "12", "Walk up"),
        ] {
            book.set(scope.key(kind, raw), name).unwrap();
        }
        let code = "if counter5 == 1 and timer3 > 2 then x29(roll5) Mode10() goto state12 x7() end";
        assert_eq!(
            book.render_lua(&scope, code).text,
            "if spent == 1 and since_roar > 2 then CloseCombat(roll5) Idle() goto Walk_up x7() end"
        );
        // The chart has words for the same things.
        assert_eq!(
            book.render(&scope, "Counter #5 = 1, Roll #5, Timer #3 > 2")
                .text,
            "Counter spent = 1, Roll #5, Timer since roar > 2"
        );
        let group = scope.key(Kind::StateGroup, "StateGroup_2147483618");
        assert_eq!(group.describe(), "x29");
        assert_eq!(super::group_name("StateGroup_10"), "Mode 10");
    }

    #[test]
    fn other_scripts_have_no_states() {
        let scope = Scope {
            functions: ["Activate".to_owned()].into(),
            ..scope()
        };
        let found = symbols(&scope, "x29 = counter5");
        assert!(found.iter().all(|symbol| symbol.key.kind == Kind::Global));
    }
}
