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
    });
}
