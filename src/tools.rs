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

pub fn inspect(args: Inspect) -> Result<()> {
    let catalog = catalog(&args.game)?;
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
