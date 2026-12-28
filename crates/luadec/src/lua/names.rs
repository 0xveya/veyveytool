//! Names that every script shares, for what a compiled one no longer has.

/// Words that can't be names.
pub(crate) fn is_name(text: &str) -> bool {
    crate::decompile::is_ident(text)
}

/// The name of parameter `index` of `count` when the function is one the game
/// calls, or an `ActNN` that `Common_Battle_Activate` does. All scripts whose
/// names survived use these same ones for them.
pub(super) fn parameter(function: &str, count: usize, index: usize) -> Option<&'static str> {
    const GOAL: [&str; 4] = ["self", "ai", "goal", "num"];
    const ACT: [&str; 3] = ["ai", "goal", "paramTbl"];
    let names: &[&str] = match function.rsplit_once(['_', '.', ':']) {
        Some(("Goal", "Initialize")) if count == 4 => &GOAL,
        Some(("Goal", "Activate" | "Update" | "Terminate" | "Interrupt")) if count == 3 => {
            &GOAL[..3]
        }
        Some((_, act)) if count == 3 && is_act(act) => &ACT,
        Some((rest, "AdjustSpace")) if count == 3 && rest.ends_with("_ActAfter") => &ACT,
        Some((_, "Logic")) if count == 1 => &ACT[..1],
        Some((_, "Activate" | "Update" | "Terminate" | "Interupt" | "Interrupt")) if count == 2 => {
            &ACT[..2]
        }
        _ => &[],
    };
    names.get(index).copied()
}

/// `Act01`.
fn is_act(name: &str) -> bool {
    (name.strip_prefix("Act")).is_some_and(|number| {
        !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}
