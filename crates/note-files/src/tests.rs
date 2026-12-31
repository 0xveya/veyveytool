use super::*;
use std::{fs, io::Write};
use veyveytool_notes::{Media, NoteBook, Target};
use veyveytool_storage::Storage;
use zip::{ZipWriter, write::SimpleFileOptions};

fn example() -> Library {
    let mut book = NoteBook::default();
    let id = book.create(
        "er",
        "Margit",
        vec![Target::Attack {
            chr: 2130,
            animation: 3000,
        }],
    );
    book.edit(id, |n| {
        n.body = "## Roll\r\n[[attack:3000]]\n\n<!-- vey: literal -->\n\n".into();
        n.tags = vec!["phase one".into()];
        n.media.push(Media::Video {
            source: "https://youtu.be/example".into(),
            start: 47,
            caption: "Dodge".into(),
        });
        n.media.push(Media::Image {
            path: "frame.png".into(),
            caption: "Frame".into(),
        });
    });
    let mut run = Run::new("Any%", ["Gate", "Roof", "End"].map(str::to_owned));
    run.game = "elden-ring".into();
    run.splits[0].group = "Castle".into();
    run.splits[1].group = "Castle".into();
    run.splits[0].flag = Some(42);
    run.splits[0].note = "### My own heading\n\n[[attack:3000]]".into();
    run.splits[0]
        .links
        .push(serde_json::from_str(r#"{"kind":"boss","id":"2130","name":"Margit"}"#).unwrap());
    Library {
        notes: book.notes,
        runs: vec![run],
        ..Default::default()
    }
}

#[test]
fn export_import_export_is_identical_including_the_archive() -> Result<()> {
    for ext in ["md", "veynote"] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = Storage::open(root, None)?;
        fs::write(
            root.join("frame.png"),
            include_bytes!("../../../assets/app-icon-256.png"),
        )?;
        let first = root.join(format!("first.{ext}"));
        let second = root.join(format!("second.{ext}"));
        let mut doc = example().document();
        doc.records
            .push(Record::plain("notes.md", "Notes", None, "α\n".into()));
        doc.records.push(Record::Map {
            id: 7,
            name: "Route".into(),
            game: GameEdition::EldenRing,
            target: AnnotationTarget::Destination {
                game: GameEdition::EldenRing,
                destination_id: "gate".into(),
            },
            label: "Gate".into(),
            text: "Ride".into(),
        });
        let warnings = write(&first, doc, &[root.into()])?;
        assert_eq!(warnings.is_empty(), ext == "veynote");
        if ext == "md" {
            let md = fs::read_to_string(&first)?;
            for text in [
                "## Castle",
                "### Roof",
                "[[boss:2130|Margit]]",
                "?t=47",
                "[[attack:c2130:3000]]",
            ] {
                assert!(md.contains(text));
            }
        }
        let plan = Plan::new(db.note_rows()?, read(&first, None, false)?)?;
        assert_eq!(plan.rows.len(), 4);
        let media = root.join("media");
        plan.apply(Choice::Mine, &db, &media)?;
        let stored = Library::from_rows(db.note_rows()?)?;
        write(&second, stored.document(), &[media])?;
        if ext == "md" {
            assert_eq!(fs::read_to_string(&first)?, fs::read_to_string(&second)?);
        }
        assert!(fs::read(first)? == fs::read(second)?);
        assert!(db.undo_note_import()?.notes.is_empty());
    }
    Ok(())
}

#[test]
fn edited_markdown_and_local_conflicts_have_one_undo() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = Storage::open(dir.path(), None)?;
    let path = dir.path().join("route.md");
    let run = example().runs.remove(0);
    let lib = Library {
        runs: vec![run.clone()],
        ..Default::default()
    };
    write(&path, lib.document(), &[])?;
    let plan = || Plan::new(db.note_rows()?, read(&path, None, false)?);
    let apply = |choice| plan()?.apply(choice, &db, dir.path());
    apply(Choice::Mine)?;
    assert_eq!(plan()?.rows[0].0, State::Same);
    let old = fs::read_to_string(&path)?;
    fs::write(&path, old.replace("### Roof", "### Wall"))?;
    assert_eq!(plan()?.rows[0].0, State::Changed);
    assert!(apply(Choice::Mine).is_err());
    assert_eq!(apply(Choice::Theirs)?.runs[0].splits[1].name, "Wall");
    fs::write(&path, old.replace("### Roof", "### Tower"))?;
    assert_eq!(plan()?.rows[0].0, State::Conflict);
    assert_eq!(apply(Choice::Both)?.runs.len(), 2);
    assert_eq!(db.undo_note_import()?.runs.len(), 1);
    Ok(())
}

#[test]
fn obsidian_folder_and_run_written_by_hand() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("Bosses"))?;
    fs::write(
        root.join("Bosses/Cleric.md"),
        "# Fight\n![[roll.png]]\n[[Bridge]]",
    )?;
    fs::write(
        root.join("roll.png"),
        include_bytes!("../../../assets/app-icon-256.png"),
    )?;
    fs::write(
        root.join("Bridge.md"),
        "![web](https://example.invalid/x.png)",
    )?;
    let doc = read(root, Some("bb"), false)?;
    assert_eq!(doc.images.len(), 1);
    assert_eq!(doc.records.len(), 2);
    assert_eq!(doc.warnings.len(), 1);
    let path = root.join("run.md");
    fs::write(
        &path,
        "# Route\n## Village\n### Gate\n[[Majula]]\n```\n### ignored\n```\n### Boss\nParry",
    )?;
    let doc = read(&path, Some("ds2"), true)?;
    let Record::Run { run } = &doc.records[0] else {
        panic!()
    };
    assert_eq!(run.splits.len(), 2);
    assert_eq!(run.splits[1].group, "Village");
    assert_eq!(run.splits[1].note, "Parry");
    Ok(())
}

#[test]
fn hostile_paths_links_and_sizes_are_refused() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("bad.veynote");
    for name in [
        "../bad.md",
        "/bad.md",
        "C:\\bad.md",
        "images/../../bad.md",
        "link",
    ] {
        let mut zip = ZipWriter::new(fs::File::create(&file)?);
        let options = SimpleFileOptions::default();
        if name == "link" {
            zip.add_symlink(name, "outside", options)?;
        } else {
            zip.start_file(name, options)?;
            zip.write_all(b"Bad")?;
        }
        zip.finish()?;
        assert!(read(&file, None, false).is_err());
    }
    fs::File::create(&file)?.set_len(65 * 1024 * 1024)?;
    assert!(read(&file, None, false).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../outside", root.join("link.md"))?;
        fs::remove_file(file)?;
        assert!(read(root, None, false).is_err());
    }
    Ok(())
}

#[test]
fn template_ungrouped_run_legacy_json_and_marker_in_title() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();

    // Blank template export -> fill in -> import as run.
    let template = root.join("blank.md");
    let mut doc = Document::default();
    doc.select(&Selection::Template)?;
    write(&template, doc, &[])?;
    let filled = fs::read_to_string(&template)?
        .replace("game: ", "game: er")
        .replace("### Split", "### Margit\n\nRoll right.");
    fs::write(&template, filled)?;
    let parsed = read(&template, None, false)?;
    let Record::Run { run } = &parsed.records[0] else {
        panic!("expected run");
    };
    assert_eq!(run.game, "elden-ring");
    assert_eq!(run.splits.len(), 1);
    assert_eq!(run.splits[0].name, "Margit");
    assert_eq!(run.splits[0].note, "Roll right.");

    // Ungrouped hand-written run uses ## for splits.
    let simple = root.join("simple.md");
    fs::write(
        &simple,
        "# Any%\n\n## Asylum\nPlunge\n\n## Gargoyles\nPine resin\n",
    )?;
    let parsed = read(&simple, Some("dsr"), true)?;
    let Record::Run { run } = &parsed.records[0] else {
        panic!("expected run");
    };
    assert_eq!(run.game, "dark-souls-1");
    assert_eq!(run.splits.len(), 2);
    assert!(run.splits[0].group.is_empty());
    assert_eq!(run.splits[1].name, "Gargoyles");

    // Title containing our marker prefix round-trips cleanly.
    let mut book = NoteBook::default();
    let id = book.create("er", "Watch <!-- vey: tricky -->", vec![]);
    book.edit(id, |n| n.body = "Body".into());
    let marked = root.join("marked.md");
    let lib = Library {
        notes: book.notes,
        ..Default::default()
    };
    write(&marked, lib.document(), &[])?;
    let re = read(&marked, None, false)?;
    assert_eq!(re.records[0].title(), "Watch <!-- vey: tricky -->");

    // Legacy JSON bundle with local video warns and strips local path.
    let legacy = root.join("old.json");
    fs::write(
        &legacy,
        r#"{"format":"veyveytool-notes","version":2,"notes":[{"game":"er","id":9,"title":"Legacy","body":"Hi","media":[{"kind":"video","source":"/home/user/secret.mp4","start":12}]}]}"#,
    )?;
    let parsed = read(&legacy, None, false)?;
    assert_eq!(parsed.records.len(), 1);
    assert!(parsed.warnings.iter().any(|w| w.contains("secret.mp4")));
    let Record::Strategy { note } = &parsed.records[0] else {
        panic!("expected strategy note");
    };
    assert!(matches!(
        &note.media[0],
        Media::Video { source, start: 12, .. } if source == "missing:secret.mp4"
    ));

    // Deflated zip bomb exceeding MAX_TEXT for a single entry is refused.
    let bomb = root.join("bomb.veynote");
    let mut zip = ZipWriter::new(fs::File::create(&bomb)?);
    let deflated =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("Notes.md", deflated)?;
    zip.write_all(&vec![b'a'; MAX_TEXT + 64])?;
    zip.finish()?;
    assert!(read(&bomb, None, false).is_err());

    Ok(())
}

#[test]
fn text_edited_elsewhere_keeps_the_pictures_and_videos_that_are_here() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = Storage::open(root, None)?;
    let picture = include_bytes!("../../../assets/app-icon-256.png");
    fs::write(root.join("frame.png"), picture)?;
    let mut lib = example();
    let note = &mut lib.notes[0];
    note.body = "Roll ![x](images/img-1.png)".into();
    note.media.push(Media::Video {
        source: "/videos/run.mp4".into(),
        start: 3,
        caption: String::new(),
    });
    let media = note.media.clone();
    let mut book = db.notes()?;
    book.notes.clone_from(&lib.notes);
    db.save_notes(&book)?;
    let path = root.join("notes.md");
    let mut doc = lib.document();
    doc.records.truncate(1);
    write(&path, doc, &[root.into()])?;
    let plan = || Plan::new(db.note_rows()?, read(&path, None, false)?);
    assert_eq!(plan()?.rows[0].0, State::Same);
    assert!(plan()?.warnings().is_empty());

    // As editors save it: without the empty lines at the end.
    let text = fs::read_to_string(&path)?.replace("Roll ", "Jump ");
    fs::write(&path, format!("{}\n", text.trim_end()))?;
    let after = plan()?.apply(Choice::Theirs, &db, root)?;
    assert_eq!(after.notes[0].body, "Jump ![x](images/img-1.png)");
    assert_eq!(after.notes[0].media, media);
    Ok(())
}
