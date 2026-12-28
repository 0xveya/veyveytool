//! [AutoHitCounter](https://github.com/borgCode/AutoHitCounter) keeps its
//! profiles as JSON in `%APPDATA%\AutoHitCounter`, and the ones it comes with
//! and its page next to the program.
use super::{
    Action, Design, Feed, Found, Key, Sending, Set, Tool, best, count, game, progress, text,
};
use crate::{Mark, Tally};
use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::{Path, PathBuf},
};
use veyveytool_runs::{Run, Split};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Profile {
    name: Option<String>,
    /// Only in a file with exported ones.
    game_name: Option<String>,
    splits: Option<Vec<Entry>>,
    attempt_count: i64,
    distance_pb: i64,
    saved_run: Option<SavedRun>,
    game_settings: Option<BTreeMap<String, bool>>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: None,
            game_name: None,
            splits: None,
            attempt_count: 0,
            distance_pb: -1,
            saved_run: None,
            game_settings: None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct Entry {
    event_id: Option<u32>,
    name: Option<String>,
    display_name: Option<String>,
    personal_best: i64,
    /// 0 is a heading, 1 a split.
    r#type: Option<u8>,
    group_id: Option<String>,
    notes: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
struct SavedRun {
    /// Counts the headings as well.
    current_split_index: i64,
    /// Without the headings.
    hit_counts: Option<Vec<i64>>,
    is_run_complete: bool,
    igt_milliseconds: i64,
}

/// `folder` is the one in `%APPDATA%`. The program itself may be in one of
/// `unpacked`.
pub fn read(folder: &Path, unpacked: &[PathBuf]) -> Result<Option<Found>> {
    let mut found = Found::new(Tool::AutoHitCounter, folder);
    let settings = settings(folder);
    let setting = |name: &str| settings.get(name).map_or("", String::as_str);

    // Its own come with it, unless they were changed.
    let own = folder.join("Profiles.json");
    let path = if own.is_file() {
        own
    } else {
        folder.join("DefaultProfiles.json")
    };
    if path.is_file() {
        let profiles: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text(&path)?)
                .with_context(|| format!("{} isn't from AutoHitCounter", path.display()))?;
        let is_old = setting("MigrationVersion").parse().unwrap_or(4) < 4;
        for (name, profiles) in &profiles {
            let profiles: Vec<Profile> = serde_json::from_value(profiles.clone())
                .with_context(|| format!("The profiles of {name} can't be read"))?;
            for profile in profiles {
                let is_current = setting("LastSelectedGame") == name
                    && Some(setting("LastSelectedProfile")) == profile.name.as_deref();
                if let Some(set) = set(name, profile, is_old, &mut found.left) {
                    if is_current {
                        found.current = Some(found.sets.len());
                    }
                    found.sets.push(set);
                }
            }
        }
    }
    let flag = |key| match setting(key).to_ascii_lowercase().as_str() {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    };
    found.keys = keys(setting("HotkeyActionIds"), &mut found.left);
    if flag("EnableHotkeys") == Some(false) && !found.keys.is_empty() {
        found.keys.clear();
        found.left.push("Hotkeys, which are off there".into());
    }
    if !found.keys.is_empty() {
        found.options.keys_only_in_game = flag("GlobalHotkeys").map(|on| !on);
        found.options.shares_keys = flag("BlockHotkeysFromGame").map(|on| !on);
    }
    found.options.practice = flag("PracticeMode");
    found.options.new_game = flag("AutoResetOnNewGameStart");
    let address = setting("ExternalIntegrationEndpointUrl").trim();
    if flag("ExternalIntegrationEnabled") == Some(true) && !address.is_empty() {
        found.sending = Some(Sending {
            address: address.into(),
            user: setting("ExternalIntegrationUserIdentifier").trim().into(),
        });
    }
    let tweaks = TWEAKS.iter().filter(|(key, _)| flag(key) == Some(true));
    found
        .left
        .extend(tweaks.map(|(_, name)| (*name).to_owned()));
    designs(&mut found, &settings, unpacked);
    Ok(found.some())
}

fn designs(found: &mut Found, settings: &HashMap<String, String>, unpacked: &[PathBuf]) {
    let page = std::iter::once(&found.at).chain(unpacked).find(|folder| {
        (*folder == &found.at || folder.join("DefaultProfiles.json").is_file())
            && folder.join("Overlay.html").is_file()
    });
    let selected = settings
        .get("SelectedOverlayProfile")
        .map_or("Default", String::as_str);
    let mut styles: Vec<_> = fs::read_dir(found.at.join("overlay-profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    styles.sort_by_key(|path| (stem(path) != selected, path.clone()));
    let mut looks = Vec::new();
    for path in styles {
        match text(&path).and_then(|text| Ok(serde_json::from_str(&text)?)) {
            Ok(style @ Value::Object(_)) => looks.push((stem(&path), style)),
            _ => found.left.push(format!("{} can't be read", path.display())),
        }
    }
    if looks.is_empty() && settings.contains_key("OverlayWidth") {
        looks.push(("Default".into(), legacy_style(settings)));
    }
    for (name, style) in looks {
        let Some(folder) = page else {
            found.left.push("Full overlay styles need AutoHitCounter's Overlay.html. Only the selected look's basic settings carry over".into());
            found.designs.push(Design {
                name,
                feed: Feed::AutoHitCounter,
                folder: found.at.clone(),
                page: PathBuf::new(),
                style,
            });
            break;
        };
        found.designs.push(Design {
            name,
            feed: Feed::AutoHitCounter,
            folder: folder.clone(),
            page: "Overlay.html".into(),
            style,
        });
    }
}

/// Version 1.0 stored the page's options beside private settings. Only
/// pass the fields of its OverlayConfig to the page.
fn legacy_style(settings: &HashMap<String, String>) -> Value {
    const FIELDS: &str = "ShowAttempts PrevSplits NextSplits ShowDiff ShowPb ShowIgt
        OverlayWidth OverlayHeight ShowProgress ShowFooterTotals TableMode BackgroundOpacity
        FontFamily FontSize RowHeight FontBold FontItalic FontUnderline IgtFontFamily IgtFontSize
        HeaderTextColor AttemptsZeroColor AttemptsActiveColor SplitNameColor GroupNameColor
        HitsZeroColor HitsActiveColor PbColor DiffPosColor DiffNegColor DiffZeroColor RowHitColor
        RowClearedColor AlternatingRows CurrentSplitColor CurrentSplitBorderColor CurrentSplitHitColor
        CurrentSplitHitBorderColor IgtColor RunCompleteBannerColor SplitNameOnHitColor SplitNameOnHitlessColor";
    let fields = FIELDS.split_whitespace().filter_map(|field| {
        let text = settings.get(field)?;
        let value = match text.as_str() {
            "True" => Value::Bool(true),
            "False" => Value::Bool(false),
            _ => text
                .parse::<serde_json::Number>()
                .map_or_else(|_| Value::String(text.clone()), Value::Number),
        };
        let mut name = field.to_owned();
        name[..1].make_ascii_lowercase();
        Some((name, value))
    });
    Value::Object(fields.collect())
}

fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}

/// Profiles that were exported to a file of their own, or a copy of all.
pub fn file(path: &Path) -> Result<Option<Found>> {
    let mut found = Found::new(Tool::AutoHitCounter, path);
    let profiles: serde_json::Value = serde_json::from_str(&text(path)?)
        .with_context(|| format!("{} isn't from AutoHitCounter", path.display()))?;
    let games = match profiles {
        profile @ Value::Object(_) if profile["Splits"].is_array() => {
            vec![(String::new(), Value::Array(vec![profile]))]
        }
        Value::Object(games) => games.into_iter().collect(),
        profiles => vec![(String::new(), profiles)],
    };
    for (name, profiles) in games {
        let profiles: Vec<Profile> = serde_json::from_value(profiles)
            .with_context(|| format!("{} isn't from AutoHitCounter", path.display()))?;
        found
            .sets
            .extend(profiles.into_iter().filter_map(|mut profile| {
                let own = profile.game_name.take();
                set(
                    own.as_deref().unwrap_or(&name),
                    profile,
                    false,
                    &mut found.left,
                )
            }));
    }
    Ok(found.some())
}

/// What it changes in a game, and other switches that have nothing to do with
/// counting here.
const TWEAKS: [(&str, &str); 14] = [
    ("DS3NoLogo", "No Logo for Dark Souls III"),
    ("DS3StutterFix", "Stutter Fix for Dark Souls III"),
    (
        "DS3NoOnlineInvasions",
        "No Online Invasions for Dark Souls III",
    ),
    ("ERNoLogo", "No Logo for Elden Ring"),
    ("ERStutterFix", "Stutter Fix for Elden Ring"),
    (
        "ERDisableAchievements",
        "Disable Achievements for Elden Ring",
    ),
    ("SKNoLogo", "No Logo for Sekiro"),
    ("SKNoTutorials", "No Tutorials for Sekiro"),
    ("DS2NoBabyJump", "No Baby Jump for Dark Souls II"),
    ("DS2SkipCredits", "Skip Credits for Dark Souls II"),
    (
        "DS2DisableDoubleClick",
        "Disable Double Click for Dark Souls II",
    ),
    ("NRNoLogo", "No Logo for Nightreign"),
    ("BBNoLogo", "No Logo for Bloodborne"),
    ("AlwaysOnTop", "Always On Top"),
];

/// The profiles it comes with, by game.
const SHIPPED: [(&str, &str); 13] = [
    ("Bloodborne", "Any%"),
    ("Dark Souls 2", "All Bosses"),
    ("Dark Souls 3", "Any%"),
    ("Dark Souls Remastered", "All Bosses"),
    ("Elden Ring", "All Great Runes"),
    ("Elden Ring", "All Legends"),
    ("Elden Ring", "All Main Game Remembrances"),
    ("Elden Ring", "All Remembrances"),
    ("Elden Ring", "Any%"),
    ("Elden Ring", "Any% (Iron Ball Route)"),
    ("Elden Ring", "Any% (Serpent-Hunter Route)"),
    ("Nightreign", "Expedition"),
    ("Sekiro", "ABMB"),
];

/// `Name=value` lines.
fn settings(folder: &Path) -> HashMap<String, String> {
    let text = text(&folder.join("settings.txt")).unwrap_or_default();
    (text.lines())
        .filter_map(|line| line.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

fn set(game_name: &str, profile: Profile, is_old: bool, left: &mut Vec<String>) -> Option<Set> {
    for (key, enabled) in profile.game_settings.into_iter().flatten() {
        if enabled {
            left.push(format!(
                "{}: {key}",
                profile.name.as_deref().unwrap_or(game_name)
            ));
        }
    }
    let id = game(game_name);
    let entries = profile.splits?;
    let mut headings: BTreeMap<String, String> = BTreeMap::new();
    let mut heading = String::new();
    let mut splits = Vec::new();
    let mut bests = Vec::new();
    // For each of its rows the split it's at.
    let mut rows = Vec::new();
    for (row, entry) in entries.into_iter().enumerate() {
        let label = entry
            .display_name
            .filter(|name| !name.trim().is_empty())
            .or(entry.name)
            .filter(|name| !name.trim().is_empty());
        let name = label.unwrap_or_else(|| format!("Split {}", row + 1));
        rows.push(splits.len());
        if entry.r#type == Some(0) {
            heading.clone_from(&name);
            if let Some(group) = entry.group_id {
                headings.insert(group, name);
            }
            continue;
        }
        let group = entry.group_id.map_or_else(String::new, |group| {
            headings.get(&group).unwrap_or(&heading).clone()
        });
        splits.push(Split {
            group,
            flag: (entry.event_id).map(|flag| if is_old { corrected(id, flag) } else { flag }),
            note: entry.notes.unwrap_or_default(),
            ..Split::new(name)
        });
        bests.push(Mark {
            hits: count(Some(entry.personal_best)),
            ..Mark::default()
        });
    }
    if splits.is_empty() {
        return None;
    }
    let name = profile.name.unwrap_or_else(|| "Unnamed".into());
    let is_shipped = SHIPPED.contains(&(game_name, name.as_str()))
        && splits.iter().all(|split| split.note.is_empty())
        && profile.saved_run.is_none()
        && profile.distance_pb < 0;
    let mut run = Run::with(name, splits);
    id.clone_into(&mut run.game);
    if id.is_empty() {
        run.name = format!("{game_name} {}", run.name).trim().to_owned();
    }

    let mut tally = Tally {
        attempts: count(Some(profile.attempt_count)),
        ..Tally::default()
    };
    tally.best = best(&run, &bests, tally.attempts);
    if let Some(split) = (usize::try_from(profile.distance_pb).ok())
        .and_then(|row| rows.get(row))
        .and_then(|split| run.splits.get(*split))
    {
        tally.farthest.clone_from(&split.key);
    }
    if let Some(saved) = profile.saved_run {
        let marks: Vec<_> = (saved.hit_counts.unwrap_or_default().into_iter())
            .map(|hits| Mark {
                hits: count(Some(hits)),
                ..Mark::default()
            })
            .collect();
        let at = if saved.is_run_complete {
            run.splits.len()
        } else {
            let row = usize::try_from(saved.current_split_index).unwrap_or(0);
            let split = rows.get(row).copied().unwrap_or(0);
            split.min(run.splits.len() - 1)
        };
        progress(&run, &mut tally, &marks, at);
        tally.now.time_ms = u64::try_from(saved.igt_milliseconds).unwrap_or(0);
    }
    Some(Set {
        is_shipped: is_shipped && tally.is_unused(&run),
        run,
        tally,
    })
}

/// Profiles from before AutoHitCounter 4 have some flags of its first tries.
fn corrected(game: &str, flag: u32) -> u32 {
    let table: &[(u32, u32)] = match game {
        "dark-souls-1" => &[
            (11_210_001, 11_215_015),
            (11_010_902, 11_015_375),
            (11_215_065, 11_210_004),
            (11_210_002, 11_215_025),
            (11_210_000, 11_215_005),
            (11_010_901, 11_015_385),
            (11_410_901, 11_415_384),
            (11_410_410, 11_415_344),
        ],
        "dark-souls-3" => &[
            (13_700_800, 50_002_130),
            (13_200_800, 50_002_070),
            (15_100_850, 50_002_350),
            (15_000_800, 50_002_330),
            (14_500_860, 6323),
            (13_800_800, 50_002_140),
            (63_800_561, 50_002_140),
            (13_800_830, 50_002_150),
            (14_500_800, 6322),
            (14_100_800, 50_002_200),
        ],
        "elden-ring" => &[(35_000_800, 510_250), (1_035_500_800, 510_810)],
        _ => &[],
    };
    (table.iter().find(|(old, _)| *old == flag)).map_or(flag, |(_, new)| *new)
}

/// `Action=Key+Key;Action=Key`.
fn keys(text: &str, left: &mut Vec<String>) -> Vec<Key> {
    let mut keys = Vec::new();
    for (name, combination) in text.split(';').filter_map(|part| part.split_once('=')) {
        let action = match name.trim() {
            "NextSplit" => Action::Next,
            "PreviousSplit" => Action::Previous,
            "Reset" => Action::Reset,
            "IncrementHit" => Action::AddHit,
            "DecrementHit" => Action::RemoveHit,
            "TogglePracticeMode" => Action::Practice,
            "StartTimer" => Action::StartTimer,
            "PauseTimer" => Action::PauseTimer,
            _ => {
                if !combination.trim().is_empty() {
                    left.push(format!("The hotkey for {}", words(name.trim())));
                }
                continue;
            }
        };
        let mut key = Key {
            action,
            vk: 0,
            ctrl: false,
            alt: false,
            shift: false,
        };
        let mut is_known = true;
        for part in combination.split('+').map(str::trim) {
            let part = part.to_lowercase();
            match part.as_str() {
                "control" | "ctrl" | "lcontrol" | "leftcontrol" | "lctrl" | "leftctrl"
                | "rcontrol" | "rightcontrol" | "rctrl" | "rightctrl" => key.ctrl = true,
                "alt" | "menu" | "lalt" | "leftalt" | "lmenu" | "leftmenu" | "ralt"
                | "rightalt" | "rmenu" | "rightmenu" => key.alt = true,
                "shift" | "lshift" | "leftshift" | "rshift" | "rightshift" => key.shift = true,
                _ => match vk(&part) {
                    Some(vk) if key.vk == 0 => key.vk = vk,
                    _ => is_known = false,
                },
            }
        }
        if is_known && key.vk != 0 {
            keys.push(key);
        } else if !combination.trim().is_empty() {
            left.push(format!("The hotkey {combination}"));
        }
    }
    keys
}

/// `TogglePracticeMode` to `toggle practice mode`.
fn words(name: &str) -> String {
    let mut text = String::new();
    for c in name.chars() {
        if c.is_uppercase() && !text.is_empty() {
            text.push(' ');
        }
        text.extend(c.to_lowercase());
    }
    text
}

/// The code of a key by the lower-case name H.Hooks has for it.
fn vk(name: &str) -> Option<u32> {
    let number = |prefix: &str, from: u32, first: u32, last: u32| {
        let number: u32 = name.strip_prefix(prefix)?.parse().ok()?;
        (first..=last)
            .contains(&number)
            .then(|| from + number - first)
    };
    if let [letter @ b'a'..=b'z'] = name.as_bytes() {
        return Some(u32::from(letter.to_ascii_uppercase()));
    }
    if let [digit @ b'0'..=b'9'] = name.as_bytes() {
        return Some(u32::from(*digit));
    }
    (number("numpad", 0x60, 0, 9))
        .or_else(|| number("d", 0x30, 0, 9))
        .or_else(|| number("f", 0x70, 1, 24))
        .or_else(|| {
            Some(match name {
                "mbutton" => 0x04,
                "xbutton1" => 0x05,
                "xbutton2" => 0x06,
                "back" => 0x08,
                "tab" => 0x09,
                "return" | "enter" => 0x0d,
                "pause" => 0x13,
                "capital" | "capslock" | "caps" => 0x14,
                "escape" => 0x1b,
                "space" => 0x20,
                "prior" | "pageup" => 0x21,
                "next" | "pagedown" => 0x22,
                "end" => 0x23,
                "home" => 0x24,
                "left" => 0x25,
                "up" => 0x26,
                "right" => 0x27,
                "down" => 0x28,
                "snapshot" | "printscreen" => 0x2c,
                "insert" => 0x2d,
                "delete" => 0x2e,
                "multiply" => 0x6a,
                "add" => 0x6b,
                "separator" => 0x6c,
                "subtract" => 0x6d,
                "decimal" => 0x6e,
                "divide" => 0x6f,
                "numlock" => 0x90,
                "scroll" => 0x91,
                "oem1" | "oemsemicolon" => 0xba,
                "oemplus" => 0xbb,
                "oemcomma" => 0xbc,
                "oemminus" => 0xbd,
                "oemperiod" => 0xbe,
                "oem2" | "oemquestion" => 0xbf,
                "oem3" | "oemtilde" => 0xc0,
                "oem4" | "oemopenbrackets" => 0xdb,
                "oem5" | "oempipe" => 0xdc,
                "oem6" | "oemclosebrackets" => 0xdd,
                "oem7" | "oemquotes" => 0xde,
                "oem102" | "oembackslash" => 0xe2,
                _ => return None,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILES: &str = r#"{
      "Elden Ring": [{
        "Name": "Any%", "GameName": "Elden Ring", "AttemptCount": 12, "DistancePb": 2,
        "GameSettings": {},
        "Splits": [
          {"EventId": 10000850, "Name": "Margit, the Fell Omen", "DisplayName": "Margit",
           "PersonalBest": 1, "Type": 1, "GroupId": null, "Notes": "stay close", "Label": "Margit"},
          {"EventId": null, "Name": "Capital", "DisplayName": null, "PersonalBest": 0, "Type": 0,
           "GroupId": "g", "Notes": null},
          {"EventId": 35000800, "Name": "Mohg", "PersonalBest": 0, "Type": 1, "GroupId": "g"},
          {"EventId": null, "Name": "", "PersonalBest": 3, "Type": 1, "GroupId": "g"}
        ],
        "SavedRun": {"CurrentSplitIndex": 3, "HitCounts": [2, 0, 1], "IsRunComplete": false,
                     "IgtMilliseconds": 61000}
      }],
      "Sekiro": [{"Name": "ABMB", "Splits": [{"Name": "Gyoubu", "Type": 1}]}],
      "Bloodborne": []
    }"#;

    #[test]
    fn profiles_come_with_their_attempts_and_the_one_going_on() {
        let place = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(place.path().join(name), text).unwrap();
        write("Profiles.json", &format!("\u{feff}{PROFILES}"));
        write(
            "settings.txt",
            "LastSelectedGame=Elden Ring\r\nLastSelectedProfile=Any%\r\nMigrationVersion=3\r\n\
             HotkeyActionIds=NextSplit=NumPad1;IncrementHit=LControl+LShift+D2;Reset=;\
             StartTimer=F5;PreviousSplit=A+B\r\n",
        );
        fs::create_dir(place.path().join("overlay-profiles")).unwrap();
        write("overlay-profiles/Default.json", r#"{"ShowPb":true}"#);

        let found = read(place.path(), &[]).unwrap().unwrap();
        assert_eq!((found.sets.len(), found.current), (2, Some(0)));
        let Set { run, tally, .. } = &found.sets[0];
        assert_eq!(
            (run.name.as_str(), run.game.as_str()),
            ("Any%", "elden-ring")
        );
        let rows: Vec<_> = (run.splits.iter())
            .map(|split| (split.name.as_str(), split.group.as_str(), split.flag))
            .collect();
        assert_eq!(
            rows,
            [
                ("Margit", "", Some(10_000_850)),
                ("Mohg", "Capital", Some(510_250)),
                ("Split 4", "Capital", None)
            ]
        );
        assert_eq!(run.splits[0].note, "stay close");
        assert_eq!((tally.attempts, tally.best_hits(run)), (12, Some(4)));
        assert_eq!((tally.position(run), tally.hits(run)), (2, 3));
        assert_eq!(tally.farthest(run), Some(1));
        assert_eq!(tally.now.time_ms, 61000);

        assert_eq!(found.sets[1].run.name, "Sekiro ABMB");
        assert_eq!(found.sets[1].tally, Tally::default());

        let key = |action, vk, ctrl, shift| Key {
            action,
            vk,
            ctrl,
            alt: false,
            shift,
        };
        assert_eq!(
            found.keys,
            [
                key(Action::Next, 0x61, false, false),
                key(Action::AddHit, 0x32, true, true),
                key(Action::StartTimer, 0x74, false, false)
            ]
        );
        assert_eq!(found.left.len(), 2, "{:?}", found.left);

        // With the program next to it, its page comes along.
        write("Overlay.html", "<html>");
        write("DefaultProfiles.json", "{}");
        let found = read(place.path(), &[place.path().to_owned()])
            .unwrap()
            .unwrap();
        assert_eq!(found.designs.len(), 1);
        assert_eq!(found.designs[0].name, "Default");
        assert_eq!(found.designs[0].style["ShowPb"], true);
    }

    #[test]
    fn hotkeys_keep_their_rules_and_stay_away_when_off() {
        let place = tempfile::tempdir().unwrap();
        let found = |text: &str| {
            fs::write(place.path().join("settings.txt"), text).unwrap();
            read(place.path(), &[]).unwrap().unwrap()
        };
        let on = found(
            "ExternalIntegrationEnabled=False\nExternalIntegrationEndpointUrl=https://a.example\n\
             HotkeyActionIds=NextSplit=F5\nEnableHotkeys=True\nGlobalHotkeys=False\n\
             BlockHotkeysFromGame=True\nERNoLogo=True\nAlwaysOnTop=False",
        );
        assert_eq!(on.keys.len(), 1);
        assert_eq!(on.options.keys_only_in_game, Some(true));
        assert_eq!(on.options.shares_keys, Some(false));
        assert_eq!(on.left, ["No Logo for Elden Ring"]);
        assert_eq!(on.sending, None);
        let off = found("HotkeyActionIds=NextSplit=F5\nEnableHotkeys=False\nPracticeMode=False");
        assert!(off.keys.is_empty());
        assert_eq!(off.options.shares_keys, None);
        assert_eq!(off.left, ["Hotkeys, which are off there"]);

        let sending = found(
            "ExternalIntegrationEnabled=True\nExternalIntegrationEndpointUrl=https://a.example/h?a=b\n\
             ExternalIntegrationUserIdentifier=me",
        );
        let told = sending.sending.unwrap();
        assert_eq!(
            (&*told.address, &*told.user),
            ("https://a.example/h?a=b", "me")
        );
    }

    #[test]
    fn selected_overlay_precedes_the_default_and_legacy_settings() {
        let place = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| fs::write(place.path().join(name), text).unwrap();
        write("Overlay.html", "<html>");
        write(
            "settings.txt",
            "SelectedOverlayProfile=Mine
OverlayWidth=300
ShowPb=True
ExternalIntegrationUserIdentifier=private",
        );
        let found = || read(place.path(), &[]).unwrap().unwrap();
        assert_eq!(
            found().designs[0].style,
            serde_json::json!({"overlayWidth":300,"showPb":true})
        );

        fs::create_dir(place.path().join("overlay-profiles")).unwrap();
        write("overlay-profiles/Default.json", "{}");
        write("overlay-profiles/Mine.json", r#"{"overlayWidth":420}"#);
        let designs = found().designs;
        assert_eq!(designs.len(), 2);
        assert_eq!(designs[0].name, "Mine");
        assert_eq!(designs[0].style["overlayWidth"], 420);
    }

    #[test]
    fn exported_profiles_say_their_game() {
        let place = tempfile::tempdir().unwrap();
        let path = place.path().join("any.json");
        let text = r#"[{"Name": "Any%", "GameName": "Dark Souls 3", "AttemptCount": 2,
            "Splits": [{"Name": "Gundyr", "Type": 1, "PersonalBest": 1}]},
            {"Name": "bueno", "GameName": "Sekiro", "Splits": [{"Name": "Ogre", "Type": 1}]}]"#;
        fs::write(&path, text).unwrap();
        let found = file(&path).unwrap().unwrap();
        let names: Vec<_> = (found.sets.iter())
            .map(|set| (set.run.name.as_str(), set.run.game.as_str()))
            .collect();
        assert_eq!(names, [("Any%", "dark-souls-3"), ("Sekiro bueno", "")]);
        assert_eq!(found.sets[0].tally.best_hits(&found.sets[0].run), Some(1));
        fs::write(&path, r#"{"name": "npm"}"#).unwrap();
        assert!(file(&path).is_err());
    }

    #[test]
    fn something_else_with_that_name_is_an_error() {
        let place = tempfile::tempdir().unwrap();
        fs::write(place.path().join("Profiles.json"), "[1]").unwrap();
        assert!(read(place.path(), &[]).is_err());
    }
}
