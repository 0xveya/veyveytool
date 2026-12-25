//! Plays a made-up run on the overlay: `demo FOLDER [PORT] [feed name page style.json]...`
//! adds the given designs, then reads commands: a design's id chooses it,
//! `play`, `hit`, `next`, `time`, `end`, `none` and `reset` play, everything
//! else is an error.
use anyhow::{Context, Result};
use std::{io::BufRead, path::Path};
use veyveytool_stream::{Feed, Library, PORT, Row, Scene, Stream};

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let folder = args.first().context("where should the designs go?")?;
    let port = args.get(1).map_or(Ok(PORT), |port| port.parse())?;
    let stream = Stream::start(Library::new(folder), port)?;
    for design in args.get(2..).unwrap_or_default().chunks(4) {
        let [feed, name, page, style] = design else {
            anyhow::bail!("a design is a feed, a name, a page and its looks");
        };
        let feed = serde_json::from_value::<Feed>(feed.as_str().into())?;
        let page = Path::new(page);
        // HitCounterManager's lie in a folder of their own.
        let up = if feed == Feed::HitCounterManager {
            2
        } else {
            1
        };
        let folder = page
            .ancestors()
            .nth(up)
            .context("the page is in no folder")?;
        let style = serde_json::from_str(style)?;
        let design = stream
            .library()
            .add(name, feed, folder, page.strip_prefix(folder)?, style)?;
        println!("added {}", design.id);
    }
    let names = [
        ("Iudex Gundyr", "Cemetery of Ash"),
        ("Vordt of the Boreal Valley", "High Wall"),
        ("Dancer of the Boreal Valley", "High Wall"),
        ("Curse-rotted Greatwood", ""),
        ("Crystal Sage", "Road of Sacrifices"),
        ("Deacons of the Deep", "Road of Sacrifices"),
        ("Abyss Watchers", "Road of Sacrifices"),
        ("High Lord Wolnir", "Catacombs"),
        ("Old Demon King", "Catacombs"),
        ("Pontiff Sulyvahn", "Irithyll"),
        ("Aldrich, Devourer of Gods <3 & friends", "Irithyll"),
        ("Yhorm the Giant", "Irithyll"),
        ("Dragonslayer Armour", "Lothric Castle"),
        ("Lothric, Younger Prince", "Lothric Castle"),
        ("Nameless King", ""),
        ("Soul of Cinder", ""),
    ];
    let fresh = Scene {
        game: "Dark Souls III".into(),
        run: "All Bosses".into(),
        attempts: 41,
        splits: (names.iter().enumerate())
            .map(|(index, (name, group))| Row {
                name: (*name).into(),
                group: (*group).into(),
                best: Some([0, 1, 0, 0, 3, 2, 0][index % 7]),
                best_ms: 90_000,
                gold_ms: 80_000,
                ..Row::default()
            })
            .collect(),
        best_hits: Some(14),
        farthest: Some(3),
        is_running: true,
        ..Scene::default()
    };
    let mut scene = fresh.clone();
    stream.show(scene.clone());
    println!("{}", stream.address());
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let here = scene.at.min(scene.splits.len().saturating_sub(1));
        match line.trim() {
            "hit" => {
                scene.splits[here].hits += 1;
                scene.hits += 1;
            }
            "next" => {
                scene.splits[here].is_done = true;
                scene.at = here + 1;
            }
            "reset" => {
                scene = fresh.clone();
                scene.attempts += 1;
            }
            // Everything at once, to look at designs in the middle of a run.
            "play" => {
                for hits in [0, 1, 0, 2, 0, 1] {
                    let here = scene.at;
                    scene.splits[here].hits = hits;
                    scene.splits[here].ms = 61_000 + 23_000 * here as u64;
                    scene.hits += hits;
                    scene.time_ms += scene.splits[here].ms;
                    if here < 5 {
                        scene.splits[here].is_done = true;
                        scene.at += 1;
                    }
                }
                let best = scene.splits[..6].iter().filter_map(|row| row.best);
                scene.ahead_by = Some(i64::from(scene.hits) - i64::from(best.sum::<u32>()));
            }
            "end" => {
                for row in &mut scene.splits {
                    row.is_done = true;
                }
                scene.at = scene.splits.len();
            }
            "none" => scene.splits.clear(),
            "time" => {
                scene.splits[here].ms += 61_000;
                scene.time_ms += 61_000;
            }
            design if stream.library().get(design).is_ok() => stream.choose(design),
            other => println!("{other}?"),
        }
        stream.show(scene.clone());
        println!(
            "{} open, {} hits, at {}",
            stream.connected(),
            scene.hits,
            scene.at
        );
    }
    Ok(())
}
