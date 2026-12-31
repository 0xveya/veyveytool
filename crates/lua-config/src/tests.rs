use super::*;
use shape::Shape;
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
    let problems = script.run("init.lua", source).unwrap().problems;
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
        let known = Shape::of(&schema);
        for (name, value) in &now {
            if schema["properties"][name]["x-lua"] == false {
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
    assert!(script.run("init.lua", set).unwrap().problems.is_empty());
    let more = "\nvt.hits.apart_ms = vt.hits.apart_ms + 1\nvt.hitz = 1";
    let problems = script.run("notes.lua", more).unwrap().problems;
    assert!(problems[0].starts_with("notes.lua:3: "), "{problems:?}");
    let layer = script.layer();
    assert_eq!(layer.place("hits.apart-ms"), Some("notes.lua:2"));
    let set = layer.part("hits").unwrap()["apart-ms"].as_integer();
    assert_eq!(set, Some(501));
}

fn say(text: &str) -> Ask {
    Ask::Say(text.to_owned())
}

#[test]
fn keys_and_rows_run_functions() {
    let script = new();
    let source = r#"
        local count = 0
        vt.keymap.set("<C-S-e>", function()
            count = count + 1
            vt.cmd("saves next")
            vt.appearance.theme = "Nord"
            print("pressed", count)
        end, { desc = "Next save" })
        vt.keymap.set("Ctrl+Alt+P", "<C-k>")
        vt.keymap.set("F9", "no-death on")
        vt.keymap.set("F9", "no-death off")
        vt.keymap.del("<C-b>")
        vt.palette.add("Stream", function() vt.nope.x = 1 none() end, { detail = "Mine" })
    "#;
    let done = script.run("init.lua", source).unwrap();
    assert_eq!((done.asks, done.problems), (vec![], vec![]));
    let command = |name: &str, value: &str| Command {
        name: name.into(),
        value: Some(value.into()),
    };
    assert_eq!(script.key("Ctrl+Alt+P"), Some(Does::Key("Ctrl+K".into())));
    let last = Does::Command(command("no-death", "off"));
    assert_eq!(script.key("F9"), Some(last));
    assert_eq!(script.key("Ctrl+B"), Some(Does::Nothing));
    assert_eq!(script.key("Ctrl+K"), None);
    assert_eq!(script.keys()[0].about, "Next save");
    let Some(Does::Call(function)) = script.key("Ctrl+Shift+E") else {
        panic!("no function");
    };
    script.call(function);
    let done = script.call(function);
    assert_eq!(
        done.asks,
        [Ask::Command(command("saves", "next")), say("pressed 2")]
    );
    assert_eq!(
        script.layer().place("appearance.appearance"),
        Some("init.lua:6")
    );
    let entry = script.entries().remove(0);
    assert_eq!(
        (entry.title.as_str(), entry.detail.as_str()),
        ("Stream", "Mine")
    );
    let Does::Call(function) = entry.does else {
        panic!("no function");
    };
    let done = script.call(function);
    assert_eq!(done.problems.len(), 2, "{:?}", done.problems);
    assert!(done.problems[0].starts_with("init.lua:13: There's no veyveytool.nope"));
    assert!(done.problems[1].starts_with("init.lua:13: attempt to call"));
}

#[test]
fn functions_wait_for_events() {
    let script = new();
    let source = r#"
        vt.on("split", function(e) print(e.run, e.split, e.next, e.hits) end)
        vt.on("theme", function(e) print(e.name) end)
        vt.on("theme", function(e) while true do end end)
    "#;
    assert!(script.run("init.lua", source).unwrap().problems.is_empty());
    let done = script.tell(&Event::Split {
        run: "Any%".into(),
        split: "Margit".into(),
        next: None,
        hits: 3,
    });
    assert_eq!(done.asks, [say("Any% Margit nil 3")]);
    let done = script.tell(&Event::Theme {
        name: "Nord".into(),
    });
    assert_eq!(done.asks, [say("Nord")]);
    assert!(done.problems[0].contains("took too long"), "{done:?}");
    let game = "elden-ring".into();
    assert!(script.tell(&Event::Attach { game }).asks.is_empty());
}

#[test]
fn mistakes_in_keys_are_told() {
    let script = read(
        r#"vt.cmd("saves next")
vt.keymap.set("e", "saves next")
vt.keymap.set("F5", "savs next")
vt.keymap.set("F5", 3)
vt.keymap.set("F5", "<C-nope>")
vt.on("splits", function() end)
vt.palette.add("Next", "nope")
vt.on("split", 5)
vt.palette.add({}, "saves next")
vt.keymap.set(nil, "saves next")
vt.keymap.del(5)
vt.keymap.set("n", "<C-e>", "saves next")
vt.hits.splitz = true"#,
    );
    let starts = [
        "init.lua:1: cmd only works in a function",
        "init.lua:2: e: E needs Ctrl, Alt or Super",
        "init.lua:3: F5: There's no command \"savs\". Did you mean \"saves\"?",
        "init.lua:4: F5: it needs a function",
        "init.lua:5: F5: <C-nope>: ",
        "init.lua:6: There's no event \"splits\". Did you mean \"split\"?",
        "init.lua:7: Next: There's no command \"nope\".",
        "init.lua:8: split: it needs a function to run, not 5",
        "init.lua:9: vt.palette.add takes a title, not a table",
        "init.lua:10: vt.keymap.set takes a key, not nothing",
        "init.lua:11: vt.keymap.del takes a key, not 5",
        "init.lua:12: vt.keymap.set takes a key, what it does",
        "init.lua:13: There's no hits.splitz",
    ];
    assert_eq!(script.problems.len(), starts.len(), "{:?}", script.problems);
    for (problem, start) in script.problems.iter().zip(starts) {
        assert!(problem.starts_with(start), "{problem}");
    }
}

#[test]
fn the_panel_has_a_key_of_the_app_until_it_gets_another() {
    let keys = |source: &str| {
        let script = read(source);
        assert_eq!(script.problems, Vec::<String>::new());
        let layer = &script.layer;
        let entries = layer.part("global-hotkeys").unwrap()["entries"].clone();
        let combo = |entry: &toml::Value| entry["combo"].as_str().unwrap().to_owned();
        let combos: Vec<_> = entries.as_array().unwrap().iter().map(combo).collect();
        combos.join(" ")
    };
    let panel = r#"vt.hotkey.set("<C-0>", "panel toggle")"#;
    let usual = r#"vt.hotkey.set("<RShift>", "panel toggle")"#;
    assert_eq!(
        keys(r#"vt.hotkey.set("<C-9>", "saves next")"#),
        "RShift Ctrl+9"
    );
    assert_eq!(keys(panel), "Ctrl+0");
    assert_eq!(keys(&format!("{usual}\n{panel}")), "RShift Ctrl+0");
    assert_eq!(keys(&format!("{panel}\n{usual}")), "Ctrl+0 RShift");
    assert_eq!(keys(r#"vt.hotkey.del("<RShift>")"#), "");
    assert_eq!(
        keys(r#"vt.hotkey.set("<RCtrl>", "saves next")"#),
        "RShift RCtrl"
    );
    let wrong = read(r#"vt.keymap.set("<RShift>", "saves next")"#);
    assert!(wrong.problems[0].contains("only works in vt.hotkey.set"));
}

#[test]
fn hotkeys_have_a_line_each() {
    let script = read(
        r#"vt.global_hotkeys.entries = {
    { game = "elden-ring", command = "saves", value = "last", combo = "Ctrl+0" },
    { game = "bloodborne", command = "saves", value = "last", combo = "Ctrl+0" },
    { game = "bloodborne", command = "saves", value = "last", combo = "Ctrl+9" },
}
vt.hotkey.set("<C-0>", "saves next", { games = { "elden-ring" } })
vt.hotkey.set("<C-0>", "saves previous", { games = "elden-ring", pad = "R1+R2" })
vt.hotkey.set("", "saves next", { pad = "L1+L2" })
vt.hotkey.del("<C-9>")
vt.hotkey.set("", "saves next")
vt.hotkey.set("<C-1>", "saves next", { game = "elden-ring" })
vt.hotkey.set("<C-1>", "savs next")
vt.hotkey.set("<C-1>", "saves next", { games = { "eldn" } })"#,
    );
    let starts = [
        "init.lua:10: vt.hotkey.set needs a key, or pad",
        "init.lua:11: <C-1>: There's no game, only games and pad",
        "init.lua:12: <C-1>: There's no command \"savs\".",
        "init.lua:13: global_hotkeys.entries: saves: There's no game \"eldn\"",
    ];
    assert_eq!(script.problems.len(), starts.len(), "{:?}", script.problems);
    for (problem, start) in script.problems.iter().zip(starts) {
        assert!(problem.starts_with(start), "{problem}");
    }
    let entries = &script.layer.part("global-hotkeys").unwrap()["entries"];
    let shown = |entry: &toml::Value| {
        let text = |name: &str| entry.get(name).and_then(toml::Value::as_str).unwrap_or("");
        format!("{} {} {}", text("combo"), text("value"), text("game"))
    };
    let shown: Vec<_> = entries.as_array().unwrap().iter().map(shown).collect();
    let expected = [
        "Ctrl+0 last bloodborne",
        "Ctrl+0 next elden-ring",
        "Ctrl+0 previous elden-ring",
        " next elden-ring",
    ];
    assert_eq!(shown, expected);
}

#[test]
fn what_is_exported_is_the_same_when_it_is_read() {
    let parts = all();
    let start = export(&parts, true).unwrap();
    let nothing = read(&start);
    assert_eq!(
        (nothing.problems, nothing.layer),
        (vec![], Layer::default())
    );
    // Everything on. The first lines are examples.
    let (_, lines) = start.split_once("as it's set now:\n").unwrap();
    let on = |line: &str| line.strip_prefix("-- ").unwrap_or(line).to_owned();
    let titles = parts
        .iter()
        .map(|part| format!("-- {}", part.group.title()));
    let titles: Vec<_> = titles.collect();
    let lines = (lines.lines()).filter(|line| !titles.iter().any(|title| title == line));
    let lines = lines.map(on).collect::<Vec<_>>().join("\n");
    let read = read(&format!("local vt = veyveytool\n{lines}"));
    assert_eq!(read.problems, Vec::<String>::new());
    for part in parts {
        let mut table = part.defaults().unwrap();
        let before = table.clone();
        let set = read.layer.part(part.name()).cloned().unwrap_or_default();
        veyveytool_core::config::merge(&mut table, &set);
        assert_eq!(table, before, "{}", part.name());
    }
}

#[test]
fn a_table_has_no_order() {
    let script = Script::new(
        Rc::new(Runtime::new().unwrap()),
        vec![veyveytool_core::custom::written::PART],
    )
    .unwrap();
    // Names in a table come in another order for each one.
    let one = |number: usize, widths: &str| {
        format!(
            "vt.workspaces.Main{number} = {{
    game = \"elden-ring\",
    panes = {{ {{ \"target/target-health\" }}, {{ \"hits\" }} }},
    widths = {widths},
    canvas = {{ {{ pane = \"player/stats\", x = 0, y = 0, w = 500, h = 500 }} }},
}}\n"
        )
    };
    let all: String = (0..20).map(|number| one(number, "{ 1, 2 }")).collect();
    assert_eq!(script.run("init.lua", &all).unwrap().problems, [""; 0]);
    let layer = script.layer();
    let main = &layer.part("workspaces").unwrap()["Main7"];
    assert_eq!(main.as_table().unwrap().len(), 4);
    // Only what's wrong is left out.
    let problems = script.run("init.lua", &one(99, "{ 1 }")).unwrap().problems;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("init.lua:4: workspaces.Main99.widths: "));
    let layer = script.layer();
    let main = &layer.part("workspaces").unwrap()["Main99"];
    assert_eq!(main.as_table().unwrap().len(), 3);
}

#[test]
fn an_editor_knows_every_name() {
    let parts = veyveytool_core::settings::ALL;
    let types = types(parts);
    // It's Lua itself.
    new().lua.load("types.lua", &types).unwrap();
    for part in parts {
        let name = shape::lua_name(part.name());
        assert!(types.contains(&format!("---@field {name} veyveytool.{name}\n")));
        let Shape::Fields(fields) = Shape::of(&part.schema().to_value()) else {
            panic!("{name} has no names");
        };
        let class = format!("---@class veyveytool.{name}\n");
        let (_, class) = types.split_once(&class).unwrap();
        let class = class.split("\n\n").next().unwrap();
        for field in fields {
            let lua = &field.lua;
            let there = [
                format!("{lua} "),
                format!("{lua}? "),
                format!("[{lua:?}]? "),
            ];
            let mut there = there.iter().map(|name| format!("---@field {name}"));
            let is_there = there.any(|field| class.contains(&field));
            assert!(is_there, "{name}.{}", field.lua);
        }
    }
    for (event, _) in Event::ALL {
        assert!(types.contains(&format!("---@class veyveytool.event.{event}\n")));
        assert!(types.contains(&format!("fun(event: {event:?}, ")));
    }
}

#[test]
fn a_setting_can_be_left_out() {
    let schema = serde_json::json!({ "type": "object", "properties": {
        "shown": { "type": "boolean" },
        "always-there": { "type": "boolean", "x-lua": false },
    }});
    let shape = Shape::of(&schema);
    assert!(shape.field("shown").is_some() && shape.field("always_there").is_none());
}

/// Every setting on its own with another value, as far as it fits.
fn others(part: Part) -> Vec<Settings> {
    fn change(shape: &Shape, value: &toml::Value) -> Vec<toml::Value> {
        use toml::Value as Setting;
        match (shape, value) {
            (Shape::Bool, Setting::Boolean(on)) => vec![(!on).into()],
            (Shape::Integer { .. }, Setting::Integer(number)) => {
                vec![(number + 1).into(), (number - 1).into(), 100.into()]
            }
            (Shape::Number, Setting::Float(number)) => vec![(number * 0.7 + 0.1).into()],
            (Shape::Color, _) => vec!["#123456".into()],
            (Shape::Word(words), _) => {
                let words = words.iter().map(|(word, _)| word.clone().into());
                words.filter(|word| word != value).take(2).collect()
            }
            (Shape::Text, _) => {
                let texts = [
                    "Nord",
                    "Alt+7",
                    "two\nlines ]] \"x\"\n[[a]",
                    "tab\r\n\u{1b}",
                ];
                texts.map(Setting::from).into()
            }
            (Shape::List(each), Setting::Array(items)) => {
                let mut fewer = items.clone();
                fewer.reverse();
                fewer.pop();
                let item = some(each).map(|item| Setting::Array(vec![item]));
                std::iter::once(fewer.into()).chain(item).collect()
            }
            (Shape::Any(shapes), _) => shapes.iter().flat_map(|it| change(it, value)).collect(),
            (shape, Setting::Table(all)) if shape.has_names() => {
                let mut changed = Vec::new();
                let names: Vec<_> = match shape {
                    Shape::Fields(fields) => fields.iter().map(|it| it.name.clone()).collect(),
                    _ => all.keys().cloned().chain(["new one".into()]).collect(),
                };
                for name in names {
                    let of = match shape {
                        Shape::Map(each) => each,
                        shape => &shape.field(&name).unwrap().shape,
                    };
                    let values = match all.get(&name) {
                        Some(value) => change(of, value),
                        None => {
                            let some = some(of).into_iter();
                            some.flat_map(|it| [change(of, &it), vec![it]].concat())
                                .collect()
                        }
                    };
                    for value in values {
                        let mut all = all.clone();
                        all.insert(name.clone(), value);
                        changed.push(all.into());
                    }
                }
                changed
            }
            _ => Vec::new(),
        }
    }
    /// Something of this shape.
    fn some(shape: &Shape) -> Option<toml::Value> {
        Some(match shape {
            Shape::Bool => true.into(),
            Shape::Integer { least, .. } => least.unwrap_or(0).into(),
            Shape::Number => 1.5.into(),
            Shape::Text => "saves".into(),
            Shape::Color => "#123456".into(),
            Shape::Word(words) => words.last()?.0.clone().into(),
            Shape::List(each) => vec![some(each)?].into(),
            Shape::Tuple(all) => all.iter().map(some).collect::<Option<Vec<_>>>()?.into(),
            Shape::Map(each) => Settings::from_iter([("a b".to_owned(), some(each)?)]).into(),
            Shape::Fields(fields) => {
                let fields = fields.iter();
                let fields = fields.filter_map(|it| Some((it.name.clone(), some(&it.shape)?)));
                fields.collect::<Settings>().into()
            }
            Shape::Any(all) => some(all.first()?)?,
        })
    }
    let shape = Shape::of(&part.schema().to_value());
    let changed = change(&shape, &part.defaults().unwrap().into());
    // Commands and keys fit only each other.
    let mut hotkeys = Vec::new();
    if part.name() == "global-hotkeys" {
        for text in [
            "game = 'elden-ring'\ncommand = 'panel'\nvalue = 'toggle'\ncombo = 'Ctrl+0'",
            "game = 'bloodborne'\ngames = ['bloodborne', 'elden-ring']\ncommand = 'hits'\n\
             value = 'reset'\ncombo = 'Alt+Shift+D'\npad = 'R1+R2'",
            "game = 'elden-ring'\ncommand = 'no-death'\ncombo = ''",
        ] {
            let entries = format!("has_panel_key = true\n[[entries]]\n{text}");
            hotkeys.push(toml::from_str::<Settings>(&entries).unwrap().into());
        }
        // With the one of the app, before and after another.
        let usual = part.defaults().unwrap();
        for at in [0, 1] {
            let other = toml::from_str::<Settings>(
                "game = 'elden-ring'\ncommand = 'no-death'\ncombo = 'Alt+D'",
            );
            let mut all = usual.clone();
            let entries = all["entries"].as_array_mut().unwrap();
            entries.insert(at, other.unwrap().into());
            hotkeys.push(all.into());
        }
    }
    let changed = changed.into_iter().chain(hotkeys);
    let changed = changed.filter_map(|value| match value {
        toml::Value::Table(table) => part.full(table).ok(),
        _ => None,
    });
    changed
        .filter(|table| part.fits(table.clone()).is_ok())
        .collect()
}

#[test]
fn every_other_value_is_the_same_when_it_is_read() {
    for part in all() {
        let usual = part.defaults().unwrap();
        let others = others(part);
        let is_changed = |name: &String| others.iter().any(|it| it.get(name) != usual.get(name));
        let shape = shape::Shape::of(&part.schema().to_value());
        for name in usual.keys().filter(|name| shape.field(name).is_some()) {
            assert!(is_changed(name), "{}.{name} was never changed", part.name());
        }
        for now in others {
            let text = write::written(vec![(part, now.clone())], false).unwrap();
            let read = read(&text);
            assert_eq!(read.problems, Vec::<String>::new(), "{text}");
            let mut table = usual.clone();
            let set = read.layer.part(part.name()).cloned().unwrap_or_default();
            veyveytool_core::config::merge(&mut table, &set);
            assert_eq!(part.full(table).unwrap(), now, "{text}");
        }
    }
}

#[test]
fn the_key_of_the_app_is_only_said_if_it_has_to() {
    let find = |part: &Part| part.name() == "global-hotkeys";
    let part = all().into_iter().find(find).unwrap();
    let said = |entries: Vec<toml::Value>| {
        let mut now = part.defaults().unwrap();
        now.insert("entries".into(), entries.into());
        let text = write::written(vec![(part, now)], false).unwrap();
        let lines = text.lines().filter(|line| line.starts_with("vt."));
        lines.collect::<Vec<_>>().join("\n")
    };
    let usual = part.defaults().unwrap()["entries"][0].clone();
    let other: Settings =
        toml::from_str("game = 'elden-ring'\ncommand = 'no-death'\ncombo = 'Alt+D'").unwrap();
    let other = toml::Value::from(other);
    let line = r#"vt.hotkey.set("<A-d>", "no-death", { games = { "elden-ring" } })"#;
    let own = r#"vt.hotkey.set("<RShift>", "panel toggle")"#;
    assert_eq!(said(vec![usual.clone()]), "");
    assert_eq!(said(vec![]), r#"vt.hotkey.del("<RShift>")"#);
    assert_eq!(said(vec![usual.clone(), other.clone()]), line);
    assert_eq!(said(vec![other, usual]), format!("{line}\n{own}"));
}

#[test]
fn an_export_is_nice_to_read() {
    let settings = |text: &str| toml::from_str::<Settings>(text).unwrap();
    let set = [
        ("hits", "apart-ms = 2000"),
        ("appearance", "appearance = 'Nord'\nscale = 125"),
        (
            "global-hotkeys",
            "flash = false\n\
             [[entries]]\ngame = 'elden-ring'\ncommand = 'panel'\nvalue = 'toggle'\n\
             combo = 'Ctrl+0'\n\
             games = ['dark-souls-1', 'dark-souls-2', 'dark-souls-3', 'bloodborne', 'elden-ring']\n\
             [[entries]]\ngame = 'elden-ring'\ncommand = 'no-death'\ncombo = 'Alt+Shift+D'\n\
             pad = 'R1+R2'",
        ),
        (
            "pages",
            "[pages.elden-ring-Player]\norder = ['Survive', 'Runes']",
        ),
        ("sidebar", "hidden = ['events']"),
    ];
    let parts = all().into_iter().map(|part| {
        let set = set.iter().find(|(name, _)| *name == part.name());
        let set = set.map_or_else(Settings::new, |(_, text)| settings(text));
        let now = part.full(set).unwrap();
        (part, now)
    });
    let text = write::written(parts.collect(), false).unwrap();
    assert_eq!(
        text,
        r#"local vt = veyveytool

-- Look
vt.appearance.theme = "Nord" -- The name of the theme.
vt.appearance.scale = 125

-- Sidebar and Home
vt.sidebar.hidden = { "events" }
vt.pages.pages["elden-ring-Player"] = { order = { "Survive", "Runes" } }

-- Keys
vt.global_hotkeys.flash = false -- Flash the matching control in the workspace when a hotkey runs.
vt.hotkey.set("<C-0>", "panel toggle")
vt.hotkey.set("<A-S-d>", "no-death", { games = { "elden-ring" }, pad = "R1+R2" })

-- Hits
vt.hits.apart_ms = 2000 -- Hits this many milliseconds apart or less are one.
"#
    );
}
