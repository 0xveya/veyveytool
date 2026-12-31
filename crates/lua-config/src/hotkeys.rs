//! Global hotkeys, which have a line each instead of a table.
use crate::acts::{Command, combo};
use toml::Value as Setting;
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

/// `Ctrl+Shift+E` as `<C-S-e>`.
fn key(written: &str) -> String {
    let mut parts: Vec<_> = written.split('+').collect();
    let last = parts.pop().unwrap_or_default();
    let last = match last.len() {
        1 => last.to_lowercase(),
        _ => last.to_owned(),
    };
    let parts = parts.iter().map(|part| match *part {
        "Ctrl" => "C",
        "Alt" => "A",
        "Shift" => "S",
        "Super" => "D",
        other => other,
    });
    let parts: Vec<_> = parts.chain([last.as_str()]).collect();
    let key = format!("<{}>", parts.join("-"));
    match combo(&key).as_deref() == Ok(written) {
        true => key,
        false => written.to_owned(),
    }
}

/// The lines that make `entries` out of the `usual` ones, and whether each is
/// there without it. Nothing if they can't say it all.
pub(crate) fn lines(entries: &Setting, usual: &[Hotkey]) -> Option<Vec<(String, bool)>> {
    let entries: Vec<Hotkey> = entries.clone().try_into().ok()?;
    // Whether a usual one stays with the lines of the others.
    let is_left = |old: &Hotkey| {
        let mut others = entries.iter().filter(|new| *new != old);
        !others.any(|new| is_instead(new, old) || new.opens_panel())
    };
    let line = |at: usize| {
        let entry = &entries[at];
        if entry.combo.is_empty() && entry.pad.is_empty() {
            return None;
        }
        let combo = match entry.combo.as_str() {
            "" => String::new(),
            written => combination(written).ok()??,
        };
        let value = entry.value.as_deref().unwrap_or_default();
        let command = format!("{} {value}", entry.command);
        let command = Command::read(&command).ok()?;
        let all = Extra {
            pad: entry.pad.clone(),
            ..Extra::default()
        };
        let some = Extra {
            games: entry.targets(),
            ..all.clone()
        };
        let mut extras = [all, some].into_iter();
        let extra = extras.find(|extra| {
            let said = hotkey(combo.clone(), command.clone(), (*extra).clone());
            said == *entry || usual.contains(entry) && is_same(&said, entry)
        })?;
        let mut how = Vec::new();
        if !extra.games.is_empty() {
            let games = extra.games.iter().map(|game| format!("{game:?}"));
            let games = games.collect::<Vec<_>>().join(", ");
            how.push(format!("games = {{ {games} }}"));
        }
        if !extra.pad.is_empty() {
            how.push(format!("pad = {:?}", extra.pad));
        }
        let how = match how.is_empty() {
            true => String::new(),
            false => format!(", {{ {} }}", how.join(", ")),
        };
        let (key, command) = (key(&combo), command.to_string());
        let is_there = usual.get(at) == Some(entry) && is_left(entry);
        let line = format!("vt.hotkey.set({key:?}, {command:?}{how})");
        Some((line, is_there))
    };
    let gone = (usual.iter()).filter(|old| !entries.contains(old) && is_left(old));
    let gone = gone.map(|old| {
        let line = format!("vt.hotkey.del({:?})", key(&old.combo));
        Some((line, false))
    });
    gone.chain((0..entries.len()).map(line)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_like_in_neovim() {
        for (written, shown) in [
            ("Ctrl+0", "<C-0>"),
            ("Ctrl+Shift+E", "<C-S-e>"),
            ("Alt+PageUp", "<A-PageUp>"),
            ("Ctrl+Minus", "<C-Minus>"),
            ("Super+F5", "<D-F5>"),
        ] {
            assert_eq!(key(written), shown);
        }
    }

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
