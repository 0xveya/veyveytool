use super::*;
use toml::Table as Settings;

/// Not those of whoever runs the tests.
fn all() -> Vec<Part> {
    let parts = veyveytool_core::settings::ALL.iter();
    parts.map(|part| part.as_new()).collect()
}

struct Read {
    layer: Layer,
    problems: Vec<String>,
}

fn new() -> Script {
    Script::new(Rc::new(Runtime::new().unwrap()), all()).unwrap()
}

fn read(source: &str) -> Read {
    let script = new();
    let problems = script.run("init.lua", source).unwrap();
    Read {
        layer: script.layer(),
        problems,
    }
}

fn part(script: &Read, name: &str) -> String {
    let layer = &script.layer;
    let part = layer.part(name).cloned().unwrap_or_else(Settings::new);
    part.to_string().trim().to_owned()
}

#[test]
fn settings_have_the_names_of_the_files() {
    let script = read(
        r##"
        veyveytool.hits.apart_ms = 2000
        vt.hits["follow-game"] = false
        vt.hits_look.colors.hit = "#ff5555"
        vt.appearance = { theme = "Nord", scale = 110 }
        vt.sidebar.hidden = { "map", "attach_options" }
        vt.pages.pages["x"].sized = true
        vt.global_hotkeys.entries = {
            { game = "elden-ring", command = "saves", value = "next", combo = "Ctrl+Alt+F1" },
        }
        vt.game_panel.elden_ring.run = true
        vt.game_panel["dark-souls-1"].values = { "play_time", "position" }
        "##,
    );
    assert_eq!(script.problems, Vec::<String>::new());
    let panel: Settings = part(&script, "game-panel").parse().unwrap();
    assert_eq!(panel["elden-ring"]["run"].as_bool(), Some(true));
    assert_eq!(
        panel["dark-souls-1"]["values"][0].as_str(),
        Some("play-time")
    );
    assert_eq!(
        part(&script, "hits"),
        "apart-ms = 2000\nfollow-game = false"
    );
    assert_eq!(part(&script, "hits-look"), "[colors]\nhit = \"#ff5555\"");
    assert_eq!(
        part(&script, "appearance"),
        "appearance = \"Nord\"\nscale = 110"
    );
    assert_eq!(
        part(&script, "sidebar"),
        "hidden = [\"map\", \"attach-options\"]"
    );
    assert_eq!(script.layer.place("hits.apart-ms"), Some("init.lua:2"));
}

#[test]
fn a_mistake_says_where_and_what_was_meant() {
    let script = read(
        r##"
vt.hits.apart = 5
vt.hitz.splits = false
vt.home = {
    screen = "run",
    loads_save = "yes",
}
vt.hits_look.colors.hit = "red"
vt.keybinds.bindings = { home = "Alt+2" }
vt.global_hotkeys.entries = { { game = "elden-ring", command = "savez" } }
vt.overlay.design = "//somewhere/else"
vt.hits_look.row = 300
vt.hits.splits = false
vt.hits_look.columns = { "time", 5 }
"##,
    );
    let expected = [
        "init.lua:2: There's no hits.apart. Did you mean apart_ms?",
        "init.lua:3: There's no veyveytool.hitz. Did you mean hits?",
        "init.lua:6: home.loads_save takes true or false, not \"yes\"",
        "init.lua:5: home.screen takes \"runs\", \"recent\", \"workspace\", \"bosses\" or \
         \"launcher\", not \"run\". Did you mean \"runs\"?",
        "init.lua:8: hits_look.colors.hit: \"red\" isn't #rrggbb",
        "init.lua:9: keybinds.bindings.home: Alt+2 is already used by Home",
        "init.lua:10: global_hotkeys.entries: savez: None of its games has this command",
        "init.lua:11: overlay.design can't be in the network",
        "init.lua:12: hits_look.row takes a whole number from 0 to 255, not 300",
        "init.lua:14: hits_look.columns[2] takes \"time\", \"hits\", \"way\", \"difference\", \
         \"best\" or \"best-time\", not 5",
    ];
    assert_eq!(script.problems, expected);
    // The rest counts.
    assert_eq!(part(&script, "hits"), "splits = false");
}

#[test]
fn settings_can_be_read_and_lists_changed() {
    let script = read(
        r#"
        vt.hits.apart_ms = vt.hits.apart_ms + 1
        if vt.hits.follow_game then vt.saves.describe = false end
        table.insert(vt.hits_look.columns, "best-time")
        for name, on in pairs(vt.hits) do
            if on == true then vt.hits[name] = false end
        end
        vt.home.screen = "bosses"
        vt.home.screen = nil
        "#,
    );
    assert_eq!(script.problems, Vec::<String>::new());
    let hits = part(&script, "hits");
    assert!(
        hits.contains("follow-game = false") && hits.contains("apart-ms"),
        "{hits}"
    );
    assert!(part(&script, "hits-look").contains("\"time\", \"best-time\""));
    assert_eq!(part(&script, "saves"), "describe = false");
    assert_eq!(part(&script, "home"), "");
}

#[test]
fn what_comes_before_an_error_counts() {
    let script = read("vt.hits.splits = false\nnope.x = 1\nvt.hits.hits = false");
    assert_eq!(part(&script, "hits"), "splits = false");
    assert_eq!(script.problems.len(), 1);
    assert!(
        script.problems[0].starts_with("init.lua:2: "),
        "{:?}",
        script.problems
    );
    let error = new().run("init.lua", "vt.hits.splits = = 1").unwrap_err();
    assert!(error.starts_with("init.lua:1: "), "{error}");
}

#[test]
fn every_setting_has_a_name_and_takes_its_own_value() {
    for part in all() {
        let now = part.stored().unwrap();
        let schema = part.schema().to_value();
        let known = shape::Shape::of(&schema);
        for (name, value) in &now {
            if schema["properties"][name]["x-lua"] == false {
                assert!(known.field(name).is_none());
                continue;
            }
            let field = known.field(name);
            let field = field.unwrap_or_else(|| panic!("{}: no name for {name}", part.file));
            let lua = Runtime::new().unwrap();
            let given = field.shape.give(value, lua.lua()).unwrap();
            let taken = field.shape.take(&given, name).unwrap();
            assert_eq!(&taken, value, "{}: {name}", part.file);
        }
    }
}

#[test]
fn a_second_file_goes_on_from_the_first() {
    let script = new();
    let set = "local step = 5\nvt.hits.apart_ms = 100 * step";
    assert!(script.run("init.lua", set).unwrap().is_empty());
    let more = "\nvt.hits.apart_ms = vt.hits.apart_ms + 1\nvt.hitz = 1";
    let problems = script.run("notes.lua", more).unwrap();
    assert!(problems[0].starts_with("notes.lua:3: "), "{problems:?}");
    let layer = script.layer();
    assert_eq!(layer.place("hits.apart-ms"), Some("notes.lua:2"));
    let set = layer.part("hits").unwrap()["apart-ms"].as_integer();
    assert_eq!(set, Some(501));
}
