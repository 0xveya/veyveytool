//! The organizer and tree on real folders, with bawa's library as the other
//! app looking at them.
use bawa_core::{Parent, Position, SaveLibrary};
use serde_json::Map;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, mpsc},
    time::Duration,
};
use veyveytool_saves::{
    Describe, Event, Loaded, Organizer, Request, RunOrder, View, Worker,
    filter::Filter,
    import, is_v0,
    keys::Command,
    meta::{self, Edit, FieldEdit, Link, Meta, Pair, Setting, Snapshot},
    quick::{self, Quick},
    tree::Tree,
};

struct Setup {
    dir: tempfile::TempDir,
    game_save: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let game_save = dir.path().join("game/DRAKS0005.sl2");
        fs::create_dir_all(game_save.parent().unwrap()).unwrap();
        fs::write(&game_save, "live").unwrap();
        Self { dir, game_save }
    }

    fn state(&self) -> PathBuf {
        self.dir.path().join("bawa")
    }

    fn organizer(&self) -> Organizer {
        let mut organizer = Organizer::open(&self.state()).unwrap();
        organizer.create_game("DSR", &self.game_save).unwrap();
        organizer
    }

    /// Puts files in a profile the way a file manager would.
    fn write(&self, folder: &str, files: &[&str]) {
        for file in files {
            let path = self.dir.path().join(folder).join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
    }
}

fn link() -> Link {
    Link {
        kind: "place".into(),
        game: "dark-souls-1".into(),
        id: "boss.quelaag".into(),
        name: "Quelaag".into(),
    }
}

fn names(view: &View) -> Vec<String> {
    (0..view.nodes.len())
        .map(|index| view.path(index))
        .collect()
}

#[test]
fn metadata_and_order_are_shared_with_bawa() {
    let setup = Setup::new();
    let mut ours = setup.organizer();
    let snapshot = Snapshot {
        at_ms: 5,
        game: "dark-souls-1".into(),
        place: Some("Quelaag's Domain".into()),
        ..Snapshot::default()
    };
    let mut metadata = Map::new();
    meta::set_snapshot(&mut metadata, &snapshot);
    meta::set_link(&mut metadata, &link(), true);
    let save = ours.import(None, metadata, true).unwrap();
    ours.rename(save, "before quelaag.sl2").unwrap();
    let folder = ours
        .create_folder(Parent::Profile(save.profile()), "bosses")
        .unwrap();
    ours.move_entries(vec![save], Position::First(Parent::Folder(folder)))
        .unwrap();

    let mut theirs = SaveLibrary::open(setup.state()).unwrap();
    theirs.read_active().unwrap();
    let game = theirs.game(theirs.active_game().unwrap()).unwrap();
    assert_eq!(game.save_file_path(), Some(&*setup.game_save));
    let profile = game.active_profile().unwrap();
    let entries = theirs.entries(profile).unwrap();
    let id = entries.entry_by_path("bosses/before quelaag.sl2").unwrap();
    assert_eq!(entries.active_save(), Some(id));
    let parsed = Meta::parse(entries.get(id).unwrap().metadata());
    assert_eq!(parsed.snapshot, Some(snapshot));
    assert_eq!(parsed.links, [link()]);

    // The other way: bawa renames, and another app adds metadata.
    theirs.rename_entry(id, "spider.sl2").unwrap();
    theirs
        .update_metadata(id, |map| {
            map.insert("other.app".into(), "hi".into());
        })
        .unwrap();
    // Without a watch, reading again is a new organizer.
    let ours = Organizer::open(&setup.state()).unwrap();
    let view = ours.view();
    assert_eq!(names(&view), ["bosses", "bosses/spider.sl2"]);
    let meta = view.nodes[1].meta.as_ref().unwrap();
    assert_eq!(meta.links, [link()]);
    assert_eq!(meta.other, [("other.app".into(), "hi".into())]);
    assert_eq!(view.linked.len(), 1);
    assert_eq!(view.linked[0].name, "Main / bosses/spider.sl2");
}

#[test]
fn loading_keeps_the_games_file_read_only_or_not() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), false).unwrap();
    let read_only = || setup.game_save.metadata().unwrap().permissions().readonly();
    let file = organizer.view().file(save).unwrap();

    for (locked, save_locked) in [(true, false), (false, true), (false, false)] {
        // DSR can't run with a read-only save, so this isn't set through it.
        let set = |path: &Path, on: bool| {
            let mut permissions = path.metadata().unwrap().permissions();
            permissions.set_readonly(on);
            fs::set_permissions(path, permissions).unwrap();
        };
        set(&file, false);
        fs::write(&file, format!("saved {locked} {save_locked}")).unwrap();
        set(&file, save_locked);
        set(&setup.game_save, locked);
        organizer.load(save, true).unwrap();
        assert_eq!(read_only(), locked);
        assert_eq!(
            fs::read_to_string(&setup.game_save).unwrap(),
            format!("saved {locked} {save_locked}")
        );
        set(&setup.game_save, false);
    }
    assert!(organizer.set_read_only(true).is_err());
}

#[test]
fn a_read_only_save_locks_the_games_file_until_another_is_loaded() {
    let setup = Setup::new();
    let elden_ring = setup.dir.path().join("game/ER0000.sl2");
    fs::write(&elden_ring, "live").unwrap();
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    organizer.create_game("Elden Ring", &elden_ring).unwrap();
    let locked = organizer.import(None, Map::new(), false).unwrap();
    let other = organizer.import(None, Map::new(), false).unwrap();
    let lock = |organizer: &mut Organizer, on| {
        (organizer.update_metadata(locked, |map| Edit::ReadOnly(on).apply(map))).unwrap();
    };
    let read_only = || elden_ring.metadata().unwrap().permissions().readonly();

    lock(&mut organizer, true);
    assert!(!read_only());
    organizer.load(locked, true).unwrap();
    assert!(read_only());
    organizer.load(locked, true).unwrap();
    assert!(read_only());
    organizer.load(other, true).unwrap();
    assert!(!read_only());

    // What the user locked stays locked.
    organizer.set_read_only(true).unwrap();
    organizer.load(other, true).unwrap();
    assert!(read_only());
    organizer.set_read_only(false).unwrap();

    organizer.load(locked, true).unwrap();
    organizer.undo_load().unwrap();
    assert!(!read_only());

    // DSR can't run with a read-only save.
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), false).unwrap();
    (organizer.update_metadata(save, |map| Edit::ReadOnly(true).apply(map))).unwrap();
    organizer.load(save, true).unwrap();
    assert!(!setup.game_save.metadata().unwrap().permissions().readonly());
}

#[test]
fn replacing_drops_what_was_known_about_the_old_contents() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let mut metadata = Map::new();
    meta::set_snapshot(&mut metadata, &Snapshot::default());
    meta::set_note(&mut metadata, "keep");
    let save = organizer.import(None, metadata, false).unwrap();
    organizer.replace(save, None).unwrap();
    let meta = organizer.view().node(save).unwrap().meta.clone().unwrap();
    assert_eq!((meta.snapshot.clone(), &*meta.note), (None, "keep"));
}

#[test]
fn another_organizers_saves_are_added_once() {
    let setup = Setup::new();
    setup.write(
        "sso",
        &["any%/a.sl2", "any%/zones/b.sl2", "any%/Z.sl2", "all/c.sl2"],
    );
    let mut source = import::folder(&setup.dir.path().join("sso"), &[])
        .unwrap()
        .remove(0);
    source.game = "Hollow Knight".into();
    source.save_file = Some(setup.game_save.clone());
    source.selected_profile = Some("any%".into());
    let run = |organizer: &mut Organizer, source: &import::Source| {
        let done = organizer
            .import_source(source, &AtomicBool::new(false), |_| {})
            .unwrap();
        (done.copied, done.there)
    };
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    assert_eq!(run(&mut organizer, &source), (4, 0));
    let view = organizer.view();
    assert_eq!(view.game_row().unwrap().name, "Hollow Knight");
    assert_eq!(view.profile_row().unwrap().name, "any%");
    assert_eq!(names(&view), ["zones", "zones/b.sl2", "a.sl2", "Z.sl2"]);

    assert_eq!(run(&mut organizer, &source), (0, 4));
    setup.write("sso", &["any%/new.sl2"]);
    source.read();
    assert_eq!(run(&mut organizer, &source), (1, 4));
    // The source is only ever read.
    assert_eq!(
        fs::read_to_string(setup.dir.path().join("sso/any%/a.sl2")).unwrap(),
        "any%/a.sl2"
    );
}

/// A library as bawa 0.1 wrote it.
fn write_v0(setup: &Setup) {
    let string = |text: &str| {
        let mut out = (text.len() as u64).to_le_bytes().to_vec();
        out.extend(text.as_bytes());
        out
    };
    let state = setup.state();
    fs::create_dir_all(state.join("DSR/main")).unwrap();
    for save in ["a.sl2", "b.sl2"] {
        fs::write(state.join("DSR/main").join(save), save).unwrap();
    }
    fs::write(state.join("active_game"), "DSR").unwrap();
    let mut game = vec![1];
    game.extend(string("main"));
    game.push(1);
    game.extend(string(setup.game_save.to_str().unwrap()));
    fs::write(state.join("DSR/.state"), game).unwrap();
    let mut profile = vec![1];
    profile.extend(string(state.join("DSR/main/a.sl2").to_str().unwrap()));
    profile.extend(2u64.to_le_bytes());
    for save in ["b.sl2", "a.sl2"] {
        profile.extend(string(save));
        profile.push(0);
    }
    fs::write(state.join("DSR/main/.state"), profile).unwrap();
}

#[test]
fn a_bawa_0_1_library_is_only_upgraded_when_asked() {
    let setup = Setup::new();
    write_v0(&setup);
    let before = fs::read(setup.state().join("DSR/main/.state")).unwrap();
    assert!(is_v0(&setup.state()));

    let (send, events) = mpsc::channel();
    let worker = Worker::spawn(setup.state(), move |event| {
        let _ = send.send(event);
    });
    let view = || loop {
        match events.recv_timeout(Duration::from_secs(10)).unwrap() {
            Event::View(view) => return view,
            Event::Error(error) => panic!("{error}"),
            _ => {}
        }
    };
    assert!(view().needs_upgrade);
    // Neither opening nor importing converts it.
    worker.send(Request::Open);
    assert!(view().needs_upgrade);
    worker.send(Request::Import {
        at: None,
        describe: Describe::default(),
        make_active: false,
    });
    assert!(view().needs_upgrade);
    assert_eq!(
        fs::read(setup.state().join("DSR/main/.state")).unwrap(),
        before
    );
    assert!(is_v0(&setup.state()));

    worker.send(Request::Upgrade);
    let view = view();
    assert_eq!(names(&view), ["b.sl2", "a.sl2"]);
    assert_eq!(view.active_save, Some(view.nodes[1].id));
    assert_eq!(
        fs::read(setup.state().join(".bawa-0.1-backup/DSR/main/.state")).unwrap(),
        before
    );
}

#[test]
fn changes_by_bawa_show_up_and_queued_work_finishes() {
    let setup = Setup::new();
    drop(setup.organizer());
    let (send, events) = mpsc::channel();
    let worker = Worker::spawn(setup.state(), move |event| {
        let _ = send.send(event);
    });
    // Only what happens after it's open counts as done by another app.
    let first = events.recv_timeout(Duration::from_secs(20)).unwrap();
    assert!(matches!(first, Event::View(_)));
    let mut theirs = SaveLibrary::open(setup.state()).unwrap();
    theirs.read_active().unwrap();
    let profile = theirs
        .game(theirs.active_game().unwrap())
        .unwrap()
        .active_profile()
        .unwrap();
    let save = theirs
        .import_save(Position::Last(Parent::Profile(profile)))
        .unwrap();
    theirs.load(save, true).unwrap();

    let (mut seen, mut loaded) = (None, false);
    while seen.is_none() || !loaded {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::View(view) if view.active_save.is_some() => seen = Some(view),
            Event::Message(message) => loaded = message.contains("DRAKS0005.sl2"),
            Event::Error(error) => panic!("{error}"),
            _ => {}
        }
    }
    let save = seen.unwrap().nodes[0].id;
    worker.send(Request::Note(save, "written on quit".into()));
    drop(worker);
    let view = Organizer::open(&setup.state()).unwrap().view();
    assert_eq!(view.nodes[0].meta.as_ref().unwrap().note, "written on quit");
}

#[test]
fn the_tree_moves_like_bawas() {
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write("bawa/DSR/Main", &["a/1", "a/in/2", "b", "c/3", "c/4", "d"]);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let view = organizer.view();
    assert_eq!(
        names(&view),
        ["a", "a/1", "a/in", "a/in/2", "b", "c", "c/3", "c/4", "d"]
    );
    let mut tree = Tree::default();
    tree.sync(&view);
    let at = |tree: &Tree| view.path(view.position(tree.selected.unwrap()).unwrap());
    let shown = |tree: &Tree| tree.rows.len();
    assert_eq!((at(&tree), shown(&tree)), ("a".into(), 4));
    for (command, expected, rows) in [
        (Command::OnUp, "d", 4),
        (Command::OnDown, "a", 4),
        (Command::OnRight, "a", 6),
        (Command::OnDown, "a/1", 6),
        (Command::DownDirectory, "a/in", 6),
        (Command::OnRight, "a/in", 7),
        (Command::OnDown, "a/in/2", 7),
        (Command::UpDirectory, "a/in", 7),
        (Command::DownDirectory, "c", 7),
        (Command::UpDirectory, "a", 7),
        (Command::SelectLast, "d", 7),
        (Command::OpenAllFolds, "d", 9),
        (Command::SelectFirst, "a", 9),
        (Command::OnDown, "a/1", 9),
        (Command::OnLeft, "a", 6),
        (Command::MarkEntry, "b", 6),
    ] {
        assert!(tree.navigate(&view, command));
        assert_eq!((&*at(&tree), shown(&tree)), (expected, rows), "{command:?}");
    }
    assert_eq!(tree.targets(&view), [view.nodes[0].id]);

    // Searching wraps, and only finds what's shown.
    let found = |pattern: &str, backward| {
        tree.search(&view, pattern, tree.selected, backward)
            .map(|id| view.path(view.position(id).unwrap()))
    };
    assert_eq!(found("a", false).as_deref(), Some("a"));
    assert_eq!(found("C", false), None);
    assert_eq!(found("c", true).as_deref(), Some("c"));
    assert_eq!(found("in", false), None);

    // The selection stays near when its entry is deleted.
    let gone = tree.selected.unwrap();
    organizer.delete(vec![gone]).unwrap();
    let view = organizer.view();
    tree.sync(&view);
    assert_eq!(view.node(tree.selected.unwrap()).unwrap().name, "a");
    // Moving wraps around the siblings.
    let (entry, to) = tree.shift(&view, true, None).unwrap();
    organizer.move_entries(vec![entry], to).unwrap();
    let view = organizer.view();
    let top: Vec<_> = (view.nodes.iter().filter(|node| node.depth == 0))
        .map(|node| &*node.name)
        .collect();
    assert_eq!(top, ["c", "d", "a"]);
}

#[test]
fn a_profile_starts_on_its_active_save() {
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write("bawa/DSR/Main", &["a/1", "b"]);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let save = organizer.view().nodes[1].id;
    organizer.mark(save).unwrap();
    let view = organizer.view();
    let mut tree = Tree::default();
    tree.sync(&view);
    assert_eq!(tree.selected, Some(save));
    assert_eq!(tree.rows.len(), 3);
    // Loading the next save goes through folders and wraps.
    let (next, name) = organizer.load_beside(1).unwrap();
    assert_eq!(name, "b");
    assert_ne!(next, save);
    assert_eq!(organizer.load_beside(1).unwrap().1, "1");
}

#[test]
fn hotkeys_work_on_the_game_they_name() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    setup.write("bawa/DSR/Main", &["1.sl2", "2.sl2"]);
    let other = setup.dir.path().join("game/DS30000.sl2");
    fs::write(&other, "other").unwrap();
    organizer.create_game("Practice", &other).unwrap();
    drop(organizer);

    let mut organizer = quick::open(&setup.state()).unwrap();
    // By veyveytool's id, found through the save file of a renamed game.
    quick::choose_game(&mut organizer, "dark-souls-3").unwrap();
    assert_eq!(organizer.view().game_row().unwrap().name, "Practice");
    quick::choose_game(&mut organizer, "dark-souls-1").unwrap();
    assert!(quick::choose_game(&mut organizer, "elden-ring").is_err());

    assert_eq!(
        Quick::Next.run(&mut organizer, None).unwrap().said,
        "Loaded 1.sl2"
    );
    assert_eq!(
        Quick::Next.run(&mut organizer, None).unwrap().said,
        "Loaded 2.sl2"
    );
    assert_eq!(
        Quick::Next.run(&mut organizer, None).unwrap().said,
        "Loaded 1.sl2"
    );
    assert_eq!(
        Quick::Previous.run(&mut organizer, None).unwrap().said,
        "Loaded 2.sl2"
    );
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "2.sl2");
    let imported = Quick::Import.run(&mut organizer, None).unwrap().said;
    assert!(imported.starts_with("Imported DRAKS0005"), "{imported}");
    assert_eq!(organizer.view().save_count(), 3);
    assert!(Quick::parse("eat").is_err());
    for (name, _) in Quick::ALL {
        Quick::parse(name).unwrap();
    }
}

#[test]
fn counts_repeat_a_command_up_to_the_end() {
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write("bawa/DSR/Main", &["a/1", "b", "c/2", "d", "e"]);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let view = organizer.view();
    let mut tree = Tree::default();
    tree.sync(&view);
    let at = |tree: &Tree| view.path(view.position(tree.selected.unwrap()).unwrap());
    // The rows are a, b, c, d, e.
    for (command, count, expected) in [
        (Command::OnDown, 3, "d"),
        (Command::OnDown, 50, "e"),
        (Command::OnUp, 2, "c"),
        (Command::OnUp, 9, "a"),
        (Command::SelectLast, 4, "d"),
        (Command::SelectFirst, 2, "b"),
        (Command::SelectLast, 99, "e"),
        (Command::UpDirectory, 9, "a"),
        (Command::DownDirectory, 9, "c"),
    ] {
        assert!(tree.navigate_by(&view, command, count));
        assert_eq!(at(&tree), expected, "{count} {command:?}");
    }
    assert!(!tree.navigate_by(&view, Command::Rename, 2));
    let names = |ids: Vec<_>| -> Vec<String> {
        (ids.iter())
            .map(|id| view.path(view.position(*id).unwrap()))
            .collect()
    };
    assert_eq!(names(tree.from_selected(2)), ["c", "d"]);
    assert_eq!(names(tree.from_selected(9)), ["c", "d", "e"]);

    tree.navigate(&view, Command::SelectFirst);
    tree.navigate_by(&view, Command::MarkEntry, 2);
    assert_eq!(at(&tree), "c");
    assert_eq!(names(tree.marked(&view)), ["a", "b"]);
    tree.navigate(&view, Command::SelectFirst);
    tree.navigate_by(&view, Command::MarkEntry, 9);
    assert!(tree.marked.is_empty());

    tree.navigate(&view, Command::SelectFirst);
    let (entry, to) = tree.shift(&view, false, Some(2)).unwrap();
    organizer.move_entries(vec![entry], to).unwrap();
    assert!(tree.shift(&view, true, Some(2)).is_none());
    let view = organizer.view();
    let top = view.nodes.iter().filter(|node| node.depth == 0);
    let top: Vec<_> = top.map(|node| node.name.as_str()).collect();
    assert_eq!(top, ["b", "c", "a", "d", "e"]);
}

#[test]
fn a_move_finds_a_free_name() {
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write(
        "bawa/DSR/Main",
        &[
            "a/s.sl2",
            "a/s (2).sl2",
            "s.sl2",
            "s (3).sl2",
            "S (2).sl2",
            "x",
        ],
    );
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let view = organizer.view();
    let id = |path: &str| {
        let at = (0..view.nodes.len()).find(|at| view.path(*at) == path);
        view.nodes[at.unwrap()].id
    };
    let to = Position::Last(Parent::Folder(id("a")));
    let moved = ["s.sl2", "S (2).sl2", "x"].map(id);
    organizer.move_entries(moved.to_vec(), to).unwrap();
    let view = organizer.view();
    let name = |id| view.node(id).unwrap().name.as_str();
    // `s (3).sl2` was next to them, so that name wasn't free either.
    assert_eq!(moved.map(name), ["s (4).sl2", "S (5).sl2", "x"]);
    let contents = fs::read_to_string(setup.state().join("DSR/Main/a/s (4).sl2"));
    assert_eq!(contents.unwrap(), "s.sl2");
    assert_eq!(view.save_count(), 6);
}

#[test]
fn dragged_entries_go_where_they_are_dropped() {
    use veyveytool_saves::tree::DropShown::{Into, Line};
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write("bawa/DSR/Main", &["a/1", "a/in/2", "b", "c/3", "d"]);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let view = organizer.view();
    let id = |path: &str| {
        let at = (0..view.nodes.len()).find(|at| view.path(*at) == path);
        view.nodes[at.unwrap()].id
    };
    let mut tree = Tree::default();
    tree.sync(&view);
    // The rows are a, b, c, d.
    let at = |tree: &Tree, dragged: &str, y, depth| {
        tree.drop_at(&view, &[id(dragged)], y, depth)
            .map(|at| (at.to, at.shown))
    };
    let line = |row, depth| Line { row, depth };
    let first = |folder| Position::First(Parent::Folder(id(folder)));
    let end = Position::Last(Parent::Profile(view.profile.unwrap()));
    for (y, expected) in [
        (-3., (Position::Before(id("a")), line(0, 0))),
        (0.5, (first("a"), Into(0))),
        (0.9, (Position::After(id("a")), line(1, 0))),
        (1.2, (Position::Before(id("b")), line(1, 0))),
        (1.8, (Position::After(id("b")), line(2, 0))),
        (9., (end, line(4, 0))),
    ] {
        assert_eq!(at(&tree, "d", y, 0.), Some(expected), "{y}");
    }
    // Not next to or into itself.
    assert_eq!(at(&tree, "b", 1.2, 0.), None);
    assert_eq!(at(&tree, "a", 0.5, 0.), None);

    tree.navigate(&view, Command::OpenAllFolds);
    // Now a, a/1, a/in, a/in/2, b, c, c/3, d.
    assert_eq!(at(&tree, "d", 0.9, 0.), Some((first("a"), line(1, 1))));
    let after = |path| Position::After(id(path));
    // Below the last save of nested folders it can go to any of them.
    assert_eq!(at(&tree, "d", 3.9, 2.), Some((after("a/in/2"), line(4, 2))));
    assert_eq!(at(&tree, "d", 3.9, 1.), Some((after("a/in"), line(4, 1))));
    assert_eq!(at(&tree, "d", 3.9, 0.), Some((after("a"), line(4, 0))));
    // A save with one after it only goes between the two.
    assert_eq!(at(&tree, "d", 1.9, 0.), Some((after("a/1"), line(2, 1))));
    // A folder doesn't go into what's in it.
    assert_eq!(at(&tree, "a", 3.9, 2.), None);
    assert_eq!(at(&tree, "a/in", 1.9, 1.), Some((after("a/1"), line(2, 1))));

    // What's shown is what happens.
    let (to, _) = at(&tree, "d", 3.9, 1.).unwrap();
    organizer.move_entries(vec![id("d")], to).unwrap();
    assert_eq!(
        names(&organizer.view()),
        ["a", "a/1", "a/in", "a/in/2", "a/d", "b", "c", "c/3"]
    );
}

#[test]
fn a_hotkey_is_always_answered() {
    let setup = Setup::new();
    drop(setup.organizer());
    setup.write("bawa/DSR/Main", &["1.sl2", "2.sl2"]);
    let (send, events) = mpsc::channel();
    let worker = Worker::spawn(setup.state(), move |event| {
        let _ = send.send(event);
    });
    let press = |game: Option<&str>, action| {
        let (reply, answer) = mpsc::sync_channel(1);
        worker.send(Request::Quick {
            game: game.map(Into::into),
            action,
            describe: Default::default(),
            order: None,
            runs: Vec::new(),
            reply: Some(reply),
        });
        answer.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    let loaded = |name: &str| Ok(format!("Loaded {name}.sl2"));
    assert_eq!(press(None, Quick::Next), loaded("1"));
    assert_eq!(press(Some("dark-souls-1"), Quick::Next), loaded("2"));
    assert_eq!(press(None, Quick::Load), loaded("2"));
    assert!(press(Some("elden-ring"), Quick::Load).is_err());
    assert!(press(None, Quick::Split(1)).is_err());
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "2.sl2");
    drop(worker);
    let (mut answers, mut used, mut view) = (0, None, None);
    for event in events {
        match event {
            Event::Quick(_) => answers += 1,
            Event::Used(save) => used = Some(save),
            Event::View(shown) => view = Some(shown),
            _ => {}
        }
    }
    assert_eq!(answers, 5);
    // What's pressed fast is only shown once.
    let view = view.unwrap();
    assert_eq!(view.node(used.unwrap()).unwrap().name, "2.sl2");
}

#[test]
fn adjacent_splits_sharing_a_save_keep_advancing() {
    let setup = Setup::new();
    let organizer = setup.organizer();
    setup.write("bawa/DSR/Main", &["shared.sl2", "later.sl2"]);
    drop(organizer);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let view = organizer.view();
    let shared = view
        .nodes
        .iter()
        .find(|n| n.name == "shared.sl2")
        .unwrap()
        .id;
    let later = view
        .nodes
        .iter()
        .find(|n| n.name == "later.sl2")
        .unwrap()
        .id;
    let pair = |split: &str| veyveytool_saves::meta::Pair {
        run: "any".into(),
        run_name: "Any%".into(),
        split: split.into(),
        split_name: split.into(),
    };
    organizer
        .update_metadata(shared, |map| {
            veyveytool_saves::meta::set_pair(map, &pair("s1"), true);
            veyveytool_saves::meta::set_pair(map, &pair("s2"), true);
        })
        .unwrap();
    organizer
        .update_metadata(later, |map| {
            veyveytool_saves::meta::set_pair(map, &pair("s3"), true);
        })
        .unwrap();
    let order = veyveytool_saves::RunOrder {
        run: "any".into(),
        splits: vec!["s1".into(), "s2".into(), "s3".into()],
        at: None,
    };
    // First next-split loads s1 (shared), second advances to s2 (shared), third to s3 (later).
    let (id1, _) = organizer.load_split(&order, 1).unwrap();
    assert_eq!(id1, shared);
    let (id2, _) = organizer.load_split(&order, 1).unwrap();
    assert_eq!(id2, shared);
    let (id3, _) = organizer.load_split(&order, 1).unwrap();
    assert_eq!(id3, later);
    // Stepping backward returns to s2 (shared), then s1 (shared).
    let (id4, _) = organizer.load_split(&order, -1).unwrap();
    assert_eq!(id4, shared);
    let (id5, _) = organizer.load_split(&order, -1).unwrap();
    assert_eq!(id5, shared);
}

#[test]
fn a_hotkey_never_upgrades_a_library() {
    let setup = Setup::new();
    setup.write("bawa/DSR/Main", &["1.sl2"]);
    fs::write(setup.state().join("active_game"), "DSR").unwrap();
    assert!(is_v0(&setup.state()));
    assert!(quick::open(&setup.state()).is_err());
    assert!(is_v0(&setup.state()));
}

#[test]
fn the_save_a_load_replaced_can_be_put_back() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    setup.write("bawa/DSR/Main", &["1.sl2"]);
    let mut organizer = {
        assert!(!organizer.view().can_undo_load);
        assert!(organizer.undo_load().is_err());
        drop(organizer);
        Organizer::open(&setup.state()).unwrap()
    };
    let save = organizer.view().nodes[0].id;
    organizer.load(save, true).unwrap();
    let live = || fs::read_to_string(&setup.game_save).unwrap();
    assert_eq!(live(), "1.sl2");
    assert!(organizer.view().can_undo_load);
    organizer.undo_load().unwrap();
    assert_eq!(live(), "live");
    // Undoing that brings the loaded save back.
    organizer.undo_load().unwrap();
    assert_eq!(live(), "1.sl2");
    // The kept copy is no game of the library, for bawa either.
    let theirs = SaveLibrary::open(setup.state()).unwrap();
    assert_eq!(theirs.games().count(), 1);
}

#[test]
fn undoing_a_load_only_touches_the_file_it_replaced() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    fs::write(&setup.game_save, "progress").unwrap();
    organizer.load(save, true).unwrap();
    let game = organizer.view().game.unwrap();

    // Another save file of the same game isn't given the first one's copy.
    let other = setup.dir.path().join("game/other.sl2");
    fs::write(&other, "other").unwrap();
    organizer.set_save_file(game, &other).unwrap();
    assert!(!organizer.view().can_undo_load);
    assert!(organizer.undo_load().is_err());
    assert_eq!(fs::read_to_string(&other).unwrap(), "other");

    // The first one still has its own, also under another name of the game.
    organizer.set_save_file(game, &setup.game_save).unwrap();
    organizer.rename_game(game, "Renamed").unwrap();
    organizer.undo_load().unwrap();
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "progress");

    // A load that replaced nothing has nothing to undo.
    fs::remove_file(&setup.game_save).unwrap();
    organizer.load(save, true).unwrap();
    assert!(!organizer.view().can_undo_load);
}

#[test]
fn loads_of_two_windows_never_mix() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let first = organizer.import(None, Map::new(), false).unwrap();
    let second = organizer.import(None, Map::new(), false).unwrap();
    let contents = [vec![1u8; 3 << 18], vec![2u8; 2 << 18]];
    for (save, content) in [first, second].into_iter().zip(&contents) {
        fs::write(organizer.path(save).unwrap(), content).unwrap();
    }
    fs::write(&setup.game_save, &contents[0]).unwrap();
    let names = [first, second].map(|save| organizer.path(save).unwrap());
    std::thread::scope(|scope| {
        for path in &names {
            let setup = &setup;
            scope.spawn(move || {
                let mut organizer = Organizer::open(&setup.state()).unwrap();
                let nodes = organizer.view().nodes;
                let save = (nodes.iter().map(|node| node.id))
                    .find(|id| organizer.path(*id).as_ref() == Some(path))
                    .unwrap();
                for _ in 0..4 {
                    organizer.load(save, false).unwrap();
                }
            });
        }
    });
    let live = fs::read(&setup.game_save).unwrap();
    assert!(contents.contains(&live), "a mix of both");
    organizer.undo_load().unwrap();
    let kept = fs::read(&setup.game_save).unwrap();
    assert!(contents.contains(&kept), "a mix of both");
}

#[test]
fn an_undo_that_fails_keeps_the_save() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    organizer.load(save, true).unwrap();
    fs::write(&setup.game_save, "progress").unwrap();
    // A folder in place of the copy can't be read.
    let kept = fs::read_dir(setup.state().join(".veyveytool-before-load"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::remove_file(&kept).unwrap();
    fs::create_dir(&kept).unwrap();
    let error = organizer.undo_load().unwrap_err();
    // Windows doesn't even open a folder, so it fails before the save is moved.
    let expected = if cfg!(windows) {
        "couldn't read the save that was replaced"
    } else {
        "put back"
    };
    assert!(format!("{error:#}").contains(expected), "{error:#}");
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "progress");
}

#[test]
fn a_load_that_fails_keeps_what_the_last_one_replaced() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    fs::write(&setup.game_save, "progress").unwrap();
    organizer.load(save, true).unwrap();
    fs::write(&setup.game_save, "later").unwrap();
    fs::remove_file(organizer.path(save).unwrap()).unwrap();
    assert!(organizer.load(save, true).is_err());
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "later");
    organizer.undo_load().unwrap();
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "progress");
    let kept = fs::read_dir(setup.state().join(".veyveytool-before-load")).unwrap();
    assert_eq!(kept.count(), 1);
}

#[test]
fn a_copy_an_earlier_load_left_is_never_written_over() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    organizer.load(save, true).unwrap();
    let folder = setup.state().join(".veyveytool-before-load");
    let kept = fs::read_dir(&folder).unwrap().next().unwrap().unwrap();
    // What a load leaves when the game's save can't be put back.
    let left = kept.path().with_added_extension("replaced-1");
    fs::write(&left, "the only good copy").unwrap();
    organizer.load(save, true).unwrap();
    organizer.undo_load().unwrap();
    assert_eq!(fs::read_to_string(&left).unwrap(), "the only good copy");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);
}

#[test]
fn a_load_goes_where_another_app_set_the_save_file() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    let other = setup.dir.path().join("elsewhere/other.sl2");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "other").unwrap();
    let mut theirs = Organizer::open(&setup.state()).unwrap();
    let same_game = theirs.view().game.unwrap();
    theirs.set_save_file(same_game, &other).unwrap();

    // A demo that may only write the first one refuses.
    organizer.confine(setup.dir.path().join("game"));
    assert!(organizer.load(save, true).is_err());
    assert_eq!(fs::read_to_string(&other).unwrap(), "other");

    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let game_save = setup.dir.path().join("game/DRAKS0005.sl2");
    theirs.set_save_file(same_game, &game_save).unwrap();
    organizer.catch_up().unwrap();
    theirs.set_save_file(same_game, &other).unwrap();
    let save = organizer.view().nodes[0].id;
    organizer.load(save, true).unwrap();
    assert_eq!(fs::read_to_string(&other).unwrap(), "live");
    organizer.undo_load().unwrap();
    assert_eq!(fs::read_to_string(&other).unwrap(), "other");
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "live");
}

#[test]
fn a_load_is_reported_to_other_windows_only() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    let no_death = Setting::new("no-death", true);
    let edit = Edit::Setting(no_death.clone(), true);
    (organizer.update_metadata(save, |map| edit.apply(map))).unwrap();
    let mut other = Organizer::open(&setup.state()).unwrap();
    let wake = |sender: mpsc::Sender<()>| move || sender.send(()).unwrap_or(());
    let (send, own_events) = mpsc::channel();
    organizer.watch(wake(send)).unwrap();
    let (send, other_events) = mpsc::channel();
    other.watch(wake(send)).unwrap();
    // The names of the loads a window reports until it has been quiet a while.
    let reported = |window: &mut Organizer, events: &mpsc::Receiver<()>| {
        let mut loads = Vec::new();
        while events.recv_timeout(Duration::from_secs(2)).is_ok() {
            window.catch_up().unwrap();
            loads.extend(window.take_changes().1);
        }
        loads
    };
    for _ in 0..2 {
        organizer.load(save, true).unwrap();
        assert_eq!(reported(&mut other, &other_events), ["DRAKS0005.sl2"]);
        assert!(reported(&mut organizer, &own_events).is_empty());
        for window in [&mut organizer, &mut other] {
            let loads = window.take_loads();
            assert_eq!(loads.len(), 1);
            assert_eq!(loads[0].settings, std::slice::from_ref(&no_death));
        }
    }
}

#[test]
fn a_demo_never_writes_a_real_save() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    fs::write(&setup.game_save, "progress").unwrap();
    organizer.confine(setup.dir.path().join("mock"));
    assert!(organizer.load(save, true).is_err());
    assert!(organizer.set_read_only(true).is_err());
    assert!(organizer.undo_load().is_err());
    assert_eq!(fs::read_to_string(&setup.game_save).unwrap(), "progress");
    organizer.confine(setup.dir.path().join("game"));
    organizer.load(save, true).unwrap();
}

#[test]
fn saves_that_fit_two_games_go_to_neither_by_guess() {
    let setup = Setup::new();
    setup.write("old/Burg", &["DRAKS0005.sl2"]);
    let mut source = import::folder(&setup.dir.path().join("old"), &[])
        .unwrap()
        .remove(0);
    // Unless one of them is installed where this runs.
    if source.game.is_empty() {
        assert_eq!(source.fits, ["Dark Souls Remastered", "Dark Souls"]);
    }
    source.game.clear();
    source.fits = vec!["Dark Souls Remastered", "Dark Souls"];
    let run = |organizer: &mut Organizer| {
        organizer.import_source(&source, &AtomicBool::new(false), |_| {})
    };

    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let er = setup.dir.path().join("game/ER0000.sl2");
    fs::write(&er, "er").unwrap();
    organizer.create_game("Elden Ring", &er).unwrap();
    // Not into the open game, whose saves these can't be.
    assert!(run(&mut organizer).is_err());
    assert_eq!(organizer.view().games.len(), 1);
    organizer
        .create_game("Dark Souls", &setup.game_save)
        .unwrap();
    assert_eq!(run(&mut organizer).unwrap().copied, 1);
    let view = organizer.view();
    assert_eq!(view.game_row().unwrap().name, "Dark Souls");
    assert_eq!(view.finder.len(), 1);
}

#[test]
fn everything_is_imported_at_once() {
    let setup = Setup::new();
    setup.write("sso/ds3", &["Any%/Vordt", "SL1/Vordt"]);
    setup.write("sso/er", &["Main/Margit", "Main/Godrick"]);
    setup.write("sso/lies", &["Main/one"]);
    let source = |folder: &str, game: &str| {
        let path = setup.dir.path().join("sso").join(folder);
        let mut source = import::folder(&path, &[]).unwrap().remove(0);
        source.set_game(game);
        source.save_file = Some(setup.dir.path().join("game").join(folder));
        source
    };
    let mut sources = vec![
        source("er", "Elden Ring"),
        source("ds3", "Dark Souls III"),
        source("lies", "Lies of P"),
    ];
    // The one that was open there is open here.
    sources[1].selected = true;
    sources[1].selected_profile = Some("SL1".into());
    // Nobody knows where this one saves.
    sources[2].save_file = None;
    // One that's gone and one that's new since they were found.
    fs::remove_file(setup.dir.path().join("sso/er/Main/Margit")).unwrap();
    setup.write("sso/er", &["Main/Malenia"]);

    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let mut progress = Vec::new();
    let none = AtomicBool::new(false);
    let results = organizer
        .import_sources(&mut sources, &none, |done, total| {
            progress.push((done, total))
        })
        .unwrap();
    let copied: Vec<_> = (results.iter())
        .map(|result| result.as_ref().unwrap().copied)
        .collect();
    assert_eq!(copied, [2, 2, 1]);
    assert_eq!(progress.first(), Some(&(0, 5)));
    assert_eq!(progress.last(), Some(&(5, 5)));
    let view = organizer.view();
    assert_eq!(view.game_row().unwrap().name, "Dark Souls III");
    assert_eq!(view.profile_row().unwrap().name, "SL1");
    assert_eq!(view.games.len(), 3);
    let lies = results[2].as_ref().unwrap().game;
    assert!(!organizer.has_save_file(lies));
    organizer.set_save_file(lies, &setup.game_save).unwrap();

    // One that fails doesn't keep the others from being imported, and what's
    // open stays open.
    fs::remove_dir_all(setup.dir.path().join("sso/ds3")).unwrap();
    setup.write("sso/er", &["Main/Radahn"]);
    let results = organizer
        .import_sources(&mut sources[..2], &none, |_, _| {})
        .unwrap();
    assert_eq!(results[0].as_ref().unwrap().copied, 1);
    assert!(results[1].is_err());
    assert_eq!(organizer.view().game_row().unwrap().name, "Dark Souls III");
}

#[test]
fn an_import_that_is_stopped_adds_nothing_more() {
    let setup = Setup::new();
    setup.write("sso/er", &["Main/Margit", "Other/Godrick"]);
    setup.write("sso/ds3", &["Main/Vordt"]);
    let mut sources = [("er", "Elden Ring"), ("ds3", "Dark Souls III")].map(|(folder, game)| {
        let path = setup.dir.path().join("sso").join(folder);
        let mut source = import::folder(&path, &[]).unwrap().remove(0);
        source.set_game(game);
        source.save_file = Some(setup.dir.path().join("game").join(folder));
        source
    });
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let stop = AtomicBool::new(false);
    let mut last = (0, 0);
    let results = organizer
        .import_sources(&mut sources, &stop, |done, total| {
            last = (done, total);
            stop.store(done == 1, std::sync::atomic::Ordering::Relaxed);
        })
        .unwrap();
    assert!(results.iter().all(Result::is_err));
    assert_eq!(last, (1, 3));
    let view = organizer.view();
    assert_eq!(view.games.len(), 1);
    assert_eq!(view.profiles.len(), 1);
}

/// What programs do to a save: some write into the file, some replace it.
fn write_in_place(path: &Path, text: &str) {
    use std::io::Write;
    let mut file = fs::File::options().write(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

#[test]
fn imported_saves_and_their_originals_never_change_each_other() {
    let setup = Setup::new();
    let names = [
        "in place",
        "replaced",
        "renamed",
        "deleted",
        "O'Rourke & ß%",
    ];
    let files = names.map(|name| format!("Any%/{name}.sl2"));
    setup.write("sso", &files.each_ref().map(|file| &**file));
    let old = setup.dir.path().join("sso/Any%");
    // Two that are the same stay two.
    fs::copy(old.join("in place.sl2"), old.join("again.sl2")).unwrap();
    let list = |folder: &Path| -> std::collections::BTreeMap<String, String> {
        (fs::read_dir(folder).unwrap().flatten())
            .map(|item| (item.file_name().into_string().unwrap(), item.path()))
            .filter(|(name, _)| !name.starts_with('.'))
            .map(|(name, path)| (name, fs::read_to_string(path).unwrap()))
            .collect()
    };
    let originals = list(&old);
    let mut source = import::folder(&setup.dir.path().join("sso"), &[])
        .unwrap()
        .remove(0);
    source.set_game("Elden Ring");
    source.save_file = Some(setup.game_save.clone());
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let none = AtomicBool::new(false);
    let done = organizer.import_source(&source, &none, |_| {}).unwrap();
    assert_eq!((done.copied, done.failed.len()), (6, 0));
    let view = organizer.view();
    let save = |name: &str| view.nodes.iter().find(|node| node.name == name).unwrap().id;
    let ours = organizer.path(save("again.sl2")).unwrap();
    let ours = ours.parent().unwrap().to_owned();
    assert_eq!(list(&ours), originals);

    // Everything that can be done to a save here.
    organizer.replace(save("replaced.sl2"), None).unwrap();
    organizer
        .rename(save("renamed.sl2"), "new name.sl2")
        .unwrap();
    organizer.delete(vec![save("deleted.sl2")]).unwrap();
    organizer.load(save("in place.sl2"), true).unwrap();
    write_in_place(&setup.game_save, "the game saved");
    write_in_place(&ours.join("in place.sl2"), "edited here");
    assert_eq!(list(&old), originals);

    // And to the originals.
    let here = list(&ours);
    write_in_place(&old.join("again.sl2"), "edited there");
    write_in_place(&old.join("O'Rourke & ß%.sl2"), "edited there");
    fs::write(old.join("in place.sl2"), "replaced there").unwrap();
    fs::rename(old.join("replaced.sl2"), old.join("renamed.sl2")).unwrap();
    fs::remove_file(old.join("deleted.sl2")).unwrap();
    assert_eq!(list(&ours), here);
}

#[test]
fn what_a_cut_off_import_left_is_removed() {
    let setup = Setup::new();
    setup.write("sso", &["Any%/zones/a.sl2"]);
    let ours = "bawa/Elden Ring/Any%/zones";
    let left = [".veyveytool-1.tmp", ".veyveytool-2.tmp", ".tmpabc"];
    setup.write(ours, &left);
    let ours = setup.dir.path().join(ours);
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    for name in [left[0], left[2]] {
        let file = fs::File::options().write(true).open(ours.join(name));
        file.unwrap().set_modified(long_ago).unwrap();
    }
    let mut source = import::folder(&setup.dir.path().join("sso"), &[])
        .unwrap()
        .remove(0);
    source.set_game("Elden Ring");
    source.save_file = Some(setup.game_save.clone());
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let none = AtomicBool::new(false);
    organizer.import_source(&source, &none, |_| {}).unwrap();
    let mut names: Vec<_> = (fs::read_dir(&ours).unwrap().flatten())
        .map(|item| item.file_name().into_string().unwrap())
        .collect();
    names.sort();
    // Another import may be at the new one, and the last isn't ours.
    assert_eq!(names, [left[2], left[1], "a.sl2"]);
}

#[cfg(unix)]
#[test]
fn an_import_never_leaves_the_library() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    setup.write("old", &["Main/a/1.sl2"]);
    let mut source = import::folder(&setup.dir.path().join("old"), &[])
        .unwrap()
        .remove(0);
    source.game = "DSR".into();
    let outside = setup.dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, setup.state().join("DSR/Main/a")).unwrap();
    let none = AtomicBool::new(false);
    let mut failed = |source: &import::Source| {
        let done = organizer.import_source(source, &none, |_| {}).unwrap();
        done.failed.len()
    };
    assert_eq!(failed(&source), 1);
    source.profiles[0].files[0].to = "../../1.sl2".into();
    assert_eq!(failed(&source), 1);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
}

#[test]
fn a_note_waits_until_it_can_be_written() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let save = organizer.import(None, Map::new(), true).unwrap();
    drop(organizer);
    let (send, events) = mpsc::channel();
    let worker = Worker::spawn(setup.state(), move |event| {
        let _ = send.send(event);
    });
    let next = || events.recv_timeout(Duration::from_secs(20)).unwrap();
    let Event::View(view) = next() else {
        panic!("the view comes first")
    };
    let entry = view.nodes[0].id;
    let _ = save;
    // A folder where the state file goes makes writing it fail.
    let state = setup.state().join("DSR/Main/.state.json");
    fs::remove_file(&state).unwrap();
    fs::create_dir(&state).unwrap();
    worker.send(Request::Note(entry, "kept".into()));
    while !matches!(next(), Event::Error(_)) {}
    fs::remove_dir(&state).unwrap();
    drop(worker);
    let view = Organizer::open(&setup.state()).unwrap().view();
    assert_eq!(view.nodes[0].meta.as_ref().unwrap().note, "kept");
}

fn edit(organizer: &mut Organizer, path: &str, edits: &[Edit]) {
    let view = organizer.view();
    let at = (0..view.nodes.len()).find(|at| view.path(*at) == path);
    let id = view.nodes[at.unwrap()].id;
    organizer
        .update_metadata(id, |map| edits.iter().for_each(|edit| edit.apply(map)))
        .unwrap();
}

fn tag(name: &str) -> Edit {
    Edit::Tag(name.into(), true)
}

fn field(key: &str, value: &str) -> Edit {
    Edit::Field(key.into(), FieldEdit::Set(value.into()))
}

fn pair(split: &str) -> Pair {
    Pair {
        run: "r1".into(),
        run_name: "Any% Hitless".into(),
        split: split.into(),
        split_name: split.to_uppercase(),
    }
}

/// Saves of a profile, some of them described.
fn described(setup: &Setup) -> Organizer {
    drop(setup.organizer());
    setup.write(
        "bawa/DSR/Main",
        &["mid/sif", "mid/deep/quelaag", "gwyn", "plain", "zz/last"],
    );
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    let taken = Snapshot {
        facts: [
            ("boss", "Great Grey Wolf Sif"),
            ("ng", "0"),
            ("level", "38"),
        ]
        .map(|(key, value)| (key.into(), value.into()))
        .into(),
        killed: Some(vec!["Taurus Demon".into()]),
        ..Snapshot::default()
    };
    let view = organizer.view();
    let sif = view.nodes[(0..view.nodes.len())
        .find(|at| view.path(*at) == "mid/sif")
        .unwrap()]
    .id;
    organizer
        .update_metadata(sif, |map| meta::set_snapshot(map, &taken))
        .unwrap();
    edit(&mut organizer, "mid", &[tag("hitless")]);
    edit(
        &mut organizer,
        "mid/deep/quelaag",
        &[field("boss", "Quelaag"), field("weapon", "Uchigatana +15")],
    );
    edit(&mut organizer, "gwyn", &[field("ng", "2"), tag("rtsr")]);
    organizer
}

#[test]
fn a_filter_finds_saves_by_all_they_are_about() {
    let setup = Setup::new();
    let organizer = described(&setup);
    let view = organizer.view();
    let found = |text: &str| -> Vec<String> {
        (Filter::parse(text).saves(&view).into_iter())
            .map(|index| view.path(index))
            .collect()
    };
    let (sif, quelaag) = ("mid/sif", "mid/deep/quelaag");
    for (text, expected) in [
        // What the folder is tagged with counts for what's in it.
        ("#hitless", vec![quelaag, sif]),
        ("#hit -boss:sif", vec![quelaag]),
        ("boss:sif,quelaag", vec![quelaag, sif]),
        ("boss:\"grey wolf\"", vec![sif]),
        ("uchi", vec![quelaag]),
        ("mid SIF", vec![sif]),
        ("ng:0", vec![sif]),
        ("ng:>=0", vec!["gwyn", sif]),
        ("level:<40", vec![sif]),
        ("level:<38", vec![]),
        ("killed:taurus", vec![sif]),
        ("alive:sif", vec![sif]),
        // Nobody knows about the others.
        ("-killed:sif", vec![sif]),
        ("-alive:sif", vec![]),
        ("has:weapon", vec![quelaag]),
        ("-has:tag", vec!["plain", "zz/last"]),
    ] {
        let mut found = found(text);
        found.sort();
        let mut expected = expected;
        expected.sort();
        assert_eq!(found, expected, "{text}");
    }
    assert_eq!(found("").len(), 5);
    let tags = &view.values[meta::TAG_KEY];
    assert_eq!(tags.iter().collect::<Vec<_>>(), ["hitless", "rtsr"]);
    assert!(view.values["boss"].contains("Quelaag"));
}

#[test]
fn a_filtered_tree_shows_matches_in_their_folders() {
    let setup = Setup::new();
    let organizer = described(&setup);
    let view = organizer.view();
    let mut tree = Tree::default();
    tree.sync(&view);
    tree.navigate(&view, Command::SelectLast);
    let before = (tree.rows.clone(), tree.expanded.clone());
    let shown =
        |tree: &Tree| -> Vec<String> { tree.rows.iter().map(|index| view.path(*index)).collect() };
    let at = |tree: &Tree| view.path(view.position(tree.selected.unwrap()).unwrap());

    for node in &view.nodes {
        tree.marked.insert(node.id);
    }
    tree.filter(&view, Filter::parse("#hitless"));
    assert_eq!(
        shown(&tree),
        ["mid", "mid/deep", "mid/deep/quelaag", "mid/sif"]
    );
    assert_eq!((tree.matches, at(&tree)), (2, "mid/deep/quelaag".into()));
    // Hidden entries stay marked, but nothing happens to them.
    assert_eq!(tree.targets(&view).len(), 4);
    for (command, expected) in [
        (Command::OnLeft, "mid/deep"),
        (Command::UpDirectory, "mid"),
        (Command::DownDirectory, "mid/deep"),
        (Command::DownDirectory, "mid"),
        (Command::SelectLast, "mid/sif"),
        (Command::CloseAllFolds, "mid/sif"),
    ] {
        assert!(tree.navigate(&view, command));
        assert_eq!(at(&tree), expected, "{command:?}");
    }
    assert!(tree.shift(&view, true, None).is_none());

    tree.marked.clear();
    tree.filter(&view, Filter::parse("nothing"));
    assert_eq!((tree.rows.len(), tree.selected), (0, None));
    assert!(tree.targets(&view).is_empty());
    tree.filter(&view, Filter::parse("boss:quelaag"));
    assert_eq!(at(&tree), "mid/deep/quelaag");
    tree.filter(&view, Filter::default());
    // What's selected is in sight, everything else is as it was.
    assert_eq!(at(&tree), "mid/deep/quelaag");
    assert!(tree.rows.len() > before.0.len());
    assert!(tree.expanded.is_superset(&before.1));
}

#[test]
fn splits_are_loaded_in_the_order_of_the_run() {
    let setup = Setup::new();
    let mut organizer = described(&setup);
    let order = RunOrder {
        run: "r1".into(),
        splits: ["a", "b", "c", "d"].map(String::from).into(),
        at: None,
    };
    assert!(organizer.load_split(&order, 1).is_err());
    let on = |split| Edit::Pair(pair(split), true);
    edit(&mut organizer, "gwyn", &[on("d")]);
    edit(&mut organizer, "plain", &[on("a")]);
    // Everything in the folder is for that split.
    edit(&mut organizer, "mid/deep", &[on("b")]);
    let mut load = |step| organizer.load_split(&order, step).unwrap().1;
    // From the first one, over the split without a save, and around.
    let loaded = [1, 1, 1, 1, -1].map(&mut load);
    assert_eq!(loaded, ["plain", "quelaag", "gwyn", "plain", "gwyn"]);
    // The one being played, whatever was loaded last.
    let mut here = |at| {
        let order = RunOrder {
            at,
            ..order.clone()
        };
        organizer.load_here(&order).map(|(_, name)| name).ok()
    };
    assert_eq!(here(Some(1)).as_deref(), Some("quelaag"));
    assert_eq!(here(Some(0)).as_deref(), Some("plain"));
    for nothing in [Some(2), Some(4), None] {
        assert_eq!(here(nothing), None, "{nothing:?}");
    }
    here(Some(3));
    // Going on from there.
    assert_eq!(organizer.load_split(&order, 1).unwrap().1, "plain");
    let view = organizer.view();
    assert_eq!(view.active_run().unwrap().run, "r1");
    assert_eq!(view.saves_for("r1", "b").count(), 1);
    assert_eq!(view.saves_for("r1", "c").count(), 0);
    let found = Filter::parse("run:hitless split:b").saves(&view);
    assert_eq!(found.len(), 1);
}

#[test]
fn what_the_game_says_later_reaches_the_import() {
    let setup = Setup::new();
    drop(setup.organizer());
    let (send, events) = mpsc::channel();
    let worker = Worker::spawn(setup.state(), move |event| {
        let _ = send.send(event);
    });
    let describe = |token| Describe {
        token,
        snapshot: Some(Snapshot {
            facts: [("ng".to_owned(), "0".to_owned())].into(),
            ..Snapshot::default()
        }),
        ..Describe::default()
    };
    for token in [7, 8] {
        worker.send(Request::Import {
            at: None,
            describe: describe(token),
            make_active: false,
        });
    }
    let facts = |boss: &str| [("boss".to_owned(), boss.to_owned())].into();
    for (token, boss) in [(8, "Sif"), (7, "Gwyn"), (8, "Seath"), (9, "Nito")] {
        worker.send(Request::Detected {
            token,
            facts: facts(boss),
            killed: Some(vec!["Asylum Demon".into()]),
            pair: Some(pair("a")),
        });
    }
    drop(worker);
    for event in events.try_iter() {
        assert!(!matches!(event, Event::Error(_)));
    }
    let view = Organizer::open(&setup.state()).unwrap().view();
    let bosses: Vec<_> = (view.nodes.iter())
        .map(|node| {
            let meta = node.meta.as_ref().unwrap();
            assert_eq!(meta.field("ng"), Some("0"));
            assert_eq!(meta.runs, [pair("a")]);
            meta.field("boss").unwrap().to_owned()
        })
        .collect();
    assert_eq!(bosses, ["Gwyn", "Sif"]);
}

#[test]
fn a_load_tells_what_the_save_and_its_folders_bring() {
    let setup = Setup::new();
    let mut organizer = setup.organizer();
    let main = organizer.view().profile.unwrap();
    let folder = (organizer.create_folder(Parent::Profile(main), "Hitless")).unwrap();
    let inside = Some(Position::Last(Parent::Folder(folder)));
    let with = organizer.import(inside, Map::new(), false).unwrap();
    let without = organizer.import(None, Map::new(), false).unwrap();
    let no_death = Setting::new("no-death", true);
    let edit = Edit::Setting(no_death.clone(), true);
    (organizer.update_metadata(folder, |map| edit.apply(map))).unwrap();
    assert_eq!(organizer.take_loads(), []);

    let loaded = |settings: &[Setting]| Loaded {
        game: Some("dark-souls-1"),
        settings: settings.to_vec(),
    };
    let with_it = loaded(std::slice::from_ref(&no_death));
    organizer.undo_load().unwrap_err();
    organizer.load(with, true).unwrap();
    organizer.load(without, true).unwrap();
    assert_eq!(organizer.take_loads(), [with_it.clone(), loaded(&[])]);
    // Putting a save back brings its settings back too, also after a restart
    // and when they were changed since.
    let edit = Edit::Setting(no_death, false);
    (organizer.update_metadata(folder, |map| edit.apply(map))).unwrap();
    drop(organizer);
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    for expected in [with_it.clone(), loaded(&[]), with_it] {
        organizer.undo_load().unwrap();
        assert_eq!(organizer.take_loads(), [expected]);
    }
}

/// Fights of the character in a save, by play time in seconds.
#[test]
fn fights_are_from_the_save_right_before_them() {
    use veyveytool_saves::{Played, characters::invent};
    let setup = Setup::new();
    let live = setup.dir.path().join("game/ER0000.sl2");
    let mut organizer = Organizer::open(&setup.state()).unwrap();
    organizer.create_game("ELDEN RING", &live).unwrap();
    let mut save = |name: &str, who: &str, seconds: u32| {
        invent(&live, &[(2, who, 90, seconds)], 2).unwrap();
        let id = organizer.import(None, Map::new(), false).unwrap();
        organizer.rename(id, name).unwrap();
        id
    };
    let early = save("early", "Alva", 1000);
    let late = save("late", "Alva", 5000);
    save("other", "Melina", 5900);
    let began = std::time::SystemTime::now()
        .duration_since(std::time::SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let fight = |character: &str, seconds: u32| Played {
        fight: i64::from(seconds),
        boss: "Malenia".into(),
        character: character.into(),
        play_time: seconds * 1000,
        began_at: began + 60_000,
    };
    let from = |organizer: &mut Organizer, fight: Played| {
        let found = organizer.origins("elden-ring", &[fight]).unwrap();
        found.into_iter().next().map(|origin| origin.name)
    };
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(from(&mut organizer, fight("Alva", 999)), None);
    assert_eq!(from(&mut organizer, fight("Ranni", 6000)), None);
    assert_eq!(from(&mut organizer, fight("Alva", 4000)), name("early"));
    assert_eq!(from(&mut organizer, fight("Alva", 9000)), name("late"));
    // Those were long after the saves, so they say nothing about them.
    let field = |organizer: &Organizer, id, key: &str| {
        let view = organizer.view();
        let meta = view.node(id).unwrap().meta.clone().unwrap();
        meta.field(key).map(ToOwned::to_owned)
    };
    assert_eq!(field(&organizer, late, "boss"), None);
    assert_eq!(field(&organizer, late, "level"), name("90"));
    assert_eq!(from(&mut organizer, fight("Alva", 5060)), name("late"));
    assert_eq!(field(&organizer, late, "boss"), name("Malenia"));
    assert_eq!(field(&organizer, early, "boss"), None);

    // The same moment twice: it's the one that was loaded.
    let copy = {
        invent(&live, &[(2, "Alva", 90, 5000)], 2).unwrap();
        let id = organizer.import(None, Map::new(), false).unwrap();
        organizer.rename(id, "copy").unwrap();
        id
    };
    organizer.load(copy, false).unwrap();
    assert_eq!(from(&mut organizer, fight("Alva", 5030)), name("copy"));
    // More was played than there was time for, so another one was loaded since.
    organizer.load(early, false).unwrap();
    assert_eq!(from(&mut organizer, fight("Alva", 5030)), name("late"));

    let view = organizer.view();
    let found = |text: &str| Filter::parse(text).saves(&view).len();
    assert_eq!(found("boss:malenia"), 2);
    assert_eq!(found("character:melina"), 1);
    assert_eq!(found("level:>100"), 0);
    let stored = view.stored_id(late).unwrap();
    assert_eq!(view.stored_as(&stored.to_string()), Some(late));
}
