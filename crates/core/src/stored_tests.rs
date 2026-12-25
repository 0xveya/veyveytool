//! The app's stores read back from `data.sqlite` exactly what earlier
//! versions wrote to TOML, and round-trip through saves.
use crate::{
    custom::{Slot, Workspaces},
    domain::Section,
    maps::{AnnotationTarget, GameEdition, PlaceRef, ProgressState, instances::Instances},
    presets::Presets,
    workspace::{Context, ControlPane, Feature, Pane, SavedLayouts},
};
use veyveytool_games::Game;
use veyveytool_storage::{LAYOUT_PRESETS, MAP_INSTANCES, Storage, WORKSPACES};

fn json(value: &impl serde::Serialize) -> serde_json::Value {
    serde_json::to_value(value).unwrap()
}

#[test]
fn legacy_toml_stores_import_and_round_trip() {
    let elden = Context {
        game: Game::EldenRing,
        section: Section::Player,
    };
    let travel = Context {
        game: Game::DarkSouls1,
        section: Section::Travel,
    };
    let mut workspaces = Workspaces::default();
    let id = workspaces.create(Some("elden-ring".into()));
    workspaces.add(id, Slot::pane(elden, Pane::Control(ControlPane::Stats)));
    workspaces.add(id, Slot::Notes);
    let gone = workspaces.create(None);
    workspaces.remove(gone);
    workspaces.get_mut(id).unwrap().canvas.set_zoom(1.5);

    let mut presets = Presets::default();
    let layout = Feature::new(elden).default_layout();
    presets
        .store(
            elden,
            "Wide / tall",
            (layout, crate::arrangement::Arrangement::default()),
        )
        .unwrap();

    let mut layouts = SavedLayouts::default();
    for context in [elden, travel] {
        let mut feature = Feature::new(context);
        feature.layout = Some(feature.default_layout());
        feature.save_layout(&mut layouts);
    }

    let mut instances = Instances::default();
    let place = AnnotationTarget::Place {
        place: PlaceRef {
            pack_id: "native:ds1".into(),
            place_id: "boss-asylum-demon".into(),
        },
    };
    instances
        .active_mut(GameEdition::DarkSoulsRemastered)
        .edit(&place, |n| {
            n.manual = Some(ProgressState::Dead);
            n.note = "[[Taurus Demon]] next".into();
        });

    // What earlier versions wrote.
    let config = tempfile::tempdir().unwrap();
    let write = |file: &str, text: String| std::fs::write(config.path().join(file), text).unwrap();
    write("workspaces.toml", toml::to_string(&workspaces).unwrap());
    write("layout-presets.toml", toml::to_string(&presets).unwrap());
    let browser =
        toml::to_string(&serde_json::json!({ "entries": json(&layouts)["browser"]["entries"] }));
    write("browser-layouts.toml", browser.unwrap());
    let control =
        toml::to_string(&serde_json::json!({ "entries": json(&layouts)["control"]["entries"] }));
    write("pane-layouts.toml", control.unwrap());
    write("map-instances.toml", toml::to_string(&instances).unwrap());

    let data = tempfile::tempdir().unwrap();
    let storage = Storage::open(data.path(), Some(config.path())).unwrap();
    assert!(storage.warnings().is_empty(), "{:?}", storage.warnings());
    let loaded: Workspaces = storage.load_list(&WORKSPACES).unwrap();
    assert_eq!(json(&loaded), json(&workspaces));
    let loaded: Presets = storage.load_list(&LAYOUT_PRESETS).unwrap();
    assert_eq!(json(&loaded), json(&presets));
    assert_eq!(
        json(&SavedLayouts::load_from(&storage).unwrap()),
        json(&layouts)
    );
    let loaded: Instances = storage.load_list(&MAP_INSTANCES).unwrap();
    assert_eq!(json(&loaded), json(&instances));
    // The id counter survives, so a deleted workspace's id is never reused.
    let mut loaded: Workspaces = storage.load_list(&WORKSPACES).unwrap();
    assert!(loaded.create(None) > gone);

    // Saves round-trip too.
    workspaces.get_mut(id).unwrap().name = "Margit".into();
    storage.save_list(&WORKSPACES, &workspaces).unwrap();
    instances.remove(instances.entries[0].id);
    storage.save_list(&MAP_INSTANCES, &instances).unwrap();
    layouts.save_to(&storage).unwrap();
    drop(storage);
    let storage = Storage::open(data.path(), Some(config.path())).unwrap();
    let loaded: Workspaces = storage.load_list(&WORKSPACES).unwrap();
    assert_eq!(loaded.get(id).unwrap().name, "Margit");
    let loaded: Instances = storage.load_list(&MAP_INSTANCES).unwrap();
    assert!(loaded.entries.is_empty());
    assert_eq!(
        json(&SavedLayouts::load_from(&storage).unwrap()),
        json(&layouts)
    );
}

/// Pages whose panes aren't the usual controls keep their arrangement too.
#[test]
fn rearranged_pages_come_back_after_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let storage = Storage::open(data.path(), None).unwrap();
    for section in [
        Section::Player,
        Section::Travel,
        Section::Map,
        Section::Camera,
        Section::Inspector,
        Section::Fights,
    ] {
        let context = Context {
            game: Game::EldenRing,
            section,
        };
        let mut feature = Feature::new(context);
        let panes = feature.default_layout().values();
        assert!(feature.move_pane(panes[0], panes[1], true, false));
        let arranged = json(&feature.layout);
        assert_ne!(arranged, json(&feature.default_layout()));

        let mut layouts = SavedLayouts::load_from(&storage).unwrap();
        feature.save_layout(&mut layouts);
        layouts.save_to(&storage).unwrap();

        let mut restarted = Feature::new(context);
        restarted.load_layout(&SavedLayouts::load_from(&storage).unwrap(), &[]);
        assert_eq!(json(&restarted.layout), arranged, "{section:?}");
    }
}
