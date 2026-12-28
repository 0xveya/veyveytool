use super::*;
use crate::library::{Library, Operation, items};
use veyveytool_games::{
    darksouls2::resources::bonfires::BONFIRES,
    eldenring::resources::{graces::GRACES, items::ITEMS},
};

const LOADOUT: &str = r#"[{"Name":"RL1 start","Items":[
    {"ItemName":"Uchigatana","Quantity":1,"Upgrade":5,"AshOfWarName":"Unsheathe","AffinityName":"Keen"},
    {"ItemName":"Not a real item","Quantity":1,"Upgrade":0,"AshOfWarName":null,"AffinityName":null},
    {"ItemName":"Golden Rune [1]","Quantity":0,"Upgrade":0,"AshOfWarName":null,"AffinityName":null}
]}]"#;

fn action(name: &str) -> Action {
    Action {
        game: Game::EldenRing,
        library: Library::Items,
        index: ITEMS.iter().position(|i| i.name == name).unwrap(),
        operation: Operation::Spawn,
        quantity: String::new(),
        upgrade: "3".into(),
        modifier: None,
        affinity: None,
    }
}

#[test]
fn tarnished_tool_loadouts_import_and_skip_unknown_items() {
    let mut presets = Presets::default();
    let message = presets
        .apply(Game::EldenRing, Edit::Import(Kind::Loadout, LOADOUT.into()))
        .unwrap();
    assert!(
        message.starts_with("Imported 1 loadout; skipped 1 unknown entry"),
        "{message}"
    );
    let labels = presets.labels(Kind::Loadout, "RL1 start").unwrap();
    assert_eq!(labels[0], "Uchigatana +5 · Keen · Unsheathe");
    assert_eq!(labels[1], "Golden Rune [1] ×max");
    let request = presets.loadouts[0].items[0].request().unwrap();
    assert_eq!((request.upgrade, request.aow.name), (5, "Unsheathe"));
    // Nothing comes twice, but another one of that name does.
    let mut again = |text: String| {
        let message = presets.apply(Game::EldenRing, Edit::Import(Kind::Loadout, text));
        message.unwrap()
    };
    let message = again(LOADOUT.into());
    assert!(
        message.starts_with("Every loadout is here already"),
        "{message}"
    );
    let other = LOADOUT.replace("\"Upgrade\":5", "\"Upgrade\":6");
    again(other.clone());
    again(other);
    assert_eq!(presets.names(Kind::Loadout), ["RL1 start", "RL1 start (2)"]);
}

#[test]
fn export_round_trips_with_tarnished_tool_names() {
    let mut presets = Presets::default();
    presets
        .apply(Game::EldenRing, Edit::Import(Kind::Loadout, LOADOUT.into()))
        .unwrap();
    let json = presets.export(Kind::Loadout).unwrap();
    assert!(json.contains("\"ItemName\": \"Uchigatana\""), "{json}");
    let mut again = Presets::default();
    again
        .apply(Game::EldenRing, Edit::Import(Kind::Loadout, json))
        .unwrap();
    assert_eq!(again.loadouts, presets.loadouts);
    // And the TOML file keeps it too.
    let toml = toml::to_string_pretty(&presets).unwrap();
    assert_eq!(toml::from_str::<Presets>(&toml).unwrap(), presets);
}

#[test]
fn grace_presets_match_flags_not_names() {
    let grace = &GRACES[3];
    let json = format!(
        r#"{{"Name":" Route ","Graces":[{{"IsDlc":false,"Name":"old name","FlagId":{},"MainArea":"?"}},{{"FlagId":1}}]}}"#,
        grace.flag_id
    );
    let mut presets = Presets::default();
    let message = presets
        .apply(Game::EldenRing, Edit::Import(Kind::Graces, json))
        .unwrap();
    assert!(message.contains("skipped 1 unknown entry"), "{message}");
    assert_eq!(presets.graces[0].name, "Route");
    assert_eq!(presets.graces[0].graces, [Site::from(grace)]);
    let duplicate = presets.apply(Game::EldenRing, Edit::AddGrace("Route".into(), 3));
    assert!(duplicate.is_err());
    presets
        .apply(Game::EldenRing, Edit::AddGrace("Route".into(), 4))
        .unwrap();
    presets
        .apply(
            Game::EldenRing,
            Edit::Remove(Kind::Graces, "Route".into(), 0),
        )
        .unwrap();
    assert_eq!(presets.graces[0].graces, [Site::from(&GRACES[4])]);
}

#[test]
fn edits_validate_names_and_items() {
    let mut presets = Presets::default();
    assert!(
        presets
            .apply(Game::EldenRing, Edit::Create(Kind::Loadout, "  ".into()))
            .is_err()
    );
    presets
        .apply(Game::EldenRing, Edit::Create(Kind::Loadout, "Kit".into()))
        .unwrap();
    assert!(
        presets
            .apply(Game::EldenRing, Edit::Create(Kind::Loadout, "Kit".into()))
            .is_err()
    );
    let message = presets
        .apply(
            Game::EldenRing,
            Edit::AddItem("Kit".into(), Box::new(action("Uchigatana"))),
        )
        .unwrap();
    assert_eq!(message, "Added Uchigatana +3 to Kit");
    let mut too_high = action("Uchigatana");
    too_high.upgrade = "40".into();
    assert!(
        presets
            .apply(
                Game::EldenRing,
                Edit::AddItem("Kit".into(), Box::new(too_high))
            )
            .is_err()
    );
    // A loadout file is not a grace preset file.
    assert!(
        presets
            .apply(Game::EldenRing, Edit::Import(Kind::Graces, LOADOUT.into()))
            .is_err()
    );
    presets
        .apply(Game::EldenRing, Edit::Delete(Kind::Loadout, "Kit".into()))
        .unwrap();
    assert!(presets.names(Kind::Loadout).is_empty());
}

/// An item selected in the Items browser with these options.
fn souls(game: Game, name: &str, quantity: &str, upgrade: &str, infusion: Option<&str>) -> Action {
    let index = items::find(game, name, None).unwrap();
    let options = items::options(game, Library::Items, index, None);
    Action {
        game,
        library: Library::Items,
        index,
        operation: Operation::Spawn,
        quantity: quantity.into(),
        upgrade: upgrade.into(),
        modifier: infusion.map(|infusion| {
            (options.modifiers.iter())
                .position(|choice| choice.label == infusion)
                .unwrap()
        }),
        affinity: None,
    }
}

#[test]
fn every_souls_game_keeps_what_was_selected() {
    for (game, weapon, infusion, stacked, most) in [
        (Game::DarkSouls1, "Uchigatana", "Lightning", "Humanity", 99),
        (
            Game::DarkSouls2,
            "Uchigatana",
            "Lightning",
            "Human Effigy",
            99,
        ),
        (Game::DarkSouls3, "Uchigatana", "Sharp", "Ember", 99),
    ] {
        let mut presets = Presets::default();
        let mut apply = |edit| presets.apply(game, edit);
        apply(Edit::Create(Kind::Loadout, "Kit".into())).unwrap();
        let added = |action| Edit::AddItem("Kit".into(), Box::new(action));
        let sword = souls(game, weapon, "7", "5", Some(infusion));
        assert_eq!(
            apply(added(sword.clone())).unwrap(),
            format!("Added {weapon} +5 · {infusion} to Kit"),
            "{game}"
        );
        let many = souls(game, stacked, &most.to_string(), "", None);
        apply(added(many)).unwrap();
        assert!(apply(added(souls(game, stacked, "0", "", None))).is_ok());
        assert!(apply(added(souls(game, stacked, "5000", "", None))).is_err());
        assert!(apply(added(souls(game, weapon, "", "16", None))).is_err());
        assert!(
            apply(added(souls(Game::EldenRing, "Uchigatana", "", "", None))).is_err(),
            "{game} took an item of Elden Ring"
        );

        let labels = presets.labels(Kind::Loadout, "Kit").unwrap();
        assert_eq!(labels[1], format!("{stacked} ×{most}"));
        assert_eq!(labels[2], format!("{stacked} ×max"));
        // What is spawned is what was selected.
        let again = presets.loadouts[0].items[0].action(game).unwrap();
        assert_eq!(
            (again.index, &*again.upgrade, again.modifier),
            (sword.index, "5", sword.modifier)
        );
        // Through its own export and file too.
        let mut copy = Presets::default();
        copy.apply(
            game,
            Edit::Import(Kind::Loadout, presets.export(Kind::Loadout).unwrap()),
        )
        .unwrap();
        assert_eq!(copy, presets);
        let toml = toml::to_string_pretty(&presets).unwrap();
        assert_eq!(toml::from_str::<Presets>(&toml).unwrap(), presets);
    }
}

#[test]
fn every_item_of_every_game_is_found_again() {
    for (game, _) in FILES {
        for index in 0..items::count(game, Library::Items) {
            let selected = Action {
                game,
                library: Library::Items,
                index,
                operation: Operation::Spawn,
                quantity: String::new(),
                upgrade: String::new(),
                modifier: None,
                affinity: None,
            };
            let entry = Item::from_action(&selected).unwrap();
            let found = items::find(game, &entry.item_name, entry.item_id).unwrap();
            assert_eq!(
                items::identity(game, found),
                items::identity(game, index),
                "{game}: {}",
                entry.item_name
            );
        }
    }
}

#[test]
fn silkysouls_loadouts_import() {
    let csv = "LOADOUT,SL1\r\nITEM,Club,Raw,10,1\r\nITEM,Ember,Normal,0,20\r\n\
               ITEM,No such thing,Normal,0,1\r\nEND\r\nLOADOUT,Empty\r\nEND\r\n";
    let mut presets = Presets::default();
    let message = presets
        .apply(Game::DarkSouls3, Edit::Import(Kind::Loadout, csv.into()))
        .unwrap();
    assert_eq!(
        message,
        "Imported 2 loadouts; skipped 1 unknown entry (Unknown item: No such thing)"
    );
    assert_eq!(
        presets.labels(Kind::Loadout, "SL1").unwrap(),
        ["Club +10 · Raw", "Ember ×20"]
    );

    let csv = "LOADOUT,Souls\nITEM,Soul of Nadalia, Bride of Ash,Normal,0,1\nEND";
    presets
        .apply(Game::DarkSouls2, Edit::Import(Kind::Loadout, csv.into()))
        .unwrap();
    assert_eq!(
        presets.labels(Kind::Loadout, "Souls").unwrap(),
        ["Soul of Nadalia, Bride of Ash"]
    );
}

#[test]
fn bonfires_make_a_preset() {
    use veyveytool_games::darksouls3::resources::bonfires::BONFIRES as DS3_BONFIRES;
    for (game, name, site) in [
        (Game::DarkSouls2, "Cardinal Tower", Site::from(&BONFIRES[3])),
        (
            Game::DarkSouls3,
            DS3_BONFIRES[3].name,
            Site::from(&DS3_BONFIRES[3]),
        ),
    ] {
        let mut presets = Presets::default();
        let mut apply = |edit| presets.apply(game, edit);
        apply(Edit::Create(Kind::Graces, "Route".into())).unwrap();
        let message = apply(Edit::AddGrace("Route".into(), 3)).unwrap();
        assert_eq!(message, format!("Added {name} to Route"));
        assert!(apply(Edit::AddGrace("Route".into(), 3)).is_err());
        assert_eq!(presets.graces[0].graces, [site]);
        let kind = Kind::Graces;
        assert!(Shelf { game, kind }.exists());
    }
    let shelf = |game, kind| Shelf { game, kind };
    assert!(!shelf(Game::DarkSouls1, Kind::Graces).exists());
    assert!(!shelf(Game::Bloodborne, Kind::Loadout).exists());
}

#[test]
fn ertool_builds_import() {
    let text = "Bleed|Uchigatana|Blood|Unsheathe|10|1;Dagger|Keen|Default|3|1;\
        Arrow|Normal|Default|0|200;Lone Wolf Ashes +4|Normal|Default|0|1;\
        Ash of War: Glintstone Pebble|Normal|Default|0|1;Glintstone Pebble|Normal|Default|0|1;\
        Beast Claw|Normal|Default|25|1;Beast Claw|Normal|Default|0|1;\
        Moonveil|Keen|Default|0|1;Nothing|Normal|Default|0|1\r\n\r\nEmpty|\r\n";
    let mut presets = Presets::default();
    let shelf = |kind| Shelf {
        game: Game::EldenRing,
        kind,
    };
    let merged = presets.merge(shelf(Kind::Loadout), text).unwrap();
    assert_eq!(merged.added, [("Bleed".into(), 8), ("Empty".into(), 0)]);
    let skipped = ["Moonveil can't be Keen", "Unknown item: Nothing"];
    assert_eq!(merged.skipped, skipped);
    let labels = presets.labels(Kind::Loadout, "Bleed").unwrap();
    let expected = [
        "Uchigatana +10 · Blood · Unsheathe",
        "Dagger +3 · Keen",
        "Arrows ×99",
        "Lone Wolf Ashes +4",
        "Glintstone Pebble",
        "Glintstone Pebble",
        "Beast Claw +25",
        "Beast Claw",
    ];
    assert_eq!(labels, expected);
    // The Ash of War, then the sorcery.
    let ids = [4, 5].map(|at| {
        let request = presets.loadouts[0].items[at].request().unwrap();
        request.item.id >= 0x8000_0000
    });
    assert_eq!(ids, [true, false]);
    assert_eq!(presets.merge(shelf(Kind::Loadout), text).unwrap().same, 2);

    let text = format!("Boss: runs:{},{},1\n", GRACES[2].flag_id, GRACES[2].flag_id);
    let merged = presets.merge(shelf(Kind::Graces), &text).unwrap();
    assert_eq!(merged.added, [("Boss: runs".into(), 1)]);
    assert_eq!(merged.skipped, ["Unknown grace flag 1"]);
    // None of its entries is known, so nothing is left of it.
    let merged = presets.merge(shelf(Kind::Graces), "Other:2,3").unwrap();
    assert!(merged.added.is_empty() && merged.skipped.len() == 2);
}

#[test]
fn ertools_other_names_are_items() {
    for (name, id) in ertool::NAMES {
        let item = ITEMS.iter().find(|item| item.id == *id);
        assert!(item.is_some_and(|item| item.name != *name), "{name}");
    }
}

fn position(block: u32) -> Position {
    Position {
        block,
        at: [1.5, -2., 3.],
        angle: 0.5,
    }
}

#[test]
fn positions_are_kept_by_name() {
    let game = Game::EldenRing;
    let mut presets = Presets::default();
    let mut keep =
        |name: &str| presets.apply(game, Edit::AddPosition(name.into(), position(0x0a00_0000)));
    assert_eq!(keep(" Margit ").unwrap(), "Saved Margit");
    assert_eq!(keep("Margit").unwrap(), "Saved Margit (2)");
    assert!(keep(" ").is_err());
    assert_eq!(presets.positions[0].main_area, "Stormveil Castle");
    // The file, and an export that comes back.
    let toml = toml::to_string_pretty(&presets).unwrap();
    assert_eq!(toml::from_str::<Presets>(&toml).unwrap(), presets);
    let kind = Kind::Positions;
    let json = presets.export(kind).unwrap();
    assert!(json.contains("\"BlockId\": 167772160"), "{json}");
    presets
        .apply(game, Edit::Delete(kind, "Margit (2)".into()))
        .unwrap();
    let mut copy = Presets::default();
    let merged = copy.merge(Shelf { game, kind }, &json).unwrap();
    assert_eq!((merged.added.len(), merged.same), (1, 1));
    assert_eq!(copy, presets);
}

#[test]
fn custom_warps_of_every_tool_import() {
    let kind = Kind::Positions;
    let names = |game, text: &str| {
        let mut presets = Presets::default();
        let merged = presets.merge(Shelf { game, kind }, text).unwrap();
        let places: Vec<_> = (presets.positions.iter())
            .map(|place| format!("{}: {}", place.main_area, place.name))
            .collect();
        (places, merged.skipped, presets.positions)
    };
    let tarnished = r#"{"My bosses": [{"IsDlc": false, "MainArea": "My bosses", "Name": "Fog",
        "Position": {"BlockId": 167772160, "Coords": {"X": 1.5, "Y": -2, "Z": 3}, "Angle": 0.5}}]}"#;
    let (places, _, kept) = names(Game::EldenRing, tarnished);
    assert_eq!(places, ["My bosses: Fog"]);
    assert_eq!(kept[0].position, position(0x0a00_0000).into());

    let silky3 = r#"{"A": [
        {"DlcRequirement": 0, "MainArea": "A", "Name": "Fog", "BonfireId": 4001951, "Position":
         {"BlockId": 671088640, "CeremonyId": -1, "Coords": {"X": 1, "Y": 2, "Z": 3}, "Angle": 0}},
        {"DlcRequirement": 0, "MainArea": "A", "Name": "Champion", "BonfireId": 4001953, "Position":
         {"BlockId": 671088640, "CeremonyId": 40000010, "Coords": {"X": 1, "Y": 2, "Z": 3}, "Angle": 0}}]}"#;
    let (places, skipped, _) = names(Game::DarkSouls3, silky3);
    assert_eq!(places, ["A: Fog"]);
    assert_eq!(skipped, ["Champion is in the Untended Graves"]);

    let place = Place::new(Game::DarkSouls3, "Fog".into(), position(0x2800_0000));
    assert_eq!(place.main_area, "Cemetery of Ash");

    let silky2 = r#"[{"kind": "Direct", "area": "Majula", "name": "Pit", "mapId": 168034304,
        "pos": [1, 2, 3, 1], "quat": [0, 0.70710677, 0, 0.70710677]},
        {"kind": "Bonfire", "area": "Majula", "name": "Bonfire", "bonfireId": 4650}]"#;
    let (places, skipped, kept) = names(Game::DarkSouls2, silky2);
    assert_eq!(places, ["Majula: Pit"]);
    assert_eq!(skipped, ["Bonfire has no position: Position unavailable"]);
    let turned = kept[0].position().unwrap().angle;
    assert!((turned - std::f32::consts::FRAC_PI_2).abs() < 1e-5);

    let ertool = "1.5,-2,3,0.5,167772160,Fog, left\r\nnonsense\r\n";
    let (places, _, kept) = names(Game::EldenRing, ertool);
    assert_eq!(places, ["Stormveil Castle: Fog, left"]);
    assert_eq!(kept[0].position, position(0x0a00_0000).into());

    let mut presets = Presets::default();
    let mut read = |game, text| presets.merge(Shelf { game, kind }, text);
    assert!(read(Game::EldenRing, "nonsense").is_err());
    assert!(read(Game::DarkSouls3, ertool).is_err());
    assert!(read(Game::EldenRing, LOADOUT).is_err());
}
