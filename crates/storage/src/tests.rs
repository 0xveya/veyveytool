use super::*;
use veyveytool_labels::{Entry, Key, Kind};
use veyveytool_notes::{Deed, Media, Note, NoteBook, Strat, StratPart, Target};

fn note(id: u64, title: &str) -> Note {
    Note {
        id,
        game: "er".into(),
        title: title.into(),
        body: format!("## {title}\nDodge [[a3000]]"),
        targets: vec![
            Target::Encounter {
                chr: 2130,
                key: "margit".into(),
            },
            Target::Boss { chr: 2130 },
            Target::Attack {
                chr: 2130,
                animation: 3000,
            },
            Target::Act {
                battle_id: 213000,
                act: 4,
            },
        ],
        media: vec![
            Media::Image {
                path: "roll.png".into(),
                caption: "the roll".into(),
            },
            Media::Video {
                source: "https://youtu.be/x".into(),
                start: 42,
                caption: String::new(),
            },
        ],
        tags: vec!["boss".into(), "parry".into()],
        strat: (id == 2).then(strat),
        updated: 1_700_000_000,
    }
}

fn strat() -> Strat {
    Strat {
        boss: "10000850".into(),
        param: 21_300_014,
        act: 4,
        attacks: vec![3000, 3001],
        category: "No roll".into(),
        weapon: "Dagger +3".into(),
        parts: vec![StratPart {
            from: 0.5,
            until: 0.75,
            did: "Jumped".into(),
            hit: true,
        }],
        opening: Some((0.75, 2.0)),
        deeds: vec![Deed {
            name: "Jumping R1".into(),
            from: 1.0,
            until: 1.5,
            attack: true,
        }],
        damage: 120,
        began_at: 1_798_100_000_000,
        at: 30_000_000,
    }
}

fn label(raw: &str, name: &str) -> Entry {
    Entry {
        key: Key {
            game: "er".into(),
            script: "c2130".into(),
            function: Some("Margit_Act04".into()),
            kind: Kind::Local,
            raw: raw.into(),
        },
        name: name.into(),
    }
}

#[test]
fn notes_round_trip_and_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let book = NoteBook {
        notes: vec![note(1, "Margit"), note(2, "Godrick")],
    };
    {
        let storage = Storage::open(dir.path(), None).unwrap();
        assert_eq!(storage.notes().unwrap(), NoteBook::default());
        storage.save_notes(&book).unwrap();
    }
    let storage = Storage::open(dir.path(), None).unwrap();
    assert_eq!(storage.notes().unwrap(), book);
}

#[test]
fn a_strat_that_cannot_be_read_does_not_hide_the_notes() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    storage.notes().unwrap();
    let mut damaged = note(2, "Godrick");
    damaged.strat.as_mut().unwrap().opening = Some((0.75, f32::INFINITY));
    let notes = vec![note(1, "Margit"), damaged.clone()];
    storage.save_notes(&NoteBook { notes }).unwrap();
    damaged.strat = None;
    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    assert_eq!(stored.notes, vec![note(1, "Margit"), damaged]);
}

#[test]
fn saves_keep_rows_another_process_added() {
    let dir = tempfile::tempdir().unwrap();
    let app = Storage::open(dir.path(), None).unwrap();
    let cli = Storage::open(dir.path(), None).unwrap();
    let mut book = app.notes().unwrap();
    book.notes.push(note(1, "Margit"));
    app.save_notes(&book).unwrap();

    let mut other = cli.notes().unwrap();
    other.notes.push(note(2, "Imported"));
    cli.save_notes(&other).unwrap();

    // The app edits and deletes only what it knows about.
    book.notes[0].body = "edited".into();
    app.save_notes(&book).unwrap();
    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    assert_eq!(stored.notes.len(), 2);
    assert_eq!(stored.notes[0].body, "edited");

    book.notes.clear();
    app.save_notes(&book).unwrap();
    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    assert_eq!(stored.notes, vec![note(2, "Imported")]);
}

#[test]
fn labels_and_act_names_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    let mut book = storage.labels().unwrap();
    book.entries.push(label("l3", "distance"));
    book.entries.push(Entry {
        key: Key {
            function: None,
            kind: Kind::StateGroup,
            ..label("x0", "").key
        },
        name: "phase".into(),
    });
    storage.save_labels(&book).unwrap();
    let names = vec![ActName {
        game: "dsr".into(),
        enemy: "223000".into(),
        act: 7,
        name: "Butt slam".into(),
    }];
    storage.save_act_names(&names).unwrap();

    let reopened = Storage::open(dir.path(), None).unwrap();
    assert_eq!(reopened.labels().unwrap().entries, book.entries);
    assert_eq!(reopened.act_names().unwrap(), names);

    book.entries.remove(0);
    reopened.save_labels(&book).unwrap();
    reopened.save_act_names(&[]).unwrap();
    let again = Storage::open(dir.path(), None).unwrap();
    assert_eq!(again.labels().unwrap().entries, book.entries);
    assert!(again.act_names().unwrap().is_empty());
}

#[test]
fn legacy_files_import_once_and_stay_untouched() {
    let data = tempfile::tempdir().unwrap();
    let legacy = tempfile::tempdir().unwrap();
    let notes_json = serde_json::to_string(&NoteBook {
        notes: vec![note(5, "Old")],
    })
    .unwrap();
    std::fs::write(legacy.path().join(legacy::NOTES), &notes_json).unwrap();
    let labels_json = veyveytool_labels::Book {
        entries: vec![label("l1", "timer")],
        ..Default::default()
    }
    .to_json()
    .unwrap();
    std::fs::write(legacy.path().join(legacy::LABELS), &labels_json).unwrap();
    std::fs::write(
        legacy.path().join(legacy::ACTS),
        "[games.dsr.223000]\n7 = \"Butt slam\"\n12 = \"Jump\"\n",
    )
    .unwrap();

    let storage = Storage::open(data.path(), Some(legacy.path())).unwrap();
    assert!(storage.warnings().is_empty(), "{:?}", storage.warnings());
    assert_eq!(storage.notes().unwrap().notes, vec![note(5, "Old")]);
    assert_eq!(
        storage.labels().unwrap().entries,
        vec![label("l1", "timer")]
    );
    assert_eq!(storage.act_names().unwrap().len(), 2);

    // Deleting after the import sticks: the file is not imported again.
    storage.save_notes(&NoteBook::default()).unwrap();
    drop(storage);
    let storage = Storage::open(data.path(), Some(legacy.path())).unwrap();
    assert!(storage.notes().unwrap().notes.is_empty());
    assert_eq!(
        std::fs::read_to_string(legacy.path().join(legacy::NOTES)).unwrap(),
        notes_json
    );
}

#[test]
fn unreadable_legacy_file_is_reported_and_retried() {
    let data = tempfile::tempdir().unwrap();
    let legacy = tempfile::tempdir().unwrap();
    std::fs::write(legacy.path().join(legacy::NOTES), "{ not json").unwrap();
    let storage = Storage::open(data.path(), Some(legacy.path())).unwrap();
    assert_eq!(storage.warnings().len(), 1);
    assert!(storage.warnings()[0].contains("strategy-notes.json"));
    drop(storage);

    let fixed = serde_json::to_string(&NoteBook {
        notes: vec![note(9, "Fixed")],
    })
    .unwrap();
    std::fs::write(legacy.path().join(legacy::NOTES), fixed).unwrap();
    let storage = Storage::open(data.path(), Some(legacy.path())).unwrap();
    assert!(storage.warnings().is_empty());
    assert_eq!(storage.notes().unwrap().notes.len(), 1);
}

#[test]
fn newer_schema_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    drop(Storage::open(dir.path(), None).unwrap());
    let path = dir.path().join(FILE);
    let runtime = Runtime::new().unwrap();
    runtime
        .run({
            let path = path.clone();
            async move {
                let pool = connect(&path).await?;
                sqlx::query(
                    "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
                     VALUES (99, 'future', 1, x'00', 0)",
                )
                .execute(&pool)
                .await?;
                pool.close().await;
                Ok(())
            }
        })
        .unwrap();
    let error = Storage::open(dir.path(), None).err().unwrap();
    let message = format!("{error:#}");
    assert!(message.contains("newer veyveytool"), "{message}");
    assert!(message.contains("schema 99"), "{message}");
}

#[test]
fn backup_is_a_consistent_copy() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    storage.notes().unwrap();
    storage
        .save_notes(&NoteBook {
            notes: vec![note(1, "Margit")],
        })
        .unwrap();
    let target = dir.path().join("copy.sqlite");
    storage.backup(&target).unwrap();
    assert!(storage.backup(&target).is_err(), "never overwrites");
    let copy = tempfile::tempdir().unwrap();
    std::fs::copy(&target, copy.path().join(FILE)).unwrap();
    let restored = Storage::open(copy.path(), None).unwrap();
    assert_eq!(restored.notes().unwrap().notes, vec![note(1, "Margit")]);
}

#[test]
fn a_database_can_be_copied_while_it_is_open() {
    let book = |title| NoteBook {
        notes: vec![note(1, title)],
    };
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(&dir.path().join("own"), None).unwrap();
    storage.notes().unwrap();
    storage.save_notes(&book("Margit")).unwrap();

    let target = dir.path().join("copy").join(FILE);
    std::fs::create_dir(dir.path().join("copy")).unwrap();
    copy_database(storage.path(), &target).unwrap();
    storage.save_notes(&book("Morgott")).unwrap();

    let copy = Storage::open(&dir.path().join("copy"), None).unwrap();
    assert_eq!(copy.notes().unwrap().notes, book("Margit").notes);
}

#[test]
fn works_from_inside_another_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let path = dir.path().to_path_buf();
    let count = runtime.block_on(async move {
        let storage = Storage::open(&path, None).unwrap();
        storage.notes().unwrap().notes.len()
    });
    assert_eq!(count, 0);
}

#[test]
fn damaged_database_is_not_recreated() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(
        &path,
        b"definitely not a database, but long enough to look like one",
    )
    .unwrap();
    assert!(Storage::open(dir.path(), None).is_err());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"definitely not a database, but long enough to look like one"
    );
}

/// Writes a note like a version that only knew the first tables.
async fn old_note(conn: &mut sqlx::SqliteConnection) -> Result<()> {
    sqlx::query(
        "INSERT INTO note (id, game, title, body, updated) VALUES (1, 'er', 'Margit', 'Roll left', 0)",
    )
    .execute(conn)
    .await?;
    Ok(())
}

#[test]
fn upgrading_backs_up_first() {
    static FIRST: &[(i64, &str, &str)] = &[MIGRATIONS[0]];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let runtime = Runtime::new().unwrap();
    // A database written by 0.2.0 (schema 1) with one note.
    runtime
        .run({
            let path = path.clone();
            async move {
                let pool = connect(&path).await?;
                migrate(&pool, &path, FIRST).await?;
                let mut conn = pool.acquire().await?;
                old_note(&mut conn).await?;
                drop(conn);
                pool.close().await;
                Ok(())
            }
        })
        .unwrap();
    assert!(
        !dir.path().join("backups").exists(),
        "a new database needs no backup"
    );
    drop(Storage::open(dir.path(), None).unwrap());
    // Nothing pending: no second backup.
    let storage = Storage::open(dir.path(), None).unwrap();
    let notes = storage.notes().unwrap().notes;
    let bodies: Vec<_> = notes.iter().map(|note| (note.id, &*note.body)).collect();
    assert_eq!(bodies, [(1, "Roll left")]);
    assert!(storage.items(Collection::Workspace).unwrap().is_empty());
    let backups: Vec<_> = std::fs::read_dir(dir.path().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert!(backups[0].starts_with("data-schema1-"), "{backups:?}");
    // The backup is the old schema with the data.
    let backup = dir.path().join("backups").join(&backups[0]);
    let (versions, notes): (Vec<i64>, i64) = runtime
        .run(async move {
            let pool = connect(&backup).await?;
            let versions = applied_versions(&pool).await?;
            let notes = sqlx::query_scalar("SELECT COUNT(*) FROM note")
                .fetch_one(&pool)
                .await?;
            pool.close().await;
            Ok((versions, notes))
        })
        .unwrap();
    assert_eq!(versions, vec![1]);
    assert_eq!(notes, 1);
}

#[test]
fn a_database_from_a_windows_build_with_crlf_scripts_opens() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let crlf: Vec<_> = (MIGRATIONS[..6].iter())
        .map(|&(version, name, sql)| {
            let sql: &'static str = sql.replace('\n', "\r\n").leak();
            (version, name, sql)
        })
        .collect();
    let crlf: &'static [_] = crlf.leak();
    let runtime = Runtime::new().unwrap();
    runtime
        .run(async move {
            let pool = connect(&path).await?;
            migrate(&pool, &path, crlf).await?;
            let mut conn = pool.acquire().await?;
            old_note(&mut conn).await?;
            drop(conn);
            pool.close().await;
            Ok(())
        })
        .unwrap();
    for _ in 0..2 {
        let storage = Storage::open(dir.path(), None).unwrap();
        let notes = storage.notes().unwrap().notes;
        let bodies: Vec<_> = notes.iter().map(|note| (note.id, &*note.body)).collect();
        assert_eq!(bodies, [(1, "Roll left")]);
    }
}

#[test]
fn a_changed_script_is_still_refused() {
    static CHANGED: &[(i64, &str, &str)] = &[(1, "user data", "CREATE TABLE other (id);")];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let runtime = Runtime::new().unwrap();
    runtime
        .run(async move {
            let pool = connect(&path).await?;
            migrate(&pool, &path, CHANGED).await?;
            pool.close().await;
            Ok(())
        })
        .unwrap();
    assert!(Storage::open(dir.path(), None).is_err());
}

#[test]
fn items_round_trip_in_order_and_diff() {
    let dir = tempfile::tempdir().unwrap();
    let app = Storage::open(dir.path(), None).unwrap();
    let other = Storage::open(dir.path(), None).unwrap();
    assert!(
        app.save_items(Collection::Workspace, &[]).is_err(),
        "load first"
    );
    assert!(app.items(Collection::Workspace).unwrap().is_empty());
    let item =
        |key: &str, name: &str| Item::new(key, &serde_json::json!({ "name": name })).unwrap();
    let skipped = app
        .save_items(
            Collection::Workspace,
            &[item("2", "Boss"), item("1", "Route")],
        )
        .unwrap();
    assert!(skipped.is_empty());
    // Another process adds one; this process renames one and removes one.
    let mut theirs = other.items(Collection::Workspace).unwrap();
    assert_eq!(theirs, vec![item("2", "Boss"), item("1", "Route")]);
    theirs.push(item("3", "Theirs"));
    other.save_items(Collection::Workspace, &theirs).unwrap();
    app.save_items(Collection::Workspace, &[item("1", "Route 2")])
        .unwrap();
    let mut keys: Vec<_> = Storage::open(dir.path(), None)
        .unwrap()
        .items(Collection::Workspace)
        .unwrap();
    keys.sort_by(|a, b| a.key.cmp(&b.key));
    assert_eq!(keys, vec![item("1", "Route 2"), item("3", "Theirs")]);
    // Collections are separate.
    assert!(app.items(Collection::MapInstance).unwrap().is_empty());
    // A new item never replaces one another process stored under its key.
    app.items(Collection::MapInstance).unwrap();
    other.items(Collection::MapInstance).unwrap();
    other
        .save_items(Collection::MapInstance, &[item("1", "Other")])
        .unwrap();
    let skipped = app
        .save_items(
            Collection::MapInstance,
            &[item("1", "Mine"), item("2", "Also mine")],
        )
        .unwrap();
    assert_eq!(skipped, vec!["1".to_string()]);
    assert_eq!(
        app.items(Collection::MapInstance).unwrap(),
        vec![item("1", "Other"), item("2", "Also mine")]
    );
    // Duplicate keys and invalid JSON are refused.
    assert!(
        app.save_items(Collection::MapInstance, &[item("1", "a"), item("1", "b")])
            .is_err()
    );
    let bad = Item {
        key: "x".into(),
        data: "{".into(),
    };
    assert!(app.save_items(Collection::MapInstance, &[bad]).is_err());
}

#[test]
fn reordering_keeps_another_process_edit() {
    let dir = tempfile::tempdir().unwrap();
    let one = Storage::open(dir.path(), None).unwrap();
    let two = Storage::open(dir.path(), None).unwrap();
    let item =
        |key: &str, name: &str| Item::new(key, &serde_json::json!({ "name": name })).unwrap();
    one.items(Collection::Workspace).unwrap();
    one.save_items(Collection::Workspace, &[item("a", "A"), item("b", "B")])
        .unwrap();
    two.items(Collection::Workspace).unwrap();
    // One edits B; two deletes A, which moves B to the front.
    one.save_items(
        Collection::Workspace,
        &[item("a", "A"), item("b", "B edited")],
    )
    .unwrap();
    two.save_items(Collection::Workspace, &[item("b", "B")])
        .unwrap();
    let three = Storage::open(dir.path(), None).unwrap();
    assert_eq!(
        three.items(Collection::Workspace).unwrap(),
        vec![item("b", "B edited")]
    );
}

#[test]
fn editing_keeps_another_process_reorder() {
    let dir = tempfile::tempdir().unwrap();
    let one = Storage::open(dir.path(), None).unwrap();
    let two = Storage::open(dir.path(), None).unwrap();
    let item =
        |key: &str, name: &str| Item::new(key, &serde_json::json!({ "name": name })).unwrap();
    one.items(Collection::Workspace).unwrap();
    one.save_items(Collection::Workspace, &[item("1", "One"), item("2", "Two")])
        .unwrap();
    two.items(Collection::Workspace).unwrap();
    // One reorders; two renames workspace 2 without moving it.
    one.save_items(Collection::Workspace, &[item("2", "Two"), item("1", "One")])
        .unwrap();
    two.save_items(
        Collection::Workspace,
        &[item("1", "One"), item("2", "Two renamed")],
    )
    .unwrap();
    let three = Storage::open(dir.path(), None).unwrap();
    assert_eq!(
        three.items(Collection::Workspace).unwrap(),
        vec![item("2", "Two renamed"), item("1", "One")]
    );
}

#[test]
fn legacy_toml_lists_import_as_items() {
    let config = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let files = [
        (
            legacy::WORKSPACES,
            "next_id = 7\n[[entries]]\nid = 3\nname = \"Route\"\n[[entries]]\nid = 5\nname = \"Boss\"\n",
        ),
        (
            legacy::PRESETS,
            "[[entries]]\nkey = \"elden-ring/Combat\"\nname = \"a/b\"\nlayout = { kind = \"leaf\" }\n",
        ),
        (
            legacy::PANE_LAYOUTS,
            "[[entries]]\nkey = \"elden-ring-Combat\"\nlayout = { kind = \"leaf\" }\n",
        ),
        (
            legacy::MAP_INSTANCES,
            "next_id = 2\nactive = [{ game = \"elden-ring\", id = 2 }]\n[[entries]]\nid = 2\nname = \"Default\"\n",
        ),
        (legacy::BROWSER_LAYOUTS, "entries = 3\n"),
    ];
    for (file, text) in files {
        std::fs::write(config.path().join(file), text).unwrap();
    }
    let storage = Storage::open(data.path(), Some(config.path())).unwrap();
    let keys = |c| -> Vec<String> {
        storage
            .items(c)
            .unwrap()
            .into_iter()
            .map(|i| i.key)
            .collect()
    };
    assert_eq!(keys(Collection::Workspace), ["3", "5"]);
    assert_eq!(
        storage.items(Collection::WorkspaceState).unwrap(),
        vec![Item::new(STATE, &serde_json::json!({ "next_id": 7 })).unwrap()]
    );
    assert_eq!(
        keys(Collection::LayoutPreset),
        [preset_key("elden-ring/Combat", "a/b")]
    );
    assert_eq!(keys(Collection::PaneLayout), ["elden-ring-Combat"]);
    assert_eq!(keys(Collection::MapInstance), ["2"]);
    let state: serde_json::Value =
        serde_json::from_str(&storage.items(Collection::MapState).unwrap()[0].data).unwrap();
    assert_eq!(state["active"][0]["id"], 2);
    // The broken file is reported and retried; the others are done.
    assert_eq!(storage.warnings().len(), 1, "{:?}", storage.warnings());
    assert!(storage.warnings()[0].contains(legacy::BROWSER_LAYOUTS));
    drop(storage);
    std::fs::write(
        config.path().join(legacy::WORKSPACES),
        "[[entries]]\nid = 9\n",
    )
    .unwrap();
    std::fs::write(
        config.path().join(legacy::BROWSER_LAYOUTS),
        "[[entries]]\nkey = \"elden-ring-travel\"\nlayout = { kind = \"leaf\" }\n",
    )
    .unwrap();
    let storage = Storage::open(data.path(), Some(config.path())).unwrap();
    assert!(storage.warnings().is_empty());
    let keys = |c| -> Vec<String> {
        storage
            .items(c)
            .unwrap()
            .into_iter()
            .map(|i| i.key)
            .collect()
    };
    assert_eq!(keys(Collection::Workspace), ["3", "5"], "imported once");
    assert_eq!(keys(Collection::BrowserLayout), ["elden-ring-travel"]);
}

#[test]
fn legacy_list_with_duplicate_keys_is_not_imported() {
    let config = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join(legacy::WORKSPACES),
        "[[entries]]\nid = 1\n[[entries]]\nid = 1\n",
    )
    .unwrap();
    let storage = Storage::open(data.path(), Some(config.path())).unwrap();
    assert!(
        storage.warnings()[0].contains("share the key"),
        "{:?}",
        storage.warnings()
    );
    assert!(storage.items(Collection::Workspace).unwrap().is_empty());
}

#[test]
fn new_notes_never_overwrite_another_process_note_with_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let app = Storage::open(dir.path(), None).unwrap();
    let cli = Storage::open(dir.path(), None).unwrap();
    let mut mine = app.notes().unwrap();
    let mut theirs = cli.notes().unwrap();
    // Both create a note in the same second, so both pick id 100.
    theirs.notes.push(note(100, "CLI"));
    assert!(cli.save_notes(&theirs).unwrap().is_empty());
    mine.notes.push(note(100, "App"));
    let moved = app.save_notes(&mine).unwrap();
    assert_eq!(moved.len(), 1);
    let (old, new) = moved[0];
    assert_eq!(old, 100);
    assert_ne!(new, 100);

    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    let titles: Vec<_> = stored
        .notes
        .iter()
        .map(|n| (n.id, n.title.as_str()))
        .collect();
    assert_eq!(titles, vec![(100, "CLI"), (new, "App")]);
    assert_eq!(stored.notes[0].targets.len(), 4, "children kept");

    // The app follows the new id; its next edit lands on the new note only.
    mine.notes[0].id = new;
    mine.notes[0].body = "edited".into();
    assert!(app.save_notes(&mine).unwrap().is_empty());
    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    assert_eq!(stored.notes[0].body, note(100, "CLI").body);
    assert_eq!(stored.notes[1].body, "edited");
}

#[test]
fn replacement_ids_avoid_other_pending_notes() {
    let dir = tempfile::tempdir().unwrap();
    let app = Storage::open(dir.path(), None).unwrap();
    let cli = Storage::open(dir.path(), None).unwrap();
    let mut mine = app.notes().unwrap();
    let mut theirs = cli.notes().unwrap();
    theirs.notes.push(note(100, "CLI"));
    cli.save_notes(&theirs).unwrap();
    // Two pending app notes: A collides, B sits right after it.
    mine.notes.push(note(100, "A"));
    mine.notes.push(note(101, "B"));
    let moved = app.save_notes(&mine).unwrap();
    assert_eq!(moved.len(), 1);
    let (old, new) = moved[0];
    assert_eq!(old, 100);
    assert!(new != 100 && new != 101, "{new}");
    let stored = Storage::open(dir.path(), None).unwrap().notes().unwrap();
    let mut titles: Vec<_> = stored
        .notes
        .iter()
        .map(|n| (n.id, n.title.clone()))
        .collect();
    titles.sort();
    let mut expected = vec![
        (100, "CLI".to_string()),
        (101, "B".into()),
        (new, "A".into()),
    ];
    expected.sort();
    assert_eq!(titles, expected);
}

#[test]
fn saving_notes_needs_a_load_first() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    assert!(storage.save_notes(&NoteBook::default()).is_err());
}

#[test]
fn every_migration_file_is_applied_in_order() {
    let lists = [
        ("data", MIGRATIONS),
        ("fights", crate::fights::FIGHTS_MIGRATIONS),
        ("session", crate::session::SESSION_MIGRATIONS),
    ];
    for (folder, migrations) in lists {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("migrations")
            .join(folder);
        let mut files: Vec<_> = (std::fs::read_dir(folder).unwrap())
            .map(|file| file.unwrap().path())
            .collect();
        files.sort();
        let written: Vec<_> = (files.iter())
            .map(|file| std::fs::read_to_string(file).unwrap())
            .collect();
        let applied: Vec<_> = migrations.iter().map(|one| one.2).collect();
        assert_eq!(applied, written);
    }
}

#[test]
fn changed_migration_checksum_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    drop(Storage::open(dir.path(), None).unwrap());
    let path = dir.path().join(FILE);
    Runtime::new()
        .unwrap()
        .run({
            let path = path.clone();
            async move {
                let pool = connect(&path).await?;
                sqlx::query("UPDATE _sqlx_migrations SET checksum = x'00' WHERE version = 1")
                    .execute(&pool)
                    .await?;
                pool.close().await;
                Ok(())
            }
        })
        .unwrap();
    assert!(Storage::open(dir.path(), None).is_err());
}

#[test]
fn empty_function_scope_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    let mut book = storage.labels().unwrap();
    let mut entry = label("l1", "timer");
    entry.key.function = Some(String::new());
    book.entries.push(entry);
    assert!(storage.save_labels(&book).is_err());
}

#[test]
fn legacy_notes_with_duplicate_ids_are_not_imported() {
    let data = tempfile::tempdir().unwrap();
    let legacy = tempfile::tempdir().unwrap();
    let json = serde_json::to_string(&NoteBook {
        notes: vec![note(5, "One"), note(5, "Two")],
    })
    .unwrap();
    std::fs::write(legacy.path().join(legacy::NOTES), json).unwrap();
    let storage = Storage::open(data.path(), Some(legacy.path())).unwrap();
    assert_eq!(storage.warnings().len(), 1);
    assert!(
        storage.warnings()[0].contains("share the id 5"),
        "{:?}",
        storage.warnings()
    );
    assert!(storage.notes().unwrap().notes.is_empty());
}

#[test]
fn session_values_round_trip_and_import_once() {
    let config = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        config.path().join("detached-panes.toml"),
        "[[windows]]\ngame = \"elden-ring\"\nwidth = 480.0\n",
    )
    .unwrap();
    let session = Session::open(data.path(), Some(config.path())).unwrap();
    let windows: serde_json::Value = session.load("detached-panes").unwrap().unwrap();
    assert_eq!(windows["windows"][0]["width"], 480.0);
    session
        .set("detached-panes", &serde_json::json!({ "windows": [] }))
        .unwrap();
    session
        .set("canvas-cameras", &serde_json::json!({ "3": [1.0, 2.0] }))
        .unwrap();
    drop(session);
    // Imported once: the saved value wins over the file on the next start.
    let session = Session::open(data.path(), Some(config.path())).unwrap();
    let windows: serde_json::Value = session.load("detached-panes").unwrap().unwrap();
    assert_eq!(windows["windows"], serde_json::json!([]));
    assert!(session.get("missing").unwrap().is_none());
    assert!(session.warnings().is_empty());
}

#[test]
fn damaged_session_is_set_aside_and_recreated() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(
        data.path().join(SESSION_FILE),
        b"not a database at all, sorry",
    )
    .unwrap();
    let session = Session::open(data.path(), None).unwrap();
    assert_eq!(session.warnings().len(), 1, "{:?}", session.warnings());
    session.set("k", &1).unwrap();
    let kept = std::fs::read_dir(data.path())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("broken")
        })
        .count();
    assert_eq!(kept, 1);
}

#[test]
fn a_session_with_a_damaged_page_is_set_aside() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join(SESSION_FILE);
    let session = Session::open(data.path(), None).unwrap();
    session.set("k", &"find this page").unwrap();
    let pool = session.pool.clone();
    (session.runtime)
        .run(async move {
            sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
                .execute(&pool)
                .await?;
            pool.close().await;
            Ok(())
        })
        .unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    let at = place_of(&bytes, b"find this page");
    let page = at - at % 4096;
    bytes[page..page + 4096].fill(0xff);
    std::fs::write(&path, bytes).unwrap();
    let session = Session::open(data.path(), None).unwrap();
    assert_eq!(session.warnings().len(), 1, "{:?}", session.warnings());
    assert_eq!(session.load::<String>("k").unwrap(), None);
}

#[cfg(windows)]
#[test]
fn a_damaged_session_that_is_still_open_is_set_aside_a_little_later() {
    use std::os::windows::fs::OpenOptionsExt;
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join(SESSION_FILE);
    std::fs::write(&path, "not a database, and long enough to be looked at").unwrap();
    // Others may read and write it, but not move it.
    let open = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1 | 2)
        .open(&path)
        .unwrap();
    let closer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        drop(open);
    });
    let session = Session::open(data.path(), None).unwrap();
    assert_eq!(session.warnings().len(), 1, "{:?}", session.warnings());
    closer.join().unwrap();
}

fn place_of(bytes: &[u8], text: &[u8]) -> usize {
    (bytes.windows(text.len()))
        .position(|window| window == text)
        .unwrap()
}

#[test]
fn a_session_that_only_cannot_be_opened_stays_where_it_is() {
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(data.path().join(SESSION_FILE)).unwrap();
    assert!(Session::open(data.path(), None).is_err());
    let left: Vec<_> = std::fs::read_dir(data.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [SESSION_FILE]);
}

#[test]
fn event_history_appends_prunes_and_clears_per_game() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    let row = |i: u32| EventRow {
        at_ms: 1_700_000_000_000 + i64::from(i),
        flag: 11_010_000 + i % 3,
        state: i.is_multiple_of(2),
    };
    let rows: Vec<EventRow> = (0..10).map(row).collect();
    storage.append_events("elden-ring", &rows).unwrap();
    storage.append_events("dark-souls-1", &[row(99)]).unwrap();
    assert_eq!(storage.events("elden-ring", 100).unwrap(), rows);
    assert_eq!(
        storage.events("elden-ring", 3).unwrap(),
        rows[7..].to_vec(),
        "newest, oldest first"
    );
    storage.exclude_event("elden-ring", 11_010_000).unwrap();
    assert!(
        storage
            .events("elden-ring", 100)
            .unwrap()
            .iter()
            .all(|r| r.flag != 11_010_000)
    );
    storage.clear_events("elden-ring").unwrap();
    assert!(storage.events("elden-ring", 100).unwrap().is_empty());
    assert_eq!(storage.events("dark-souls-1", 100).unwrap(), vec![row(99)]);
}

#[test]
fn event_history_keeps_the_newest_rows() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    let rows: Vec<EventRow> = (0..EVENT_HISTORY_LIMIT as u32 + 25)
        .map(|i| EventRow {
            at_ms: i64::from(i),
            flag: i,
            state: true,
        })
        .collect();
    storage.append_events("elden-ring", &rows).unwrap();
    let kept = storage.events("elden-ring", usize::MAX).unwrap();
    assert_eq!(kept.len(), EVENT_HISTORY_LIMIT);
    assert_eq!(kept[0].flag, 25);
}

#[test]
fn session_cache_compresses_tracks_hits_and_replaces_stale_source() {
    let dir = tempfile::tempdir().unwrap();
    let session = Session::open(dir.path(), None).unwrap();
    // Highly compressible BHD5-like payload (64 KiB)
    let raw = vec![0x42u8; 65_536];
    let stored = session
        .cache_put("bhd5", "k1", "/games/er/Data0.bhd", &raw)
        .unwrap();
    assert!(
        stored > 0 && stored < raw.len() / 10,
        "expected deflate compression, got {stored}"
    );
    let got = session.cache_get("bhd5", "k1").unwrap().unwrap();
    assert_eq!(got, raw);
    let stats = session.cache_stats().unwrap();
    assert_eq!(stats.entries, 1);
    assert_eq!(stats.raw_bytes, raw.len() as u64);
    assert_eq!(stats.stored_bytes, stored as u64);
    assert_eq!(stats.hits, 2); // 1 initial put + 1 get

    // Updating the same source with a new key (e.g. game patch) evicts the old key automatically.
    session
        .cache_put("bhd5", "k2", "/games/er/Data0.bhd", &raw)
        .unwrap();
    assert!(session.cache_get("bhd5", "k1").unwrap().is_none());
    assert!(session.cache_get("bhd5", "k2").unwrap().is_some());
    assert_eq!(session.cache_stats().unwrap().entries, 1);
}

#[test]
fn pinned_entities_round_trip_per_game() {
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    assert!(storage.pinned_entities("elden-ring").unwrap().is_empty());
    storage
        .set_pinned_entity("elden-ring", "c2190:npc1:think2:Radagon", true)
        .unwrap();
    storage
        .set_pinned_entity("ds3", "c1410:npc1:think2:Iudex Gundyr", true)
        .unwrap();
    assert!(
        storage
            .pinned_entities("elden-ring")
            .unwrap()
            .contains("c2190:npc1:think2:Radagon")
    );
    assert_eq!(storage.pinned_entities("ds3").unwrap().len(), 1);
    storage
        .set_pinned_entity("elden-ring", "c2190:npc1:think2:Radagon", false)
        .unwrap();
    assert!(storage.pinned_entities("elden-ring").unwrap().is_empty());
}

#[test]
fn a_list_that_lost_an_entry_to_another_window_keeps_their_state() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Storage::open(dir.path(), None).unwrap();
    let (mine, theirs) = (open(), open());
    let list =
        |name: &str| serde_json::json!({ "entries": [{ "id": 1, "name": name }], "active": name });
    let load = |storage: &Storage| storage.load_list::<serde_json::Value>(&MAP_INSTANCES);
    load(&mine).unwrap();
    load(&theirs).unwrap();
    theirs.save_list(&MAP_INSTANCES, &list("theirs")).unwrap();
    assert!(mine.save_list(&MAP_INSTANCES, &list("mine")).is_err());
    assert_eq!(load(&open()).unwrap(), list("theirs"));
}

#[test]
fn a_state_that_another_window_saved_first_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Storage::open(dir.path(), None).unwrap();
    let (mine, theirs) = (open(), open());
    let list = |name: &str| serde_json::json!({ "entries": [], "active": name });
    for storage in [&mine, &theirs] {
        storage
            .load_list::<serde_json::Value>(&MAP_INSTANCES)
            .unwrap();
    }
    theirs.save_list(&MAP_INSTANCES, &list("theirs")).unwrap();
    assert!(mine.save_list(&MAP_INSTANCES, &list("mine")).is_err());
}
