use super::State;
use crate::library::Library;
use crate::maps::{GameEdition, tracking::WatchRequest};
use crate::service::{Request, Snapshot};
use crate::{domain::Section, ds1_practice, library};
use veyveytool_games::Game;
use veyveytool_games::eldenring::flask;

/// A worker that never attached to anything.
fn detached(game: Game) -> State {
    State {
        damage: None,
        layer: Default::default(),
        fights: Default::default(),
        camera: None,
        camera_unsaved: None,
        game,
        snapshot: Snapshot::default(),
        events: None,
        acts_error: None,
        hits: crate::hits::Watch::default(),
        keeper: Default::default(),
        ds1: ds1_practice::Runtime::new(Default::default()),
        ds1_destination: None,
        spawn_job: None,
        flask: None,
        map_watches: Vec::new(),
        map_last_poll: None,
        startup_spawn_modified: None,
        presets_modified: [None; 4],
        #[cfg(feature = "launch")]
        launch_modified: None,
        #[cfg(feature = "launch")]
        mods_modified: None,
        #[cfg(feature = "launch")]
        mods_look: None,
        #[cfg(feature = "launch")]
        active_launch: None,
    }
}

/// One that believes it is attached to process 7.
fn attached(game: Game) -> State {
    let mut state = detached(game);
    state.snapshot.connection = Some("test".into());
    state.snapshot.pid = Some(7);
    state
}

fn apply(state: &mut State, request: Request) -> Result<String, String> {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(state.apply(request))
        .map_err(|error| error.to_string())
}

fn refused(state: &mut State, request: Request, reason: &str) {
    assert_eq!(apply(state, request), Err(reason.to_owned()));
}

fn library_action(game: Game) -> library::Action {
    library::Action {
        game,
        library: Library::Items,
        index: 0,
        operation: library::Operation::Spawn,
        quantity: String::new(),
        upgrade: String::new(),
        modifier: None,
        affinity: None,
    }
}

fn watch(game: GameEdition, expected_pid: u32) -> Request {
    Request::WatchMap(WatchRequest {
        game,
        expected_pid,
        watches: Vec::new(),
    })
}

#[test]
fn requests_that_need_a_game_are_refused_without_one() {
    let mut state = detached(Game::EldenRing);
    let increment = Request::Increment {
        section: Section::Player,
        index: 0,
        amount: 1,
    };
    refused(&mut state, increment, "Attach to a game first");
    let control = Request::Control {
        section: Section::Player,
        index: 0,
        input: String::new(),
        clear: false,
    };
    refused(&mut state, control, "Attach to a game first");
    // Attach options work before attaching: this gets as far as the index.
    let option = Request::Control {
        section: Section::AttachOptions,
        index: usize::MAX,
        input: String::new(),
        clear: false,
    };
    refused(&mut state, option, "Choose a control");
    refused(
        &mut state,
        Request::Library(library_action(Game::EldenRing)),
        "Attach to the selected game first",
    );
    refused(
        &mut state,
        Request::ErFlask(flask::Action::Allot),
        "Attach to Elden Ring first",
    );
    refused(
        &mut state,
        Request::Covenant(0),
        "Attach to Dark Souls II first",
    );
    refused(
        &mut state,
        Request::RepeatAct(Some(3)),
        "Attach to a game first",
    );
    refused(
        &mut state,
        Request::ForcePhase("Phase 2"),
        "Attach to a game first",
    );
    refused(
        &mut state,
        watch(GameEdition::EldenRing, 7),
        "Attach to the requested game process before observing its map",
    );
}

#[test]
fn games_that_ended_are_no_longer_offered() {
    let mut state = detached(Game::EldenRing);
    assert!(!state.forget_closed());
    state.snapshot.processes.push(crate::connection::Process {
        pid: u32::MAX,
        game: Game::EldenRing,
        label: "Elden Ring".into(),
    });
    assert!(state.forget_closed());
    assert!(state.snapshot.processes.is_empty());
}

#[test]
fn an_attached_game_blocks_scanning_and_switching() {
    let mut state = attached(Game::DarkSouls3);
    refused(&mut state, Request::Scan, "Detach before scanning");
    refused(
        &mut state,
        Request::Game(Game::EldenRing),
        "Detach before switching games",
    );
    refused(&mut state, Request::Attach(8), "Already attached to a game");
    assert_eq!(state.game, Game::DarkSouls3);
    assert_eq!(state.snapshot.pid, Some(7));
}

#[test]
fn counting_is_asked_for_in_one_attached_game_only() {
    let mut state = detached(Game::DarkSouls3);
    apply(&mut state, Request::CountHits(true)).unwrap();
    assert!(!state.hits.wanted);

    let mut state = attached(Game::DarkSouls3);
    apply(&mut state, Request::CountHits(true)).unwrap();
    assert!(state.hits.wanted);
    let before = state.snapshot.hits.attachment;
    apply(&mut state, Request::Detach).unwrap();
    assert!(!state.hits.wanted);
    assert_ne!(state.snapshot.hits.attachment, before, "the app asks again");
}

#[test]
fn detaching_says_what_is_left_in_the_game() {
    use crate::save_settings::{Character, Setting, Switches};

    /// It works now, but not once it's let go of.
    struct On(bool);
    impl Switches for On {
        fn is_on(&self, _: &str) -> Option<bool> {
            Some(self.0)
        }
        fn set(&mut self, _: &str, on: bool) -> anyhow::Result<()> {
            self.0 = on;
            Ok(())
        }
    }
    let mut state = attached(Game::DarkSouls3);
    state.snapshot.player_loaded = true;
    let wanted = [Setting::new("no-death", true)];
    state.keeper.want(Game::DarkSouls3, &wanted, false);
    let now = std::time::Instant::now();
    (state.keeper).poll(state.game, Character::Ready, now, &mut On(false));
    refused(
        &mut state,
        Request::Detach,
        "Detached, but not cleanly. Couldn't change No Death",
    );
    assert_eq!(state.snapshot.connection, None);
}

#[test]
fn requests_for_another_game_or_process_are_refused() {
    let mut state = attached(Game::DarkSouls3);
    refused(
        &mut state,
        Request::Library(library_action(Game::EldenRing)),
        "Attach to the selected game first",
    );
    refused(
        &mut state,
        Request::ErFlask(flask::Action::Allot),
        "Attach to Elden Ring first",
    );
    for request in [
        watch(GameEdition::EldenRing, 7),
        watch(GameEdition::DarkSouls3, 8),
    ] {
        refused(
            &mut state,
            request,
            "Attach to the requested game process before observing its map",
        );
    }
    refused(
        &mut state,
        Request::Ds1Practice(ds1_practice::Action::WarpSelected),
        "Select Dark Souls Remastered first",
    );
    refused(
        &mut state,
        Request::Event(crate::events::Action::Clear),
        "Event logging is unavailable for this game",
    );
}

#[test]
fn destinations_are_checked_and_remembered_for_dark_souls() {
    let select = |game, library, index| Request::SelectDestination {
        game,
        library,
        index,
    };
    let mut state = detached(Game::DarkSouls1);
    refused(
        &mut state,
        select(Game::EldenRing, Library::Bosses, 0),
        "Select travel for the current game",
    );
    refused(
        &mut state,
        select(Game::DarkSouls1, Library::Items, 0),
        "Select travel for the current game",
    );
    let count = library::entry_count(Game::DarkSouls1, Library::Bosses);
    refused(
        &mut state,
        select(Game::DarkSouls1, Library::Bosses, count),
        "Choose a destination",
    );
    assert!(state.ds1_destination.is_none());
    let message = apply(
        &mut state,
        select(Game::DarkSouls1, Library::Bosses, count - 1),
    )
    .unwrap();
    assert!(message.starts_with("Selected "), "{message}");
    assert_eq!(state.ds1_destination, Some((Library::Bosses, count - 1)));

    let mut other = detached(Game::EldenRing);
    apply(&mut other, select(Game::EldenRing, Library::Bosses, 0)).unwrap();
    assert!(other.ds1_destination.is_none());
}

#[test]
fn a_category_spawn_is_queued_once_and_can_be_cancelled() {
    let mut state = attached(Game::DarkSouls1);
    state.spawn_category(0).unwrap();
    let total = state.snapshot.spawn_progress.total;
    assert!(total > 0 && state.snapshot.spawn_progress.running);
    assert_eq!(state.spawn_job.as_ref().unwrap().requests.len(), total);
    let error = state.spawn_category(0).unwrap_err();
    assert_eq!(error.to_string(), "A category spawn is already running");
    apply(&mut state, Request::CancelSpawn).unwrap();
    assert!(state.spawn_job.is_none() && !state.snapshot.spawn_progress.running);
}
