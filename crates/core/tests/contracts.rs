mod common;

use veyveytool_core::{
    game::{GAMES, Game},
    layout::{Layout, Saved},
    library::{self, Library},
    service,
};

#[test]
fn real_catalogs_are_available_without_a_window() {
    for game in GAMES {
        assert!(!library::entries(game, Library::Checkpoints).is_empty());
        assert!(!library::entries(game, Library::Bosses).is_empty());
        if game != Game::Bloodborne {
            let items = library::entries(game, Library::Items);
            assert!(!items.is_empty());
            assert!(library::options(game, Library::Items, 0, None).is_ok());
            assert!(library::options(game, Library::Items, items.len(), None).is_err());
        }
    }
}

#[test]
fn layout_moves_preserve_panes_and_round_trip() {
    let mut layout = Layout::Pane { value: 1u8 };
    assert!(layout.split(1, 2, false, false));
    assert!(layout.split(2, 3, true, true));
    let mut moved = layout.without(2).unwrap();
    assert!(moved.split(1, 2, true, true));
    let mut saved = Saved::default();
    saved.set("test".into(), moved);
    let decoded: Saved<u8> = toml::from_str(&toml::to_string(&saved).unwrap()).unwrap();
    assert_eq!(
        decoded.find("test", &[1, 2, 3]).unwrap().values(),
        vec![2, 1, 3]
    );
    assert!(decoded.find("test", &[1, 2]).is_none());
}

#[test]
fn worker_rejects_game_actions_without_attachment() {
    common::use_own_data();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (client, mut updates) = service::start(Game::EldenRing).unwrap();
        client
            .send(service::Request::Control {
                section: veyveytool_core::domain::Section::Player,
                index: 0,
                input: String::new(),
                clear: false,
            })
            .unwrap();
        loop {
            updates.changed().await.unwrap();
            let snapshot = updates.borrow_and_update().clone();
            if snapshot.revision > 0 {
                assert_eq!(snapshot.status, "Attach to a game first");
                assert!(snapshot.connection.is_none());
                break;
            }
        }
        let routing = tokio::task::spawn_blocking(|| {
            veyveytool_core::ipc::forward(veyveytool_core::ipc::Command {
                game: "elden-ring".into(),
                pid: Some(1234),
                name: "no-death".into(),
                value: Some("on".into()),
            })
        })
        .await
        .unwrap();
        assert!(
            routing
                .unwrap_err()
                .to_string()
                .contains("No matching attached resident")
        );
        assert!(service::start(Game::EldenRing).is_err());
        drop(client);
        drop(updates);
        let restarted = service::start(Game::EldenRing).unwrap();
        drop(restarted);
    });
}

#[test]
fn navigation_preserves_feature_drafts_and_library_selection() {
    use veyveytool_core::{
        domain::{Section, Tab},
        workspace::{Context, Location, Workspace},
    };
    let player = Context {
        game: Game::EldenRing,
        section: Section::Player,
    };
    let travel = Context {
        section: Section::Travel,
        ..player
    };
    let mut workspace = Workspace::new(Tab::Practice, player.game, player.section);
    workspace.feature_mut().focused_field = Some(16);
    workspace.feature_mut().inputs[16] = "777".into();
    workspace.open(Location {
        tab: Tab::Practice,
        context: travel,
    });
    workspace.feature_mut().set_library(Library::Bosses);
    // The first result is selected until another is.
    assert_eq!(workspace.feature().selected, Some(0));
    workspace.feature_mut().filter = "no such boss".into();
    workspace.feature_mut().refilter();
    assert_eq!(workspace.feature().selected, None);
    workspace.feature_mut().filter.clear();
    workspace.feature_mut().refilter();
    workspace.feature_mut().select(Some(2));
    assert!(workspace.step(true));
    assert_eq!(workspace.feature().inputs[16], "777");
    assert_eq!(workspace.feature().focused_field, Some(16));
    assert!(workspace.history[0].label().contains(
        &veyveytool_core::catalog::controls(player.game, player.section)[16].to_string()
    ));
    let filter = veyveytool_core::search::label_filter;
    assert!(filter("elden hlth")("Health · Elden Ring"));
    assert!(filter("hp")("Health · Elden Ring"));
    assert!(!filter("health")("Travel · Elden Ring"));
    assert!(workspace.step(false));
    assert_eq!(workspace.feature().selected, Some(2));
    assert_eq!(workspace.feature().library, Library::Bosses);
    workspace.feature_mut().reveal(Library::Bosses, 2);
    assert!(workspace.feature().matched.contains(&2));
    assert_eq!(workspace.feature().selected, Some(2));
    assert_eq!(
        workspace.feature().filter,
        workspace.feature().entries[2].name
    );
}

#[test]
fn palette_scopes_and_health_alias_use_real_catalogs() {
    use veyveytool_core::search::{Destination, Index};
    let index = Index::new(Game::EldenRing);
    let health = index.search("hp");
    assert!(!health.is_empty());
    assert!(matches!(
        index.entries[health[0]].destination,
        Destination::Control(..)
    ));
    let games = index.search("@ dark souls");
    assert_eq!(games.len(), 3);
    assert!(
        games
            .iter()
            .all(|i| matches!(index.entries[*i].destination, Destination::Game(_)))
    );
    let bosses = index.search("# malenia");
    assert!(!bosses.is_empty());
    assert!(
        bosses
            .iter()
            .all(|i| matches!(index.entries[*i].destination, Destination::Resource(..)))
    );
}

#[test]
fn detached_panes_and_old_window_records_remain_portable() {
    use veyveytool_core::{
        domain::Section,
        workspace::{BrowserPane, Context, Feature, Pane, WindowConfig},
    };
    let mut feature = Feature::new(Context {
        game: Game::EldenRing,
        section: Section::Travel,
    });
    let detail = Pane::Browser(BrowserPane::Detail);
    let before = feature.layout.clone();
    assert!(feature.detach(detail));
    assert!(!feature.detach(detail));
    feature.dock(detail);
    feature.dock(detail);
    // List, details and the Elden Ring presets pane, each where it was.
    assert_eq!(feature.layout, before);
    let config:WindowConfig=toml::from_str("[[windows]]\ngame='elden-ring'\nsection='travel'\nwidth=480.0\nheight=420.0\n[windows.pane]\nBrowser='Detail'\n").unwrap();
    assert_eq!(config.windows[0].context(), Some(feature.context));
    assert_eq!(config.windows[0].size(), [480., 420.]);
}

#[test]
fn ds1_exposes_supported_commands_and_portable_routes() {
    common::use_own_data();
    use veyveytool_core::{
        catalog,
        domain::Section,
        game, route,
        search::{Destination, Index},
        utility,
    };
    let game = Game::DarkSouls1;
    let controls: Vec<_> = Section::ALL
        .into_iter()
        .flat_map(|section| catalog::controls(game, section))
        .map(ToString::to_string)
        .collect();
    let menus = utility::Utility::new(game);
    for entry in game::commands(game).entries() {
        let label = entry.command.to_string();
        assert!(
            controls.contains(&label)
                || utility::DS1_MENUS
                    .iter()
                    .any(|(_, command)| command.to_string() == label)
                || menus
                    .groups
                    .iter()
                    .any(|group| group.choices.iter().any(|choice| choice.1 == label)),
            "Missing {}",
            entry.name
        );
    }
    assert_eq!(route::game_id(game), "dark-souls-1");
    assert_eq!(utility::DS1_MENUS[5].0, "Weapon Upgrade");
    assert_eq!(Game::from(route::GameArg::DarkSouls1), game);
    assert!(!Section::AttachOptions.available(game));
    assert!(veyveytool_core::events::Events::new(game).is_some());
    let index = Index::new(game);
    assert!(
        index
            .entries
            .iter()
            .any(|entry| matches!(entry.destination, Destination::EventLog))
    );
    assert!(!index.search("# firelink").is_empty());
    assert!(!index.search("> copy save-position").is_empty());
    assert!(library::entry_count(game, Library::Bosses) >= 24);
    assert!(library::entry_count(game, Library::Checkpoints) >= 52);
    assert_eq!(
        library::entry_count(game, Library::Bosses)
            + library::entry_count(game, Library::Checkpoints),
        game::darksouls1::resources::WARP_LOCATIONS.len()
    );
}

#[test]
fn ds1_mass_spawn_preserves_nine_groups_and_source_quantities() {
    use veyveytool_core::game::darksouls1::resources::{ITEMS, ItemGroup};
    assert_eq!(
        library::entry_count(Game::DarkSouls1, Library::Categories),
        9
    );
    for (index, group) in ItemGroup::ALL.into_iter().enumerate() {
        let requests = library::ds1_category_requests(index).unwrap();
        let items: Vec<_> = ITEMS.iter().filter(|item| item.group == group).collect();
        assert_eq!(requests.len(), items.len());
        for (request, item) in requests.into_iter().zip(items) {
            assert_eq!(request.id, item.id);
            assert_eq!(
                request.quantity,
                if group == ItemGroup::Weapons {
                    1
                } else {
                    item.stack_size
                }
            );
        }
    }
}

#[test]
fn ds1_item_options_follow_catalog_limits() {
    let game = Game::DarkSouls1;
    let items = library::entries(game, Library::Items);
    let options = |name, modifier| {
        let index = items.iter().position(|item| item.name == name).unwrap();
        library::options(game, Library::Items, index, modifier).unwrap()
    };
    assert_eq!(items.len(), 684);
    let sword = options("Longsword", None);
    assert!(!sword.quantity);
    assert!(sword.upgrade);
    assert_eq!(sword.modifiers.len(), 10);
    assert!(sword.hint.unwrap().contains("+15"));
    assert!(options("Longsword", Some(2)).hint.unwrap().contains("+5"));
    let shield = options("Balder Shield", None);
    assert!(
        !shield
            .modifiers
            .iter()
            .any(|choice| choice.label == "Chaos")
    );
    let special = options("Black Knight Sword", None);
    assert!(special.upgrade);
    assert!(special.modifiers.is_empty());
    let goods = options("Humanity", None);
    assert!(goods.quantity);
    assert!(!goods.upgrade);
    assert!(goods.modifiers.is_empty());
}

#[test]
fn a_list_has_headings_that_fold() {
    use veyveytool_core::{
        domain::Section,
        workspace::{Context, Feature, ListRow},
    };
    common::use_own_data();
    for game in GAMES {
        let section = Section::Items;
        let mut items = Feature::new(Context { game, section });
        if !items.is_grouped() {
            continue;
        }
        let (all, first) = (items.found, items.selected.unwrap());
        assert_eq!(items.matched.len(), all, "{game}");
        assert_eq!(items.rows.len(), all + items.categories.len(), "{game}");
        let ListRow::Category { name, count, .. } = items.rows[0].clone() else {
            panic!("{game} starts without a heading");
        };
        // Everything under a heading belongs there.
        let mut under = "";
        for row in &items.rows {
            match row {
                ListRow::Category { name, .. } => under = name,
                ListRow::Entry(index) => assert_eq!(items.entries[*index].detail, under),
            }
        }
        items.fold(&name);
        assert_eq!((items.matched.len(), items.found), (all - count, all));
        assert_eq!(items.selected, Some(first));
        // A search finds what's folded.
        items.filter = items.entries[first].name.to_lowercase();
        items.refilter();
        assert!(
            !items.can_fold() && items.matched.contains(&first),
            "{game}"
        );
        items.filter.clear();
        items.fold_all(true);
        assert!(items.is_all_folded() && items.matched.is_empty());
        items.fold_all(false);
        assert_eq!(items.matched.len(), all);
        // One category alone needs no heading.
        items.category = Some(name);
        items.refilter();
        assert_eq!((items.rows.len(), items.found), (count, count));
    }
}
