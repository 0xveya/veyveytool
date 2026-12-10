use super::*;
use veyveytool_labels::{Entry, Key, Kind};
use veyveytool_notes::{Media, Note, NoteBook, Target};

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
        updated: 1_700_000_000,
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
    assert_eq!(storage.labels().unwrap().entries, vec![label("l1", "timer")]);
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
    std::fs::write(&path, b"definitely not a database, but long enough to look like one").unwrap();
    assert!(Storage::open(dir.path(), None).is_err());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"definitely not a database, but long enough to look like one"
    );
}

#[test]
fn upgrading_backs_up_first() {
    static NEXT: &[(i64, &str, &str)] = &[
        MIGRATIONS[0],
        (2, "test column", "ALTER TABLE note ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let storage = Storage::open(dir.path(), None).unwrap();
    storage.notes().unwrap();
    storage
        .save_notes(&NoteBook {
            notes: vec![note(1, "Margit")],
        })
        .unwrap();
    drop(storage);
    let path = dir.path().join(FILE);
    let runtime = Runtime::new().unwrap();
    runtime
        .run({
            let path = path.clone();
            async move {
                let pool = connect(&path).await?;
                migrate(&pool, &path, NEXT).await?;
                // Nothing pending: no second backup.
                migrate(&pool, &path, NEXT).await?;
                pool.close().await;
                Ok(())
            }
        })
        .unwrap();
    let backups: Vec<_> = std::fs::read_dir(dir.path().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(backups.len(), 1, "{backups:?}");
    assert!(backups[0].starts_with("data-schema1-"), "{backups:?}");
    // The backup is the old schema with the data.
    let restore = tempfile::tempdir().unwrap();
    std::fs::copy(
        dir.path().join("backups").join(&backups[0]),
        restore.path().join(FILE),
    )
    .unwrap();
    let old = Storage::open(restore.path(), None).unwrap();
    assert_eq!(old.notes().unwrap().notes, vec![note(1, "Margit")]);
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
    let titles: Vec<_> = stored.notes.iter().map(|n| (n.id, n.title.as_str())).collect();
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
    let mut titles: Vec<_> = stored.notes.iter().map(|n| (n.id, n.title.clone())).collect();
    titles.sort();
    let mut expected = vec![(100, "CLI".to_string()), (101, "B".into()), (new, "A".into())];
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
    assert!(storage.warnings()[0].contains("share the id 5"), "{:?}", storage.warnings());
    assert!(storage.notes().unwrap().notes.is_empty());
}
