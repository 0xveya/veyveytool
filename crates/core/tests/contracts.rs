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
    workspace.feature_mut().selected = Some(2);
    assert!(workspace.step(true));
    assert_eq!(workspace.feature().inputs[16], "777");
    assert_eq!(workspace.feature().focused_field, Some(16));
    assert!(workspace.history[0].label().contains(
        &veyveytool_core::catalog::controls(player.game, player.section)[16].to_string()
    ));
    assert!(veyveytool_core::search::fuzzy_matches(
        "Health · Elden Ring",
        "elden hlth"
    ));
    assert!(!veyveytool_core::search::fuzzy_matches(
        "Travel · Elden Ring",
        "health"
    ));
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
    assert_eq!(games.len(), 2);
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
    assert!(feature.detach(detail));
    assert!(!feature.detach(detail));
    feature.dock(detail);
    feature.dock(detail);
    assert_eq!(feature.layout.as_ref().unwrap().values().len(), 2);
    let config:WindowConfig=toml::from_str("[[windows]]\ngame='elden-ring'\nsection='travel'\nwidth=480.0\nheight=420.0\n[windows.pane]\nBrowser='Detail'\n").unwrap();
    assert_eq!(config.windows[0].context(), Some(feature.context));
    assert_eq!(config.windows[0].size(), [480., 420.]);
}
