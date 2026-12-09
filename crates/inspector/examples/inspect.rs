//! `inspect [game-dir|--installed] [enemy...]`: list bosses or load enemies.
use veyveytool_inspector::{Catalog, Title};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let games: Vec<(Title, std::path::PathBuf)> = match args.first().map(String::as_str) {
        Some("--installed") | None => Title::installed(),
        Some(dir) => vec![(Title::detect(dir.as_ref()).expect("game dir"), dir.into())],
    };
    for (title, dir) in games {
        let started = std::time::Instant::now();
        let catalog = match Catalog::open_as(title, &dir) {
            Ok(c) => c,
            Err(e) => {
                println!("{}: {e:#}", title.label());
                continue;
            }
        };
        let bosses: Vec<_> = catalog.enemies.iter().filter(|e| e.boss).collect();
        println!(
            "== {} ({}): {} encounters, {} bosses, opened in {:.2}s",
            title.label(),
            dir.display(),
            catalog.enemies.len(),
            bosses.len(),
            started.elapsed().as_secs_f64()
        );
        let wanted: Vec<&veyveytool_inspector::Enemy> = if args.len() > 1 {
            args[1..].iter().filter_map(|q| catalog.find(q)).collect()
        } else {
            bosses
        };
        for enemy in wanted {
            let t = std::time::Instant::now();
            match catalog.load_encounter(enemy.id) {
                Ok(data) => {
                    if std::env::var_os("DUMP").is_some() {
                        for script in &data.scripts {
                            for f in &script.functions {
                                println!(
                                    "---- {} {} attacks {:?}",
                                    script.file,
                                    f.name,
                                    f.attacks.iter().map(|a| a.animation).collect::<Vec<_>>()
                                );
                                if f.name.contains("Activate")
                                    || std::env::var("DUMP").ok().as_deref() == Some("all")
                                {
                                    println!(
                                        "{}",
                                        f.source().lines().take(60).collect::<Vec<_>>().join("\n")
                                    );
                                }
                            }
                        }
                    }
                    let acts: usize = data.scripts.iter().map(|s| s.acts.len()).sum();
                    let functions: usize = data.scripts.iter().map(|s| s.functions.len()).sum();
                    let errors: Vec<_> = data
                        .scripts
                        .iter()
                        .filter_map(|s| s.error.clone())
                        .collect();
                    println!(
                        "  {:<44} scripts {:>2} fns {:>3} acts {:>2} attacks {:>2} anims {:>4}  {:.0}ms {}{}",
                        enemy.label(),
                        data.scripts.len(),
                        functions,
                        acts,
                        data.attacks().len(),
                        data.tae.as_ref().map_or(0, |t| t.animations.len()),
                        t.elapsed().as_secs_f64() * 1000.0,
                        errors
                            .first()
                            .map(|e| format!("ERR {e}"))
                            .unwrap_or_default(),
                        data.notes
                            .first()
                            .map(|n| format!(" ({n})"))
                            .unwrap_or_default()
                    );
                }
                Err(e) => println!("  {:<44} ERROR {e:#}", enemy.label()),
            }
        }
    }
    Ok(())
}
