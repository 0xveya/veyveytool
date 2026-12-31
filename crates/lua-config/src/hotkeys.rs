//! Global hotkeys, which have a line each instead of a table.
use crate::acts::Command;
use veyveytool_core::{
    custom::GAMES,
    desktop_hotkeys::{Hotkey, combination, games_with},
    route::game_id,
    settings::Part,
};

/// What's said about a hotkey besides its key and its command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Extra {
    /// Every game that has the command, if there are none.
    pub games: Vec<String>,
    pub pad: String,
}

pub(crate) fn hotkey(combo: String, command: Command, extra: Extra) -> Hotkey {
    let mut games = match extra.games.is_empty() {
        true => games_of(&command.name),
        false => extra.games,
    };
    let game = games.last().cloned().unwrap_or_default();
    if games.len() == 1 {
        games.clear();
    }
    Hotkey {
        game,
        games,
        command: command.name,
        value: command.value,
        combo,
        pad: extra.pad,
    }
}

fn games_of(command: &str) -> Vec<String> {
    match games_with(command) {
        none if none.is_empty() => GAMES.map(|game| game_id(game).to_owned()).into(),
        games => games,
    }
}

/// Those the app has by itself.
pub(crate) fn usual_hotkeys(part: Option<&Part>) -> Vec<Hotkey> {
    let entries = || part?.defaults().ok()?.remove("entries")?.try_into().ok();
    entries().unwrap_or_default()
}

/// Whether both do the same, whichever of its games one was picked for.
pub(crate) fn is_same(one: &Hotkey, other: &Hotkey) -> bool {
    let game = other.game.clone();
    let has_games = !one.games.is_empty();
    one == other
        || has_games
            && Hotkey {
                game,
                ..one.clone()
            } == *other
}

/// Whether both can't be there, as one key does one thing in a game.
pub(crate) fn is_instead(new: &Hotkey, old: &Hotkey) -> bool {
    let key = |of: &Hotkey| combination(&of.combo).ok().flatten();
    let games = new.targets();
    key(new).is_some_and(|new| Some(new) == key(old))
        && old.targets().iter().any(|game| games.contains(game))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_does_one_thing_in_a_game() {
        let hotkey = |combo: &str, games: &[&str]| {
            let games = games.iter().map(|game| (*game).to_owned()).collect();
            let command = Command::read("saves next").unwrap();
            let extra = Extra {
                games,
                ..Extra::default()
            };
            hotkey(combo.into(), command, extra)
        };
        let new = hotkey("Ctrl+0", &[]);
        assert!(new.games.len() > 1);
        assert!(is_instead(&new, &hotkey("ctrl+0", &["elden-ring"])));
        assert!(!is_instead(&new, &hotkey("Ctrl+1", &["elden-ring"])));
        let one = hotkey("Ctrl+0", &["bloodborne"]);
        assert!(one.games.is_empty() && one.game == "bloodborne");
        assert!(!is_instead(&one, &hotkey("Ctrl+0", &["elden-ring"])));
        assert!(!is_instead(&hotkey("", &[]), &hotkey("", &[])));
    }
}
