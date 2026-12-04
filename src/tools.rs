//! Command-line access to the inspector and strategy notes.
#![cfg(feature = "inspector")]
use anyhow::{Context, Result};
use clap::{Args, Subcommand};
use std::path::PathBuf;
use veyveytool_inspector::{Catalog, Title};

#[derive(Args)]
pub struct Inspect {
    /// Game: dsr, ds2, ds3, sekiro, er (or a game folder).
    pub game: String,
    /// Boss or enemy: model id (`c2240`) or part of a name. Omit to list.
    pub enemy: Option<String>,
    /// List every model, not only bosses.
    #[arg(long)]
    pub all: bool,
    /// Print pseudo-Lua for every AI function.
    #[arg(long)]
    pub source: bool,
    /// Print the events of one animation (e.g. 3000).
    #[arg(long)]
    pub animation: Option<u64>,
    /// Machine-readable output.
    #[arg(long)]
    pub json: bool,
    /// Load every boss (or every model with --all) like the app does: AI,
    /// fight odds, 3D model, textures, an attack animation and its
    /// hitboxes; print one line each and a summary.
    #[arg(long)]
    pub check: bool,
    /// Print the fight tree (phases, sides, distances, acts) of every
    /// battle script, as the app's flowchart shows it.
    #[arg(long)]
    pub tree: bool,
}

#[derive(Subcommand)]
pub enum NotesAction {
    /// Write notes (one game, or all) to a JSON bundle with images embedded.
    Export {
        #[arg(long)]
        game: Option<String>,
        output: PathBuf,
    },
    /// Merge a bundle written by `notes export` or the app.
    Import { input: PathBuf },
    /// Print notes for a game or boss.
    List { game: String, enemy: Option<String> },
}

/// Open the catalog of `game` (a short id or a folder).
pub fn catalog(game: &str) -> Result<Catalog> {
    let path = PathBuf::from(game);
    if path.is_dir() {
        return Catalog::open(&path);
    }
    let title = Title::from_short(game).with_context(|| format!("unknown game {game:?}"))?;
    let (_, dir) = Title::installed()
        .into_iter()
        .find(|(t, _)| *t == title)
        .with_context(|| format!("{} is not installed in a Steam library", title.label()))?;
    Catalog::open_as(title, &dir)
}

/// One boss through every loader; returns the line and whether it failed.
fn check_enemy(catalog: &Catalog, enemy: &veyveytool_inspector::Enemy) -> (String, bool) {
    let mut parts = vec![format!("{:<36}", enemy.label())];
    let mut failed = false;
    let data = match catalog.load(enemy.chr) {
        Ok(d) => d,
        Err(e) => return (format!("{} load error: {e:#}", parts[0]), true),
    };
    let errors = data.scripts.iter().filter(|s| s.error.is_some()).count();
    failed |= errors > 0;
    parts.push(format!(
        "scripts {} ({} errors)",
        data.scripts.len(),
        errors
    ));
    let fights: Vec<_> = data
        .scripts
        .iter()
        .map(|s| veyveytool_inspector::Fight::new(&s.functions))
        .filter(|f| f.has_activate())
        .collect();
    let odds = fights
        .first()
        .map(|f| {
            f.odds(&veyveytool_inspector::Situation::default())
                .acts
                .len()
        })
        .unwrap_or(0);
    parts.push(format!("fight acts@3m {odds}"));
    #[cfg(feature = "viewer3d")]
    match catalog.model(enemy.chr) {
        Ok(model) => {
            let textured = model.rig.textures.iter().filter(|t| t.is_some()).count();
            let anims = model.animation_ids().count();
            parts.push(format!(
                "model {}/{} textured, {} anims",
                textured,
                model.rig.flver.meshes.len(),
                anims
            ));
            // The first AI attack with a playable animation and its hits.
            let attacks = data.attacks();
            let anim = attacks
                .keys()
                .map(|a| u64::from(*a))
                .find(|a| model.has_animation(*a));
            if let Some(id) = anim {
                match model.animation(id) {
                    Ok(Some(a)) => {
                        let hits = data
                            .tae
                            .as_ref()
                            .and_then(|t| t.animations.iter().find(|x| x.id == id))
                            .map(|x| {
                                x.events
                                    .iter()
                                    .filter(|e| e.kind == 1)
                                    .filter_map(|e| e.param_i32(2))
                                    .filter_map(|j| model.behavior(j))
                                    .map(|b| match b {
                                        veyveytool_inspector::model::Behavior::Attack {
                                            hits,
                                            ..
                                        } => hits.len(),
                                        _ => 0,
                                    })
                                    .sum::<usize>()
                            })
                            .unwrap_or(0);
                        parts.push(format!("a{id} {:.1}s, {hits} hits", a.duration));
                    }
                    Ok(None) => parts.push(format!("a{id} empty")),
                    Err(e) => {
                        failed = true;
                        parts.push(format!("a{id} error: {e:#}"));
                    }
                }
            }
        }
        Err(e) => {
            // Human-type enemies are assembled from equipment parts and
            // have no chrbnd of their own.
            let parts_built = format!("{e:#}").contains("not found");
            failed |= catalog.title != Title::DarkSouls2Scholar && !parts_built;
            parts.push(if parts_built {
                "no model binder (built from equipment parts)".to_owned()
            } else {
                format!("model error: {e:#}")
            });
        }
    }
    (parts.join(" · "), failed)
}

pub fn inspect(args: Inspect) -> Result<()> {
    let catalog = catalog(&args.game)?;
    if args.check {
        let list: Vec<_> = catalog
            .enemies
            .iter()
            .filter(|e| args.all || e.boss)
            .cloned()
            .collect();
        let mut failures = 0;
        for enemy in &list {
            let (line, failed) = check_enemy(&catalog, enemy);
            failures += failed as usize;
            println!("{}{line}", if failed { "FAIL " } else { "ok   " });
        }
        println!(
            "{}: {} checked, {failures} failed",
            catalog.title.label(),
            list.len()
        );
        anyhow::ensure!(failures == 0, "{failures} enemies failed");
        return Ok(());
    }
    let Some(query) = args.enemy else {
        if args.json {
            println!("{}", serde_json::to_string_pretty(&catalog.enemies)?);
            return Ok(());
        }
        for enemy in catalog.enemies.iter().filter(|e| args.all || e.boss) {
            println!(
                "{}\t{}\t{}",
                enemy.model(),
                enemy.names.join(" / "),
                enemy
                    .battle_ids
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
        return Ok(());
    };
    let enemy = catalog
        .find(&query)
        .with_context(|| format!("no enemy matches {query:?}"))?;
    let data = catalog.load(enemy.chr)?;
    if args.json {
        println!("{}", serde_json::to_string_pretty(&data)?);
        return Ok(());
    }
    println!("{} · {}", catalog.title.label(), data.enemy.label());
    if args.tree {
        for script in &data.scripts {
            let fight = veyveytool_inspector::Fight::new(&script.functions);
            if !fight.has_activate() {
                continue;
            }
            let started = std::time::Instant::now();
            let tree = fight.tree(&veyveytool_inspector::Situation::default());
            println!(
                "\n{} ({:.2}s{})",
                script.file,
                started.elapsed().as_secs_f64(),
                if tree.incomplete { ", incomplete" } else { "" }
            );
            if let Some(act) = tree.opener {
                println!("Opens with Act {act:02}");
            }
            for state in &tree.states {
                if tree.states.len() > 1 {
                    println!("{}", state.label());
                }
                for phase in &state.phases {
                    println!("{}", phase.label());
                    for side in &phase.sides {
                        println!("  {} ({})", side.label(), side.degrees());
                        for range in &side.ranges {
                            let acts: Vec<String> = range
                                .acts
                                .iter()
                                .map(|(a, c)| format!("Act {a:02} {:.0}%", c * 100.0))
                                .collect();
                            println!("    {:<22} {}", range.label(), acts.join(" · "));
                        }
                    }
                }
            }
            for (act, node) in &tree.acts {
                let steps = node
                    .plan
                    .first()
                    .map(|o| {
                        o.steps
                            .iter()
                            .filter(|s| {
                                !matches!(s, veyveytool_inspector::fight::Step::SetFlag { .. })
                            })
                            .map(|s| s.describe())
                            .collect::<Vec<_>>()
                            .join(" → ")
                    })
                    .unwrap_or_default();
                let next: Vec<String> = node
                    .next
                    .iter()
                    .take(4)
                    .map(|(a, c)| format!("Act {a:02} {:.0}%", c * 100.0))
                    .collect();
                println!(
                    "  Act {act:02}: {steps}{}",
                    if next.is_empty() {
                        String::new()
                    } else {
                        format!("  then {}", next.join(" · "))
                    }
                );
            }
        }
        return Ok(());
    }
    for note in &data.notes {
        println!("  note: {note}");
    }
    for script in &data.scripts {
        println!(
            "\n{} (battle {}, {})",
            script.file, script.battle_id, script.binder
        );
        if let Some(error) = &script.error {
            println!("  error: {error}");
        }
        for act in &script.acts {
            let attacks: Vec<String> = act
                .attacks
                .iter()
                .map(|a| a.animation.to_string())
                .collect();
            println!(
                "  act {:>2}  {:<40} attacks {}",
                act.number,
                script.functions[act.function].name,
                attacks.join(", ")
            );
        }
        if args.source {
            for function in &script.functions {
                println!("\n{}", function.source());
            }
        }
    }
    if let Some(tae) = &data.tae {
        println!(
            "\n{} animations ({:?}) from {}",
            tae.animations.len(),
            tae.flavor,
            data.animations_from.as_deref().unwrap_or("?")
        );
        let attacks = data.attacks();
        for anim in &tae.animations {
            if args.animation.is_some_and(|a| a != anim.id) {
                continue;
            }
            let used = attacks.contains_key(&(anim.id as u32));
            if args.animation.is_none() && !used {
                continue;
            }
            println!(
                "  {} {:.2}s{}",
                anim.name(tae.flavor),
                anim.length(),
                if used { "  (AI attack)" } else { "" }
            );
            if args.animation.is_some() {
                for event in &anim.events {
                    let (label, category) = veyveytool_inspector::describe(event, tae.flavor);
                    println!(
                        "    f{:>4}-{:<4} {:<14} {label}",
                        (event.start * 30.0).round(),
                        if event.end > 1000.0 {
                            "∞".to_owned()
                        } else {
                            format!("{}", (event.end * 30.0).round())
                        },
                        category.label()
                    );
                }
            }
        }
    }
    Ok(())
}

pub fn notes_path() -> Result<(PathBuf, PathBuf)> {
    let dir = veyveytool_core::config::dir()?;
    Ok((dir.join("strategy-notes.json"), dir.join("notes-media")))
}

pub fn load_notes() -> Result<veyveytool_notes::NoteBook> {
    let (file, _) = notes_path()?;
    match std::fs::read_to_string(&file) {
        Ok(text) => serde_json::from_str(&text).with_context(|| format!("read {}", file.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e).with_context(|| format!("read {}", file.display())),
    }
}

pub fn save_notes(book: &veyveytool_notes::NoteBook) -> Result<()> {
    let (file, _) = notes_path()?;
    std::fs::create_dir_all(file.parent().context("config dir")?)?;
    let temp = file.with_extension("json.partial");
    std::fs::write(&temp, serde_json::to_string_pretty(book)?)?;
    std::fs::rename(&temp, &file)?;
    Ok(())
}

pub fn notes(action: NotesAction) -> Result<()> {
    let (_, media) = notes_path()?;
    let mut book = load_notes()?;
    match action {
        NotesAction::Export { game, output } => {
            let game = game.map(|g| {
                Title::from_short(&g)
                    .map(|t| t.short().to_owned())
                    .unwrap_or(g)
            });
            let ids: Vec<u64> = book
                .notes
                .iter()
                .filter(|n| game.as_ref().is_none_or(|g| &n.game == g))
                .map(|n| n.id)
                .collect();
            anyhow::ensure!(!ids.is_empty(), "no notes to export");
            let bundle = book.export(&ids, &media)?;
            std::fs::write(&output, bundle.to_json()?)?;
            println!(
                "exported {} notes ({} images) to {}",
                bundle.notes.len(),
                bundle.files.len(),
                output.display()
            );
        }
        NotesAction::Import { input } => {
            let bundle = veyveytool_notes::Bundle::from_json(&std::fs::read_to_string(&input)?)?;
            let changed = book.import(bundle, &media)?;
            save_notes(&book)?;
            println!("imported {changed} notes");
        }
        NotesAction::List { game, enemy } => {
            let short = Title::from_short(&game)
                .map(|t| t.short().to_owned())
                .unwrap_or(game.clone());
            let chr = match enemy {
                Some(q) => Some(
                    catalog(&game)?
                        .find(&q)
                        .with_context(|| format!("no enemy matches {q:?}"))?
                        .chr,
                ),
                None => None,
            };
            for note in book
                .notes
                .iter()
                .filter(|n| n.game == short && chr.is_none_or(|c| n.about_boss(c)))
            {
                println!(
                    "# {} ({})",
                    note.title,
                    note.targets
                        .iter()
                        .map(|t| t.label())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if !note.body.is_empty() {
                    println!("{}", note.body);
                }
                for media in &note.media {
                    match media {
                        veyveytool_notes::Media::Image { path, caption } => {
                            println!("  image: {path} {caption}")
                        }
                        veyveytool_notes::Media::Video { .. } => {
                            println!("  video: {}", media.video_url(None).unwrap_or_default())
                        }
                    }
                }
            }
        }
    }
    Ok(())
}
