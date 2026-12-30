//! What a status code from a screenshot says, in words.
use veyveytool_core::{desktop_hotkeys::display_name, route::game_id};

/// Something that was on, and how.
type Entry = (String, &'static str);

/// The game with everything that was on.
pub fn read(code: &str) -> Result<(String, Vec<Entry>), &'static str> {
    let (id, status) = veyveytool_status_code::decode(code)?;
    let game = (veyveytool_core::custom::GAMES.into_iter())
        .find(|game| game_id(*game) == id)
        .map_or_else(|| id.to_owned(), |game| game.to_string());
    let entries = status.entries().map(|(name, state)| match state {
        Some(state) => (name.to_owned(), state.label()),
        None => (label(name), "on"),
    });
    Ok((game, entries.collect()))
}

/// Commands have names of their own, the rest is its key.
fn label(key: &str) -> String {
    let name = display_name(key);
    if name != key {
        return name;
    }
    let mut chars = key.chars();
    let first = chars.next().map(|first| first.to_ascii_uppercase());
    (first.into_iter().chain(chars))
        .map(|c| if c == '-' { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_code_becomes_words() {
        let (game, entries) = super::read(" V1-BEHDgJxHEw ").unwrap();
        assert_eq!(game, "Elden Ring");
        let expected = [
            ("Poise viewer".to_owned(), "viewed"),
            ("No Death".to_owned(), "on"),
        ];
        assert_eq!(entries, expected);
        assert_eq!(super::label("camera-hud-hidden"), "Camera hud hidden");
    }
}
