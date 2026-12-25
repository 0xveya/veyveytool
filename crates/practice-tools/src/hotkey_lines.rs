//! ERTool and DS3Tool have a hotkey per line, like `CTRL SHIFT F5 NO_DEATH`.
use crate::{Found, Key};

pub fn read(text: &str, found: &mut Found) {
    for line in text.lines().map(str::trim) {
        if [";", "#", "//"].iter().any(|mark| line.starts_with(mark)) {
            continue;
        }
        let words: Vec<_> = line.split_whitespace().collect();
        // The modifiers and the key come first, some actions take a number.
        let is_action = |word: &&str| {
            let is_named = |(name, ..): &(&str, _, _)| name == word;
            found.tool.actions().iter().any(is_named) || word.contains('_')
        };
        let is_name = |word: &&str| word.len() > 1 && word.chars().all(char::is_alphabetic);
        let at = (words.iter().position(is_action)).or_else(|| words.iter().rposition(is_name));
        let Some((keys, [action, rest @ ..])) = at.map(|at| words.split_at(at)) else {
            continue;
        };
        if keys.is_empty() {
            continue;
        }
        let spelled = keys.join("+");
        let key = Key::from_names(keys.iter().copied());
        match rest.first() {
            Some(number) => found.bind(&format!("{action} {number}"), key, &spelled),
            None => found.bind(action, key, &spelled),
        }
    }
}
