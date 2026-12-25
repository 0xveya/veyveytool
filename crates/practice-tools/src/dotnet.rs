//! DS2S META and DSR-Gadget use .NET's own settings, a file for each version
//! of the program: `<Company>/<Program>_<hash>/<version>/user.config`. Their
//! hotkeys are Windows' numbers of keys.
use crate::{Found, Key, Tool};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Both have the text in it that their settings are for.
pub fn tool(text: &str) -> Option<Tool> {
    let has = |name: &str| text.contains(&format!("<{name}.Properties.Settings"));
    if has("DS2S_META") {
        Some(Tool::Meta)
    } else if has("DSR_Gadget") {
        Some(Tool::Gadget)
    } else {
        None
    }
}

fn folders(at: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(at).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).filter(|at| at.is_dir())
}

/// The newest settings of each program in `%LOCALAPPDATA%`.
pub fn files(local: &Path) -> Vec<PathBuf> {
    let is_ours = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.to_lowercase().replace([' ', '-'], "_");
        name.starts_with("dsr_gadget") || name.starts_with("ds2s_meta")
    };
    let programs = folders(local).flat_map(|company| {
        // Without a company it's the program again.
        folders(&company).filter(is_ours).collect::<Vec<_>>()
    });
    let mut newest: Vec<(Option<Tool>, std::time::SystemTime, PathBuf)> = Vec::new();
    for file in programs.flat_map(|program| {
        let versions = folders(&program).map(|version| version.join("user.config"));
        versions.collect::<Vec<_>>()
    }) {
        let Ok(changed) = fs::metadata(&file).and_then(|file| file.modified()) else {
            continue;
        };
        let tool = crate::text(&file).ok().and_then(|text| tool(&text));
        match newest.iter_mut().find(|(known, ..)| *known == tool) {
            Some(known) if known.1 < changed => *known = (tool, changed, file),
            Some(_) => {}
            None => newest.push((tool, changed, file)),
        }
    }
    newest.into_iter().map(|(.., file)| file).collect()
}

pub fn read(text: &str, found: &mut Found) {
    /// The other settings of Meta are no hotkeys, or have no names of keys.
    const META: [&str; 16] = [
        "StorePosition",
        "RestorePosition",
        "ToggleGravity",
        "ToggleCollision",
        "Up",
        "Down",
        "ModifySpeed",
        "Warp",
        "CreateItem",
        "FastQuit",
        "ToggleSpeedFactors",
        "hkyGive17k",
        "hkyGive31",
        "hkyDisableAI",
        "hkyOHKO",
        "hkyNoDeath",
    ];
    for setting in text.split("<setting ").skip(1) {
        let name = between(setting, "name=\"", "\"").unwrap_or_default();
        let is_hotkey = match found.tool {
            Tool::Meta => META.contains(&name),
            _ => name.starts_with("Hotkey") && !matches!(name, "HotkeysEnable" | "HotkeysHandle"),
        };
        let code = between(setting, "<value>", "</value>");
        let code = code.and_then(|code| code.trim().parse::<u32>().ok());
        // Escape and zero stand for none.
        let Some(code) = code.filter(|code| is_hotkey && !matches!(code, 0 | 27)) else {
            continue;
        };
        let known = found.tool.actions().iter();
        let action = match known.clone().any(|(known, ..)| *known == name) {
            true => name,
            // Only for reading.
            false => (name.strip_prefix("Hotkey"))
                .or_else(|| name.strip_prefix("hky"))
                .unwrap_or(name),
        };
        found.bind(action, Key::from_virtual(code), &format!("key {code}"));
    }
}

fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(start)?;
    Some(rest.split_once(end)?.0)
}
