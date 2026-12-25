//! TarnishedTool and the SilkySouls tools save a setting per line:
//! `HotkeyActionIds=NoDeath=LCtrl+F1;Quitout=F5`.
use crate::{Found, Key, Tool};
use std::collections::BTreeMap;

fn lines(text: &str) -> BTreeMap<&str, &str> {
    text.lines()
        .filter_map(|line| line.trim_end().split_once('='))
        .collect()
}

/// The tool, by settings only it has.
pub fn tool(text: &str) -> Option<Tool> {
    let has = lines(text);
    has.get("HotkeyActionIds")?;
    let own = [
        ("NoLogo", Tool::TarnishedTool),
        ("DisableMenuMusic", Tool::SilkySouls3),
        ("BabyJump", Tool::SilkySouls2),
        ("FastQuitout", Tool::SilkySouls),
    ];
    (own.into_iter()).find_map(|(name, tool)| has.contains_key(name).then_some(tool))
}

pub fn read(text: &str, found: &mut Found) {
    let has = lines(text);
    let get = |name: &str| has.get(name).copied().unwrap_or_default();
    let is = |name: &str| get(name).eq_ignore_ascii_case("true");
    let actions = get("HotkeyActionIds");
    let pairs: Vec<_> = if actions.contains('=') {
        actions
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .collect()
    } else {
        // Older versions had the keys in a list of their own.
        actions
            .split(';')
            .zip(get("HotkeyValues").split(';'))
            .collect()
    };
    for (action, keys) in pairs {
        if !action.is_empty() && !matches!(keys.trim(), "" | "None") {
            found.bind(action, Key::parse(keys), keys);
        }
    }

    for (name, _) in found.tool.starts() {
        if is(name) {
            found.start(name, "on");
        }
    }
    if is("RememberGameSpeed") {
        start_number(found, "GameSpeed", get("GameSpeed"), 1.);
    }
    if is("ActivateOnLaunchEnabled") {
        let chosen = get("ActivateOnLaunchActionIds").split(',');
        for (name, value) in chosen.filter_map(|pair| pair.split_once(':')) {
            if value.eq_ignore_ascii_case("true") {
                found.start(name, "on");
            } else if name == "LaunchFps" {
                start_number(found, name, value, 0.);
            }
        }
    }
}

/// Unless it's `usual`, which changes nothing.
fn start_number(found: &mut Found, name: &str, value: &str, usual: f32) {
    // Some write the comma of their language.
    let number = value.trim().replace(',', ".").parse::<f32>();
    if let Ok(number) = number
        && number.is_finite()
        && number > 0.
        && number != usual
        && found.tool.starts().iter().any(|(known, _)| *known == name)
    {
        found.start(name, &number.to_string());
    }
}
