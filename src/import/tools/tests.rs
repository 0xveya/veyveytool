use super::*;
use veyveytool_core::connection;
use veyveytool_practice_tools::Tool;

fn binding(key: &str, command: &'static str, value: Option<&'static str>) -> Binding {
    let key = Key::parse(key).unwrap();
    Binding {
        key,
        command,
        value,
    }
}

fn found(tool: Tool, bindings: Vec<Binding>) -> Found {
    Found {
        tool,
        at: "settings.txt".into(),
        bindings,
        starts: Vec::new(),
        shown: Vec::new(),
        presets: Vec::new(),
        left: Vec::new(),
    }
}

/// Nothing set, whatever this computer has.
fn here() -> Here {
    Here {
        options: options().map(|(name, _)| (name, OFF.into())).collect(),
        presets: GAMES.map(|game| (game_id(game), Presets::default())).into(),
        ..Here::default()
    }
}

fn hotkeys(here: &Here) -> Vec<String> {
    let entries = here.hotkeys.entries.iter();
    entries
        .map(|hotkey| {
            format!(
                "{} {} {}",
                hotkey.combo,
                hotkey.command,
                hotkey.games.join("+")
            )
        })
        .collect()
}

#[test]
fn every_counterpart_exists() {
    for tool in Tool::ALL {
        let game = game(tool.game()).unwrap();
        let mut names = std::collections::BTreeSet::new();
        for (name, command, value) in tool.actions() {
            assert!(names.insert(*name), "{name} is there twice");
            if own::get(command).is_some_and(|own| own.is_for(game)) {
                continue;
            }
            let Some(known) = veyveytool_core::game::commands(game).get_command(command) else {
                let is_shortcut = SHORTCUTS.iter().any(|(name, _)| name == command);
                assert!(
                    is_shortcut && game == Game::DarkSouls1,
                    "{command} for {name}"
                );
                continue;
            };
            let value = (!value.is_empty()).then_some(*value);
            let value = value.or_else(|| template_value(known));
            let is_ready = prepare(known, value.map(ToOwned::to_owned)).is_ok();
            assert!(is_ready, "{command} {value:?} for {name}");
        }
        let here = here();
        for (name, option) in tool.starts() {
            let option = (tool.game(), (*option).to_owned());
            assert!(here.options.contains_key(&option), "{option:?} for {name}");
        }
    }
    assert_eq!(OFF, "Off");
    let mut toggles = options().map(|(_, option)| option);
    let toggle = toggles.find(|option| matches!(option, Command::Toggle(_)));
    let value = connection::read_value(toggle.unwrap()).unwrap();
    assert!(["On", OFF].contains(&&*value));
}

#[test]
fn keys_come_along_once() {
    let mut here = here();
    let tool = found(
        Tool::TarnishedTool,
        vec![
            binding("Ctrl+F1", "no-death", None),
            binding("F7", "fps-cap", Some("60")),
            // Typing it would switch it all the time.
            binding("1", "no-damage", None),
            binding("h", "heal", None),
        ],
    );
    let taken = here.take(&tool, false);
    let brings = [
        r#"Ctrl+F1 for "No Death""#,
        r#"F7 for "FPS Cap 60""#,
        r#"Ctrl+Alt+1 for "No Damage", was 1"#,
        r#"Alt+H for "Heal", was H"#,
    ];
    assert_eq!(taken.brings, brings);
    assert_eq!((taken.replaces.len(), taken.left.len()), (0, 0));
    let set = hotkeys(&here);
    let all = [
        "Ctrl+F1 no-death elden-ring",
        "F7 fps-cap elden-ring",
        "Ctrl+Alt+1 no-damage elden-ring",
        "Alt+H heal elden-ring",
    ];
    assert_eq!(set, all);
    let values: Vec<_> = (here.hotkeys.entries.iter())
        .map(|hotkey| hotkey.value.as_deref())
        .collect();
    assert_eq!(values, [Some("toggle"), Some("60"), Some("toggle"), None]);

    for may_replace in [false, true] {
        assert_eq!(here.take(&tool, may_replace), Taken::default());
        assert_eq!(hotkeys(&here), set);
    }
    let offer = offer(&tool, here);
    assert_eq!(offer.detail, "Elden Ring, 4 hotkeys, all here already");
}

#[test]
fn what_is_set_stays_unless_it_may_be_replaced() {
    let mut here = here();
    let first = [
        binding("F1", "no-death", None),
        binding("F2", "one-shot", None),
        binding("F3", "quitout", None),
    ];
    here.take(&found(Tool::ErTool, first.into()), false);
    here.hotkeys.entries[2].combo.clear();
    let second = [
        binding("F2", "no-death", None),
        binding("F5", "quitout", None),
    ];
    let tool = found(Tool::TarnishedTool, second.into());
    let taken = here.take(&tool, false);
    let replaces = [r#"F1 for "No Death""#, r#"F2 for "One Shot""#];
    assert_eq!(taken.replaces, replaces);
    // One without a key has nothing to lose.
    assert_eq!(taken.brings, [r#"F5 for "Quitout""#]);
    let game = "elden-ring";
    let kept = ["F1 no-death", "F2 one-shot", "F5 quitout"].map(|key| format!("{key} {game}"));
    assert_eq!(hotkeys(&here), kept);

    let mut said = Imported::default();
    take(&mut here, &tool, true, &mut said);
    assert_eq!(said.messages, ["TarnishedTool: imported 1 hotkey"]);
    let new = ["F2 no-death", " one-shot", "F5 quitout"].map(|key| format!("{key} {game}"));
    assert_eq!(hotkeys(&here), new);
}

#[test]
fn a_key_never_does_two_things() {
    let mut here = here();
    here.shortcuts.insert("save-position".into(), "F9".into());
    here.shortcuts.insert("rtsr".into(), "F8".into());
    let tool = found(
        Tool::SilkySouls,
        vec![
            binding("F1", "no-death", None),
            binding("F1", "one-shot", None),
            binding("F2", "no-death", None),
            binding("F9", "quitout", None),
            binding("F8", "rtsr", None),
            binding("F4", "animation-speed-toggle", None),
        ],
    );
    let taken = here.take(&tool, true);
    assert_eq!(hotkeys(&here), ["F1 no-death dark-souls-1"]);
    let left = [
        r#"F1 for "One Shot", it's for "No Death" already"#,
        r#"F2 for "No Death", which has F1"#,
        r#"F9 for "Quitout", it's for "Save position 1" already"#,
    ];
    assert_eq!(taken.left, left);
}

#[test]
fn what_only_a_shortcut_can_do_becomes_one() {
    let mut here = here();
    here.shortcuts.insert("warp-selected".into(), "F7".into());
    let mut other = found(Tool::SilkySouls3, Vec::new());
    other.bindings = vec![binding("F3", "no-death", None)];
    here.take(&other, false);
    let tool = found(
        Tool::SilkySouls,
        vec![
            binding("F4", "animation-speed-toggle", None),
            binding("F5", "animation-speed-toggle", None),
            binding("F4", "target-options-toggle", None),
            binding("F3", "resistance-overlay-toggle", None),
            binding("F8", "warp-selected", None),
        ],
    );
    let taken = here.clone().take(&tool, false);
    assert_eq!(
        taken.replaces,
        [
            r#"F3 for "No Death""#,
            r#"F7 for "Warp to selected destination""#
        ]
    );

    let taken = here.take(&tool, true);
    let left = [
        r#"F5 for "Toggle desired animation speed", which has F4"#,
        r#"F4 for "Enable target options", it's for "Toggle desired animation speed" already"#,
    ];
    assert_eq!(taken.left, left);
    let keys: Vec<_> = here.shortcuts.iter().collect();
    let expected = [
        ("animation-speed-toggle", "F4"),
        ("resistance-overlay-toggle", "F3"),
        ("warp-selected", "F8"),
    ]
    .map(|(name, key)| (name.to_owned(), key.to_owned()));
    assert_eq!(
        keys,
        expected.iter().map(|(a, b)| (a, b)).collect::<Vec<_>>()
    );
    assert_eq!(hotkeys(&here), [" no-death dark-souls-3"]);

    // The same again has nothing to do.
    let mut again = found(Tool::SilkySouls, Vec::new());
    again.bindings = vec![binding("F8", "warp-selected", None)];
    assert_eq!(here.take(&again, true), Taken::default());

    // Another game doesn't have them.
    let tool = found(
        Tool::SilkySouls3,
        vec![binding("F6", "warp-selected", None)],
    );
    let taken = here.take(&tool, true);
    assert_eq!(taken.left, [r#"F6 for "Warp to selected destination""#]);
}

#[test]
fn one_hotkey_works_in_several_games() {
    let mut here = here();
    for tool in [Tool::TarnishedTool, Tool::SilkySouls3, Tool::SilkySouls] {
        let tool = found(tool, vec![binding("F1", "no-death", None)]);
        assert_eq!(here.take(&tool, false).brings.len(), 1);
    }
    let all = "F1 no-death elden-ring+dark-souls-3+dark-souls-1";
    assert_eq!(hotkeys(&here), [all]);
}

#[test]
fn options_are_set_from_the_start() {
    let mut here = here();
    let start = |option, value: &str| Start {
        option,
        value: value.into(),
    };
    let mut tool = found(Tool::TarnishedTool, Vec::new());
    tool.starts = vec![start("No Death", "on"), start("FPS Cap", "120")];
    let brings = [
        r#""No Death" when attaching"#,
        r#""FPS Cap" 120 when attaching"#,
    ];
    assert_eq!(offer(&tool, here.clone()).brings, brings);
    here.take(&tool, false);
    let fps = ("elden-ring", "FPS Cap".to_owned());
    assert_eq!(here.options[&fps], "120");
    assert_eq!(here.take(&tool, false), Taken::default());

    tool.starts[1] = start("FPS Cap", "60");
    let taken = here.take(&tool, false);
    assert_eq!(taken.replaces, [r#""FPS Cap" 120 when attaching"#]);
    assert_eq!(here.options[&fps], "120");
    here.take(&tool, true);
    assert_eq!(here.options[&fps], "60");
}

#[test]
fn the_apps_own_keys_stay_free() {
    let to = |key: &str| candidates(&Key::parse(key).unwrap());
    assert_eq!(to("1"), ["Ctrl+Alt+1"]);
    assert_eq!(to("Shift+2"), ["Ctrl+Alt+Shift+2"]);
    assert_eq!(to("Delete"), ["Alt+Delete"]);
    assert_eq!(to("Shift+H"), ["Alt+Shift+H", "Ctrl+Alt+Shift+H"]);
    // What someone chose is what they get.
    assert_eq!(to("Alt+1"), ["Alt+1"]);
    assert_eq!(to("F1"), ["F1"]);
}

#[test]
fn presets_come_along_once() {
    let mut found = found(Tool::ErTool, Vec::new());
    let presets = |kind, text: &str| practice_tools::Presets {
        kind,
        text: text.into(),
    };
    found.presets = vec![
        presets(
            Kind::Loadouts,
            "Bleed|Uchigatana|Blood|Default|3|1;Nothing|Normal|Default|0|1",
        ),
        presets(Kind::Graces, "Start:76100,76101\n"),
    ];
    let offer = offer(&found, here());
    assert_eq!(offer.detail, "Elden Ring, 1 grace preset, 1 loadout");
    let brings = [
        "The loadout \"Bleed\", 1 item",
        "The grace preset \"Start\", 2 graces",
    ];
    assert_eq!(offer.brings, brings);
    assert_eq!(offer.left, ["Unknown item: Nothing"]);

    let (mut here, mut imported) = (here(), Imported::default());
    take(&mut here, &found, false, &mut imported);
    take(&mut here, &found, true, &mut imported);
    let messages = [
        "ERTool: imported 1 grace preset, 1 loadout",
        "ERTool: everything was here already",
    ];
    assert_eq!(imported.messages, messages);

    found.presets = vec![presets(Kind::Loadouts, "not one")];
    let left = here.take(&found, false).left;
    assert_eq!(
        left,
        ["Not a list of presets: expected ident at line 1 column 2"]
    );
}

#[test]
fn what_stays_over_the_game_comes_along() {
    let mut here = here();
    let found = Found {
        shown: vec!["play-time", "position"],
        ..found(
            Tool::EldenRing,
            vec![binding("f8", "panel", Some("toggle"))],
        )
    };
    let taken = here.take(&found, false);
    let brings = [
        r#"F8 for "Game panel""#,
        r#""Play time" over the game"#,
        r#""Position" over the game"#,
    ];
    assert_eq!(taken.brings, brings);
    let values = here.huds.of(Game::EldenRing).values;
    assert_eq!(values, [Value::PlayTime, Value::Position].into());
    assert!(here.huds.of(Game::DarkSouls3).values.is_empty());
    assert_eq!(here.take(&found, true).brings, [""; 0]);
}
