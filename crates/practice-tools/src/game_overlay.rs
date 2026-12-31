//! johndisandonato's tools draw over the game and list what they show, with
//! its hotkeys: `commands = [{ flag = "no_death", hotkey = "6" }]`. What stays
//! over the game is in `settings`, with the key that shows the rest:
//! `indicators = [{ indicator = "igt", enabled = true }]` and `display = "0"`.
use crate::{Found, Key};
use anyhow::{Context, Result};
use toml::{Table, Value};

pub fn read(text: &str, found: &mut Found) -> Result<()> {
    let table: Table = text.parse()?;
    let commands = table.get("commands").and_then(Value::as_array);
    let commands = commands.context("it has no commands")?;
    let mut positions = 0;
    walk(commands, 0, &mut positions, found);
    if let Some(settings) = table.get("settings").and_then(Value::as_table) {
        read_settings(settings, found);
    }
    Ok(())
}

fn read_settings(settings: &Table, found: &mut Found) {
    if let Some(key) = settings.get("display").and_then(Value::as_str) {
        found.bind("display", Key::parse(key), key);
    }
    let indicators = settings.get("indicators").and_then(Value::as_array);
    for indicator in indicators.into_iter().flatten() {
        let name = indicator.get("indicator").and_then(Value::as_str);
        let is_on = indicator.get("enabled").and_then(Value::as_bool);
        if let Some(name) = name.filter(|_| is_on == Some(true)) {
            found.show(name);
        }
    }
}

fn walk(commands: &[Value], depth: usize, positions: &mut usize, found: &mut Found) {
    /// Groups in groups in groups are no one's.
    const DEEPEST: usize = 8;
    for command in commands.iter().filter_map(Value::as_table) {
        if let Some(inner) = command.get("commands").and_then(Value::as_array) {
            if depth < DEEPEST {
                walk(inner, depth + 1, positions, found);
            }
            continue;
        }
        let text = |name: &str| command.get(name).and_then(Value::as_str);
        let mut bind = |action: &str, key: Option<&str>| {
            // Without a key it can only be clicked.
            if let Some(key) = key.filter(|key| !key.is_empty()) {
                found.bind(action, Key::parse(key), key);
            }
        };
        let hotkey = text("hotkey");
        if let Some(flag) = text("flag") {
            bind(flag, hotkey);
        } else if let Some(flags) = command.get("flags").and_then(Value::as_array) {
            for flag in flags.iter().filter_map(Value::as_str) {
                bind(flag, hotkey);
            }
        } else if command.contains_key("position") {
            *positions += 1;
            bind(&format!("position_{positions}"), text("position"));
            bind(&format!("save_position_{positions}"), text("save"));
        } else if command.contains_key("nudge") {
            bind("nudge_up", text("nudge_up"));
            bind("nudge_down", text("nudge_down"));
        } else if hotkey.is_some() {
            // Named by what it changes, like `cycle_speed` and `souls`.
            let name = command
                .keys()
                .find(|name| *name != "hotkey" && *name != "label");
            bind(name.map_or("", String::as_str), hotkey);
        } else {
            // The key is what it's set to, like `quitout = "p"`.
            for (name, _) in command.iter().filter(|(name, _)| *name != "label") {
                if name != "open_menu" {
                    bind(name, text(name));
                }
            }
        }
    }
}
