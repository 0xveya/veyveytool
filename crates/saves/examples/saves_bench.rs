//! Times the organizer on a large library: `cargo run --release -p
//! veyveytool-saves --example saves_bench [saves]`. Works in a temporary folder.
use bawa_core::{Parent, Position};
use std::{fs, hint::black_box, time::Instant};
use veyveytool_saves::{Organizer, import, keys::Command, meta, quick, tree::Tree};

fn time<T>(name: &str, runs: u32, mut run: impl FnMut() -> T) {
    let mut times: Vec<_> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            black_box(run());
            start.elapsed()
        })
        .collect();
    times.sort();
    println!(
        "{name:<28} {:>10.3?}  worst {:.3?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
}

fn main() -> anyhow::Result<()> {
    let saves: usize = std::env::args().nth(1).map_or(5000, |n| n.parse().unwrap());
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("bawa");
    let live = dir.path().join("game/DRAKS0005.sl2");
    fs::create_dir_all(live.parent().unwrap())?;
    fs::write(&live, vec![7; 4 << 20])?;
    let mut organizer = Organizer::open(&state)?;
    organizer.create_game("DSR", &live)?;
    // Another organizer's folder: half the saves in one profile, 25 to a folder.
    let source = dir.path().join("other");
    for save in 0..saves {
        let profile = if save % 2 == 0 {
            "Any%"
        } else {
            ["All Bosses", "Practice"][save / 2 % 2]
        };
        let folder = source.join(profile).join(format!("Area {:03}", save / 50));
        fs::create_dir_all(&folder)?;
        fs::write(
            folder.join(format!("{save:04} Boss {}.sl2", save % 37)),
            format!("{save}"),
        )?;
    }
    fs::write(source.join("Any%/DRAKS0005.sl2"), "x")?;
    time("scan a folder", 5, || {
        import::folder(&source, &[]).map(|found| found[0].saves())
    });
    let mut found = import::folder(&source, &[])?.remove(0);
    found.game = "DSR".into();
    found.save_file = Some(live.clone());
    let import = |organizer: &mut Organizer| {
        organizer
            .import_source(&found, &false.into(), |_| {})
            .unwrap()
    };
    time("import all", 1, || import(&mut organizer));
    time("import all again", 3, || import(&mut organizer));
    let profile = organizer
        .view()
        .profiles
        .iter()
        .find(|p| p.name == "Any%")
        .unwrap()
        .id;
    organizer.set_profile(profile)?;
    let view = organizer.view();
    let entries: Vec<_> = view
        .nodes
        .iter()
        .filter(|n| !n.is_folder)
        .map(|n| n.id)
        .collect();
    println!(
        "{} saves, {} in the profile",
        view.finder.len(),
        entries.len()
    );
    time("link and note, per save", 300, {
        let mut next = entries.iter().cycle().step_by(3);
        let organizer = &mut organizer;
        move || {
            let link = meta::Link {
                kind: "place".into(),
                game: "dark-souls-1".into(),
                id: "boss.quelaag".into(),
                name: "Quelaag".into(),
            };
            organizer
                .update_metadata(*next.next().unwrap(), |map| {
                    meta::set_link(map, &link, true);
                    meta::set_note(map, "Go left, then [[Quelaag]].");
                })
                .unwrap()
        }
    });
    organizer.catch_up()?;
    organizer.take_changes();
    time("open", 5, || Organizer::open(&state).unwrap());
    time("hotkey: open", 5, || quick::open(&state).unwrap());
    time("view, nothing changed", 30, || organizer.view());
    let mut next = entries.iter().cycle();
    time("mark + view", 30, || {
        organizer.mark(*next.next().unwrap()).unwrap();
        organizer.take_changes();
        organizer.view()
    });
    time("note + view", 30, || {
        let entry = *next.next().unwrap();
        organizer
            .update_metadata(entry, |map| meta::set_note(map, "changed"))
            .unwrap();
        organizer.take_changes();
        organizer.view()
    });
    time("load + view", 10, || {
        organizer.load(*next.next().unwrap(), true).unwrap();
        organizer.take_changes();
        organizer.view()
    });
    let mut last = entries.iter().rev();
    time("move + view", 10, || {
        let entry = *last.next().unwrap();
        organizer
            .move_entries(vec![entry], Position::First(Parent::Profile(profile)))
            .unwrap();
        organizer.take_changes();
        organizer.view()
    });
    let view = organizer.view();
    let mut tree = Tree::default();
    tree.sync(&view);
    tree.navigate(&view, Command::OpenAllFolds);
    time("down", 3000, || tree.navigate(&view, Command::OnDown));
    time("search, no match", 100, || {
        tree.search(&view, "zzzz", None, false)
    });
    tree.marked.extend(entries.iter().take(30));
    time("targets of 30 marks", 100, || tree.targets(&view));
    Ok(())
}
