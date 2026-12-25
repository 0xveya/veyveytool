//! [HitCounterManager](https://github.com/topeterk/HitCounterManager) is
//! unpacked anywhere and keeps everything next to itself.
use super::{Action, Design, Feed, Found, Key, Set, Tool, best, count, game, progress, text};
use crate::{Mark, Tally};
use anyhow::{Context, Result};
use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::BTreeMap, path::Path};
use veyveytool_runs::{Run, Split};

pub const SAVE: &str = "HitCounterManagerSave.xml";
const PAGE: &str = "Designs/HitCounterGui.html";

const SHORTCUTS: [(&str, Action); 8] = [
    ("Reset", Action::Reset),
    ("Hit", Action::AddHit),
    ("HitUndo", Action::RemoveHit),
    ("WayHit", Action::AddWayHit),
    ("WayHitUndo", Action::RemoveWayHit),
    ("Split", Action::Next),
    ("SplitPrev", Action::Previous),
    ("PB", Action::SaveBest),
];
const LEFT_SHORTCUTS: [(&str, &str); 7] = [
    ("TimerStart", "starting the timer"),
    ("TimerStop", "stopping the timer"),
    ("HitBossPrev", "a hit in the split before"),
    ("BossHitUndoPrev", "undoing a hit in the split before"),
    ("HitWayPrev", "a hit on the way in the split before"),
    (
        "WayHitUndoPrev",
        "undoing a hit on the way in the split before",
    ),
    ("Practice", "practice mode"),
];

/// The profiles it comes with.
const SHIPPED: [&str; 29] = [
    "AI Limit [EN]",
    "Bloodborne (All Bosses) [EN]",
    "Bloodborne The old hunters (All Bosses) [EN]",
    "Celeste [EN]",
    "Crash Bandicoot 1 [EN]",
    "Crash Bandicoot 2 [EN]",
    "Crash Bandicoot 3 [EN]",
    "Crash Bandicoot 4 [EN]",
    "Cuphead [EN]",
    "Dark Souls 1 Prepair to Die Edition (All Bosses) [EN]",
    "Dark Souls 2 (All Bosses) [EN]",
    "Dark Souls 2 (Any%) [DE]",
    "Dark Souls 3 (All Bosses) [EN]",
    "Dark Souls 3 Ashes of Ariandel (All Bosses) [EN]",
    "Dark Souls 3 The Ringed City (All Bosses) [EN]",
    "Dark Souls 3 The Ringed City (All Bosses) [EN] EXAMPLE",
    "Demon's Souls (All Bosses) [EN]",
    "Elden Ring (All Remembrances) [EN]",
    "Hades [EN]",
    "Hollow Knight (Phanteon 5) [EN]",
    "Hollow Knight [EN]",
    "Mortal Shell (All Bosses) [EN]",
    "Salt & Sanctuary (All Bosses)",
    "Sekiro (All Main Bosses and Mini Bosses) [EN]",
    "Sekiro (All Main Bosses) [EN]",
    "The Surge 2 (All Bosses) [DE]",
    "The Surge 2 (All Bosses) [EN]",
    "The Surge A walk in the park (All Bosses) [EN]",
    "The Surge [EN]",
];

pub fn read(folder: &Path) -> Result<Option<Found>> {
    file(&folder.join(SAVE))
}

/// Its file may have another name, as a backup for example.
pub fn file(path: &Path) -> Result<Option<Found>> {
    let folder = path.parent().context("It's in no folder")?;
    let text = text(path)?;
    let options = ParsingOptions {
        allow_dtd: false,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(&text, options)
        .with_context(|| format!("{} can't be read", path.display()))?;
    let root = document.root_element();
    // Everything but the profiles.
    let settings: BTreeMap<&str, &str> = (root.children())
        .filter(|node| node.is_element() && node.children().all(|child| child.is_text()))
        .map(|node| (node.tag_name().name(), node.text().unwrap_or("").trim()))
        .collect();
    let setting = |name: &str| settings.get(name).copied().unwrap_or("");

    let mut found = Found::new(Tool::HitCounterManager, folder);
    let list = child(root, "Profiles").and_then(|profiles| child(profiles, "ProfileList"));
    for profile in list.into_iter().flat_map(|list| children(list, "Profile")) {
        let name = value(profile, "Name").unwrap_or("Unnamed");
        if let Some(set) = set(profile, name) {
            if name == setting("ProfileSelected") {
                found.current = Some(found.sets.len());
            }
            found.sets.push(set);
        }
    }

    for (name, action) in SHORTCUTS {
        if let Some(code) = shortcut(&settings, name) {
            found.keys.push(Key {
                action,
                vk: code & 0xffff,
                shift: code & 0x1_0000 != 0,
                ctrl: code & 0x2_0000 != 0,
                alt: code & 0x4_0000 != 0,
            });
        }
    }
    for (name, meaning) in LEFT_SHORTCUTS {
        if shortcut(&settings, name).is_some() {
            found.left.push(format!("The hotkey for {meaning}"));
        }
    }

    if folder.join(PAGE).is_file() {
        let style = (settings.iter())
            .filter(|(name, _)| {
                ["Show", "Style", "SubSplitVisibility", "Purpose", "Severity"]
                    .iter()
                    .any(|start| name.starts_with(start))
            })
            .map(|(name, value)| ((*name).to_owned(), json(value)))
            .collect();
        found.designs.push(Design {
            name: "HitCounterManager".into(),
            feed: Feed::HitCounterManager,
            folder: folder.to_owned(),
            page: PAGE.into(),
            style: serde_json::Value::Object(style),
        });
    }
    Ok(found.some())
}

/// The key code if it's turned on.
fn shortcut(settings: &BTreeMap<&str, &str>, name: &str) -> Option<u32> {
    let is_on = settings.get(format!("Shortcut{name}Enable").as_str()) == Some(&"true");
    let code = (settings.get(format!("Shortcut{name}KeyCode").as_str()))?;
    (code.parse().ok()).filter(|code: &u32| is_on && code & 0xffff != 0)
}

fn json(value: &str) -> serde_json::Value {
    match value {
        "true" => true.into(),
        "false" => false.into(),
        _ => (value.parse::<i64>()).map_or_else(|_| value.into(), Into::into),
    }
}

fn set(profile: Node, name: &str) -> Option<Set> {
    let rows: Vec<_> = (child(profile, "Rows").into_iter())
        .flat_map(|rows| children(rows, "ProfileRow"))
        .collect();
    if rows.is_empty() {
        return None;
    }
    let mut splits: Vec<Split> = Vec::new();
    let (mut now, mut then, mut golds) = (Vec::new(), Vec::new(), Vec::new());
    for (at, row) in rows.iter().enumerate() {
        let number = |name: &str| value(*row, name).and_then(|number| number.parse().ok());
        let title = value(*row, "Title");
        let mut split =
            Split::new(title.map_or_else(|| format!("Split {}", at + 1), ToOwned::to_owned));
        // A subsplit belongs to the split before it that is none.
        if value(*row, "SubSplit") == Some("true")
            && let Some(before) = splits.last_mut()
        {
            if before.group.is_empty() {
                before.group.clone_from(&before.name);
            }
            split.group.clone_from(&before.group);
        }
        splits.push(split);
        let ms = |name: &str| u64::try_from(number(name).unwrap_or(0)).unwrap_or(0);
        now.push(Mark {
            hits: count(number("Hits")),
            way: count(number("WayHits")),
            ms: ms("Duration"),
        });
        then.push(Mark {
            hits: count(number("PB")),
            way: 0,
            ms: ms("DurationPB"),
        });
        golds.push(ms("DurationGold"));
    }
    let mut run = Run::with(name, splits);
    game(name).clone_into(&mut run.game);

    let number = |name: &str| value(profile, name).and_then(|number| number.parse::<i64>().ok());
    let mut tally = Tally {
        attempts: count(number("Attempts")),
        ..Tally::default()
    };
    tally.best = best(&run, &then, tally.attempts);
    tally.gold = (run.splits.iter().zip(golds))
        .filter(|(_, ms)| *ms > 0)
        .map(|(split, ms)| (split.key.clone(), ms))
        .collect();
    let index = |name: &str| usize::try_from(number(name).unwrap_or(0)).unwrap_or(0);
    // The first split is no progress.
    if let Some(split) = run
        .splits
        .get(index("BestProgress"))
        .filter(|_| index("BestProgress") > 0)
    {
        tally.farthest.clone_from(&split.key);
    }
    progress(&run, &mut tally, &now, index("ActiveSplit"));
    let is_shipped = SHIPPED.contains(&name);
    // It has made-up hits.
    let is_example = is_shipped && name.ends_with("EXAMPLE");
    Some(Set {
        is_shipped: is_shipped && (is_example || tally.is_unused(&run)),
        run,
        tally,
    })
}

fn child<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Option<Node<'a, 'b>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn children<'a, 'b: 'a>(
    node: Node<'a, 'b>,
    name: &'static str,
) -> impl Iterator<Item = Node<'a, 'b>> {
    node.children()
        .filter(move |child| child.has_tag_name(name))
}

fn value<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    let text = child(node, name)?.text()?.trim();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_profile_brings_its_hits_times_and_hotkeys() {
        let row = |title: &str, hits: u32, way: u32, pb: u32, sub: bool| {
            format!(
                "<ProfileRow><Title>{title}</Title><Hits>{hits}</Hits><WayHits>{way}</WayHits>\
                 <PB>{pb}</PB><SubSplit>{sub}</SubSplit><Duration>1000</Duration>\
                 <DurationPB>900</DurationPB><DurationGold>800</DurationGold></ProfileRow>"
            )
        };
        let rows = [
            row("Gundyr", 1, 2, 1, false),
            row("", 0, 0, 0, false),
            row("Vordt &amp; dog", 0, 1, 3, true),
        ]
        .concat();
        let xml = format!(
            "\u{feff}<?xml version=\"1.0\"?><!-- c --><SettingsRoot><Version>11</Version>\
             <ShortcutHitEnable>true</ShortcutHitEnable>\
             <ShortcutHitKeyCode>65648</ShortcutHitKeyCode>\
             <ShortcutSplitEnable>false</ShortcutSplitEnable>\
             <ShortcutSplitKeyCode>65650</ShortcutSplitKeyCode>\
             <ShortcutPracticeEnable>true</ShortcutPracticeEnable>\
             <ShortcutPracticeKeyCode>112</ShortcutPracticeKeyCode>\
             <ShowPB>true</ShowPB><StyleFontName>Ubuntu</StyleFontName>\
             <ProfileSelected>DS3 Any%</ProfileSelected><Profiles><ProfileList>\
             <Profile><Name>Empty</Name><Rows /></Profile>\
             <Profile><Name>DS3 Any%</Name><Attempts>7</Attempts><ActiveSplit>2</ActiveSplit>\
             <BestProgress>1</BestProgress><Rows>{rows}</Rows></Profile>\
             </ProfileList></Profiles></SettingsRoot>"
        );
        let place = tempfile::tempdir().unwrap();
        fs::write(place.path().join(SAVE), xml).unwrap();
        fs::create_dir(place.path().join("Designs")).unwrap();
        fs::write(place.path().join(PAGE), "<html>").unwrap();

        let found = read(place.path()).unwrap().unwrap();
        assert_eq!((found.sets.len(), found.current), (1, Some(0)));
        let Set { run, tally, .. } = &found.sets[0];
        assert_eq!(run.game, "dark-souls-3");
        let names: Vec<_> = (run.splits.iter())
            .map(|split| (split.name.as_str(), split.group.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("Gundyr", ""),
                ("Split 2", "Split 2"),
                ("Vordt & dog", "Split 2")
            ]
        );
        assert_eq!((tally.position(run), tally.hits(run)), (2, 4));
        assert_eq!(tally.mark(&run.splits[0].key).way, 2);
        assert_eq!((tally.attempts, tally.best_hits(run)), (7, Some(4)));
        assert_eq!(tally.farthest(run), Some(1));
        assert_eq!((tally.now.time_ms, tally.gold.len()), (3000, 3));
        assert_eq!(
            found.keys,
            [Key {
                action: Action::AddHit,
                vk: 0x70,
                ctrl: false,
                alt: false,
                shift: true
            }]
        );
        assert_eq!(found.left, ["The hotkey for practice mode"]);
        let style = &found.designs[0].style;
        assert_eq!(
            (&style["ShowPB"], &style["StyleFontName"]),
            (&true.into(), &"Ubuntu".into())
        );
        assert!(style.get("ShortcutHitEnable").is_none());
    }
}
