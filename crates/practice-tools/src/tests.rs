use super::*;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn write(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn bound(found: &Found) -> Vec<String> {
    let bindings = found.bindings.iter();
    bindings
        .map(
            |Binding {
                 key,
                 command,
                 value,
             }| {
                let value = value.map(|value| format!(" {value}"));
                format!("{key} {command}{}", value.unwrap_or_default())
            },
        )
        .collect()
}

const TARNISHED: &str = "\u{feff}WindowLeft=12.5\r\nStutterFix=True\r\nNoLogo=False\r\nFxrFix=True\r\nNoMenuDelay=True\r\n\
    HotkeyActionIds=NoDeath=F1+LCtrl;Set120Fps=NumPad7;FasterDeath=F7;OneShot=Tab;Silent=None\r\n\
    EnableHotkeys=True\r\nRememberGameSpeed=True\r\nGameSpeed=1,5\r\n\
    ActivateOnLaunchEnabled=True\r\n\
    ActivateOnLaunchActionIds=IsNoDeathChecked:True,IsSilentChecked:False,LaunchFps:120,IsNoHitChecked:True\r\n";

#[test]
fn tarnished_tools_settings_are_read() {
    let folder = folder();
    let path = write(folder.path(), "TarnishedTool/settings.txt", TARNISHED);
    let [found] = &read(&path).unwrap()[..] else {
        panic!("not read");
    };
    assert_eq!(found.tool, Tool::TarnishedTool);
    assert_eq!(bound(found), ["Ctrl+F1 no-death", "Num7 fps-cap 120"]);
    let starts: Vec<_> = (found.starts.iter())
        .map(|start| format!("{} {}", start.option, start.value))
        .collect();
    let all = [
        "Stutter Fix on",
        "Effects FPS Fix on",
        "No Menu Delay on",
        "Game Speed 1.5",
        "No Death on",
        "FPS Cap 120",
    ];
    assert_eq!(starts, all);
    let left = [
        r#"F7 for "Faster Death""#,
        r#"Tab for "One Shot""#,
        r#""No Hit" from the start"#,
    ];
    assert_eq!(found.left, left);
}

#[test]
fn the_tools_are_told_apart_by_folder_or_by_their_settings() {
    let folder = folder();
    let keys = "HotkeyActionIds=NoDeath=F1\n";
    for (name, text, tool) in [
        ("SilkySouls/settings.txt", String::new(), Tool::SilkySouls),
        ("SilkySouls2/settings.txt", String::new(), Tool::SilkySouls2),
        (
            "SilkySouls3/settings.json",
            String::new(),
            Tool::SilkySouls3,
        ),
        (
            "a/settings.txt",
            "NoLogo=True\n".into(),
            Tool::TarnishedTool,
        ),
        (
            "b/settings.txt",
            "BabyJump=True\n".into(),
            Tool::SilkySouls2,
        ),
        (
            "c/settings.txt",
            "FastQuitout=False\n".into(),
            Tool::SilkySouls,
        ),
        (
            "d/settings.json",
            "DisableMenuMusic=False\n".into(),
            Tool::SilkySouls3,
        ),
    ] {
        let path = write(folder.path(), name, &format!("{text}{keys}"));
        assert_eq!(read(&path).unwrap()[0].tool, tool, "{name}");
    }
    // Anybody's settings.
    for text in ["", "volume=3\n", keys, "{\"HotkeyActionIds\": 3}"] {
        let path = write(folder.path(), "game/settings.txt", text);
        assert_eq!(read(&path).unwrap(), [], "{text}");
    }
}

#[test]
fn older_versions_had_the_keys_in_a_list_of_their_own() {
    let folder = folder();
    let text = "HotkeyActionIds=SavePos1;RTSR;Warp\nHotkeyValues=F1;LShift+F2\n";
    let path = write(folder.path(), "SilkySouls/settings.txt", text);
    let found = &read(&path).unwrap()[0];
    assert_eq!(bound(found), ["F1 save-position", "Shift+F2 rtsr"]);
}

#[test]
fn hotkeys_a_line_each_are_read() {
    let folder = folder();
    let text = "; hotkeys\n# F9 NO_DEATH\n//\n\nCTRL SHIFT F5 NO_DEATH\nF6 QUITOUT\n\
        CTRL F7 FPS 144\nF8 GAME_SPEED_50PC\nALT D1 CHAR_MESH\nQUITOUT\nnonsense\n";
    let path = write(folder.path(), "ertool_hotkeys.txt", text);
    let found = &read(&path).unwrap()[0];
    let all = ["Ctrl+Shift+F5 no-death", "F6 quitout", "F8 game-speed 0.5"];
    assert_eq!(bound(found), all);
    assert_eq!(
        found.left,
        [r#"Ctrl+F7 for "FPS 144""#, r#"Alt+1 for "Char Mesh""#]
    );

    let path = write(folder.path(), "ds3tool_hotkeys.txt", "F1 INF_FP\nF2 DIE\n");
    let found = &read(&path).unwrap()[0];
    assert_eq!(bound(found), ["F1 infinite-fp"]);
    assert_eq!(found.left, [r#"F2 for "Die""#]);
}

#[test]
fn what_is_drawn_over_the_game_is_read() {
    let folder = folder();
    let text = r#"
        commands = [
          { savefile_manager = "ctrl+o" },
          { character_stats = true },
          { cycle_speed = [0.5, 1.0], hotkey = "8", label = "Speed" },
          { group = "Positions", commands = [
            { nudge = 1.0, nudge_up = "[", nudge_down = "]" },
            { position = "h", save = "rshift+h" },
            { position = "j" },
            { position = "k", save = "rshift+k" },
          ]},
          { flag = "poise_view" },
          { flags = ["no_goods_consume", "no_arrows_consume"], hotkey = "4", label = "Inf" },
          { flag = "deathcam", hotkey = "l3+r3" },
          { quitout = "p" },
        ]
        [settings]
        display = "0"
        indicators = [
          { indicator = "igt", enabled = true },
          { indicator = "position", enabled = false },
          { indicator = "fps", enabled = true },
        ]
    "#;
    let path = write(folder.path(), "tool/jdsd_er_practice_tool.toml", text);
    let found = &read(folder.path()).unwrap()[0];
    assert_eq!((found.tool, &found.at), (Tool::EldenRing, &path));
    let all = [
        "H restore-position",
        "Shift+H save-position",
        "J restore-position2",
        "4 infinite-consumables",
        "4 infinite-arrows",
        "P quitout",
        "0 panel toggle",
    ];
    assert_eq!(bound(found), all);
    assert_eq!(found.shown, ["play-time"]);
    let left = [
        r#"Ctrl+O for "Savefile Manager""#,
        r#"8 for "Cycle Speed""#,
        r#"BracketLeft for "Nudge Up""#,
        r#"BracketRight for "Nudge Down""#,
        r#"K for "Position 3""#,
        r#"Shift+K for "Save Position 3""#,
        r#"l3+r3 for "Deathcam""#,
        r#""FPS" over the game"#,
    ];
    assert_eq!(found.left, left);
}

fn config(program: &str, settings: &[(&str, u32)]) -> String {
    let settings = settings.iter().map(|(name, code)| {
        format!(
            "<setting name=\"{name}\" serializeAs=\"String\">\n<value>{code}</value>\n</setting>\n"
        )
    });
    let settings: String = settings.collect();
    format!(
        "<?xml version=\"1.0\"?><configuration><userSettings><{program}.Properties.Settings>\
         {settings}</{program}.Properties.Settings></userSettings></configuration>"
    )
}

#[test]
fn the_newest_dotnet_settings_are_found() {
    let folder = folder();
    let gadget = "JKAnderson/DSR-Gadget.exe_Url_abc";
    let old = config("DSR_Gadget", &[("HotkeyMenu", 112)]);
    let old = write(
        folder.path(),
        &format!("{gadget}/1.0.0.0/user.config"),
        &old,
    );
    let long_ago = std::time::SystemTime::UNIX_EPOCH;
    let file = fs::File::options().write(true).open(old).unwrap();
    file.set_modified(long_ago).unwrap();
    let codes = [
        ("HotkeysEnable", 1),
        ("HotkeyGravity", 27),
        ("HotkeyDeadMode", 113),
        ("HotkeyUp", 107),
        ("HotkeyMenu", 9),
    ];
    let new = config("DSR_Gadget", &codes);
    write(
        folder.path(),
        &format!("{gadget}/1.1.0.0/user.config"),
        &new,
    );
    let meta = config(
        "DS2S_META",
        &[("FastQuit", 116), ("SH32FID", 116), ("Up", 0)],
    );
    write(
        folder.path(),
        "DS2S META/DS2S META_Url_x/2.4.0.0/user.config",
        &meta,
    );
    write(folder.path(), "Other/Other_x/1.0.0.0/user.config", &new);

    let places = Places {
        local: vec![folder.path().into()],
        ..Places::default()
    };
    let mut found = find(&places);
    found.sort_by_key(|found| found.tool.id());
    let [meta, gadget] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(
        (meta.tool, bound(meta)),
        (Tool::Meta, vec!["F5 quitout".into()])
    );
    assert_eq!(
        (gadget.tool, bound(gadget)),
        (Tool::Gadget, vec!["F2 no-death".into()])
    );
    assert_eq!(
        gadget.left,
        [r#"NumAdd for "Up""#, r#"key 9 for "Hotkey Menu""#]
    );
}

#[test]
fn everything_is_found_once_and_nothing_is_changed() {
    let folder = folder();
    let settings = write(
        folder.path(),
        "roaming/TarnishedTool/settings.txt",
        TARNISHED,
    );
    let text = "commands = [{ flag = \"no_death\", hotkey = \"6\" }]";
    write(
        folder.path(),
        "likely/a/b/jdsd_dsiii_practice_tool.toml",
        text,
    );
    write(
        folder.path(),
        "likely/a/b/c/jdsd_dsiii_practice_tool.toml",
        text,
    );
    write(
        folder.path(),
        "likely/broken/jdsd_er_practice_tool.toml",
        "commands = [",
    );
    write(folder.path(), "likely/settings.txt", TARNISHED);
    let likely = folder.path().join("likely");
    let places = Places {
        roaming: vec![folder.path().join("roaming"), folder.path().join("gone")],
        local: Vec::new(),
        likely: vec![likely.clone(), likely.join("a")],
    };
    let tools: Vec<_> = find(&places).iter().map(|found| found.tool).collect();
    // `c` is only two deep from `a`.
    let all = [Tool::TarnishedTool, Tool::DarkSouls3, Tool::DarkSouls3];
    assert_eq!(tools, all);
    assert_eq!(fs::read_to_string(settings).unwrap(), TARNISHED);
}

#[test]
fn damaged_files_are_no_reason_to_panic() {
    let folder = folder();
    let deep = "{commands=[".repeat(3000);
    for (name, bytes) in [
        ("jdsd_er_practice_tool.toml", deep.as_bytes()),
        ("jdsd_er_practice_tool.toml", b"commands = 3".as_slice()),
        ("ertool_hotkeys.txt", b"\xff\xfe\x00 CTRL \x00NO_DEATH"),
        (
            "TarnishedTool/settings.txt",
            b"HotkeyActionIds==;=;;NoDeath=+;\xf0\x9f",
        ),
        (
            "user.config",
            b"<DSR_Gadget.Properties.Settings><setting name=\"HotkeyMenu\"><value>",
        ),
    ] {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let read = read(&path).unwrap_or_default();
        assert!(read.is_empty(), "{read:?}");
    }
    let path = write(
        folder.path(),
        "ertool_hotkeys.txt",
        &"F1 QUITOUT\n".repeat(500_000),
    );
    assert!(read(&path).is_err());
}

#[test]
fn names_are_words() {
    for (name, all) in [
        ("FasterDeath", "Faster Death"),
        ("ONE_HP", "One HP"),
        ("ik_foot_ray", "Ik Foot Ray"),
        ("NoClip2Fast", "No Clip2 Fast"),
        ("", ""),
    ] {
        assert_eq!(words(name), all);
    }
}

#[test]
fn presets_belong_to_the_tool_they_are_beside() {
    let folder = folder();
    let ertool = write(folder.path(), "ERTool/ertool_hotkeys.txt", "F6 QUITOUT\n");
    write(
        folder.path(),
        "ERTool/builds.txt",
        "Bleed|Uchigatana|Blood|Default|0|1\n",
    );
    write(folder.path(), "ERTool/grace_profiles.txt", "Start:76100\n");
    let csv = write(
        folder.path(),
        "SilkySouls3/CustomLoadouts.csv",
        "LOADOUT,SL1\nEND\n",
    );
    write(folder.path(), "SilkySouls2/CustomLoadouts.csv", "");
    write(folder.path(), "TarnishedTool/GracePresets.json", "[]");
    let kinds = |found: &Found| {
        let kinds: Vec<_> = found.presets.iter().map(|presets| presets.kind).collect();
        (found.tool, found.bindings.len(), kinds)
    };
    let all = [
        (Tool::SilkySouls3, 0, vec![Kind::Loadouts]),
        (Tool::ErTool, 1, vec![Kind::Loadouts, Kind::Graces]),
    ];
    let places = Places {
        roaming: vec![folder.path().into()],
        ..Places::default()
    };
    let found = find(&places);
    assert_eq!(found.iter().map(kinds).collect::<Vec<_>>(), all);
    assert_eq!(found[1].at, ertool);
    // Chosen: all of them, one tool's folder, or a file.
    let read = |path: &Path| read(path).unwrap().iter().map(kinds).collect::<Vec<_>>();
    assert_eq!(read(folder.path()), all);
    assert_eq!(read(ertool.parent().unwrap()), all[1..]);
    assert_eq!(read(csv.parent().unwrap()), all[..1]);
    assert_eq!(read(&csv), all[..1]);
    // Two tools have one of this name.
    let anywhere = write(folder.path(), "x/CustomLoadouts.csv", "LOADOUT,SL1\nEND\n");
    assert_eq!(read(&anywhere), []);
}
