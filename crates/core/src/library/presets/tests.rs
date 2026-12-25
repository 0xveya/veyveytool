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
    // A second import keeps both copies apart.
    presets
        .apply(Game::EldenRing, Edit::Import(Kind::Loadout, LOADOUT.into()))
        .unwrap();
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
