//! Command-line access to the inspector and strategy notes.
#![cfg(feature = "inspector")]
mod inspect;
#[cfg(feature = "viewer3d")]
mod render;

use anyhow::{Context, Result};
use clap::Subcommand;
pub use inspect::{Inspect, inspect};
use std::path::{Path, PathBuf};
use veyveytool_inspector::{Catalog, Title};

#[derive(Subcommand)]
pub enum NotesAction {
    /// Write one .md, .veynote (with images), or legacy .json bundle.
    Export {
        #[arg(long, conflicts_with_all=["note","workspace","run","template","maps","split"])]
        game: Option<String>,
        /// Model id, such as c2130.
        #[arg(long, requires = "game")]
        boss: Option<String>,
        #[arg(long, group = "selection")]
        note: Option<u64>,
        #[arg(long, group = "selection")]
        workspace: Option<u64>,
        #[arg(long, group = "selection")]
        maps: bool,
        /// Run name or key.
        #[arg(long, group = "selection")]
        run: Option<String>,
        #[arg(long, requires = "run")]
        split: Option<String>,
        #[arg(long, group = "selection")]
        template: bool,
        output: PathBuf,
    },
    /// Preview a file or folder. Writing requires --apply.
    Import {
        input: PathBuf,
        #[arg(long, conflicts_with = "apply")]
        dry_run: bool,
        #[arg(long)]
        apply: bool,
        #[arg(long, value_enum, default_value = "mine")]
        choose: Resolution,
        /// Read plain Markdown headings as a run.
        #[arg(long)]
        run: bool,
        /// Game for plain Markdown.
        #[arg(long)]
        game: Option<String>,
    },
    /// Undo the last import, unless the notes changed since.
    Undo,
    /// Print notes for a game or boss.
    List { game: String, enemy: Option<String> },
}

/// Open the catalog of `game` (a short id or a folder).
pub fn catalog(game: &str) -> Result<Catalog> {
    let path = PathBuf::from(game);
    if path.is_dir() {
        return Catalog::open(&path);
    }
    let mut title = Title::from_short(game).with_context(|| format!("unknown game {game:?}"))?;
    let config: veyveytool_inspector::InstallationConfig =
        veyveytool_core::config::load(crate::settings::INSTALLATIONS.file)?;
    anyhow::ensure!(
        config.version == 1,
        "Unsupported installations.toml version {}",
        config.version
    );
    title = config
        .active
        .get(if title == Title::DarkSoulsPtde {
            "dsr"
        } else {
            title.short()
        })
        .copied()
        .unwrap_or(title);
    let mut discovery = veyveytool_inspector::discover();
    config.merge(&mut discovery);
    let install = config.choose(&discovery, title)?;
    veyveytool_inspector::validate(title, &install.root)?;
    Catalog::open_as(title, &install.root)
}

/// The veyveytool data directory (exports go below it) and the notes'
/// managed media folder, where added images are copied.
pub fn notes_path() -> Result<(PathBuf, PathBuf)> {
    let dir = veyveytool_storage::data_dir()?;
    let media = dir.join("notes-media");
    Ok((dir, media))
}

/// Folders note images are looked up in: the managed one, then the config
/// folder's `notes-media` that earlier versions wrote (read only).
pub fn media_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = notes_path()
        .map(|(_, media)| vec![media])
        .unwrap_or_default();
    if let Ok(config) = veyveytool_core::config::dir() {
        dirs.push(config.join("notes-media"));
    }
    dirs
}

/// Where a note's image file is (see [`media_dirs`]).
pub fn resolve_media(path: &str) -> PathBuf {
    let dirs = media_dirs();
    let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
    veyveytool_notes::resolve_in(&refs, path)
}

/// Strategy notes from data.sqlite (call off the UI thread).
pub fn load_notes() -> Result<veyveytool_notes::NoteBook> {
    veyveytool_storage::global()?.notes()
}

/// Publish a complete Lua export without replacing any previous export.
#[cfg(feature = "inspector")]
pub fn save_lua(dir: &std::path::Path, battle: u32, text: &str) -> Result<PathBuf> {
    use std::io::Write as _;
    std::fs::create_dir_all(dir)?;
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(text.as_bytes())?;
    temporary.as_file().sync_all()?;
    for number in 1u64.. {
        let name = if number == 1 {
            format!("{battle}-battle.lua")
        } else {
            format!("{battle}-battle ({number}).lua")
        };
        let path = dir.join(name);
        match temporary.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temporary = error.file;
            }
            Err(error) => {
                return Err(error.error).with_context(|| format!("save {}", path.display()));
            }
        }
    }
    unreachable!("export suffix exhausted")
}

#[cfg(feature = "inspector")]
/// Returns the `(old, new)` ids of new notes stored under another id because
/// another process had taken theirs.
pub fn save_notes(book: &veyveytool_notes::NoteBook) -> Result<Vec<(u64, u64)>> {
    veyveytool_storage::global()?.save_notes(book)
}

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum Resolution {
    Mine,
    Theirs,
    Both,
}

pub fn notes(action: NotesAction) -> Result<()> {
    use veyveytool_note_files::{self as files, Choice, Plan, Selection};
    let storage = veyveytool_storage::global()?;
    match action {
        NotesAction::Export {
            game,
            boss,
            note,
            workspace,
            maps,
            run,
            split,
            template,
            output,
        } => {
            let selection = if let Some(game) = game {
                let game = Title::from_short(&game)
                    .map(|t| t.short().to_owned())
                    .unwrap_or(game);
                if let Some(boss) = boss {
                    Selection::Boss(
                        game,
                        boss.trim_start_matches('c')
                            .parse()
                            .context("Use a boss model id such as c2130")?,
                    )
                } else {
                    Selection::Game(game)
                }
            } else if let Some(id) = note {
                Selection::Note(id)
            } else if let Some(id) = workspace {
                Selection::Workspace(id)
            } else if maps {
                Selection::Maps(None)
            } else if let Some(key) = run {
                if let Some(split) = split {
                    Selection::Split(key, split)
                } else {
                    Selection::Run(key)
                }
            } else if template {
                Selection::Template
            } else {
                Selection::All
            };
            if output.extension().is_some_and(|ext| ext == "json") {
                anyhow::ensure!(
                    matches!(
                        selection,
                        Selection::All
                            | Selection::Game(_)
                            | Selection::Boss(_, _)
                            | Selection::Note(_)
                    ),
                    "JSON bundles only contain strategy notes"
                );
                let book = load_notes()?;
                let ids: Vec<_> = book
                    .notes
                    .iter()
                    .filter(|n| {
                        selection.matches(&files::Record::Strategy {
                            note: Box::new((*n).clone()),
                        })
                    })
                    .map(|n| n.id)
                    .collect();
                anyhow::ensure!(!ids.is_empty(), "No matching strategy notes");
                let dirs = media_dirs();
                let refs: Vec<_> = dirs.iter().map(PathBuf::as_path).collect();
                let mut bundle = book.export(&ids, &refs)?;
                bundle.labels = storage.labels()?;
                if let Selection::Game(game) | Selection::Boss(game, _) = selection {
                    bundle.labels.entries.retain(|entry| entry.key.game == game);
                }
                for image in &bundle.left_out {
                    eprintln!("Missing image: {image}");
                }
                use std::io::Write;
                std::fs::File::create_new(&output)?.write_all(bundle.to_json()?.as_bytes())?;
            } else {
                for warning in crate::note_files::export(&output, selection, None)? {
                    eprintln!("{warning}");
                }
            }
            println!("Exported {}", output.display());
        }
        NotesAction::Import {
            input,
            dry_run: _,
            apply,
            choose,
            run,
            game,
        } => {
            let incoming = files::read(&input, game.as_deref(), run)?;
            let plan = Plan::new(storage.note_rows()?, incoming)?;
            println!("{}", plan.summary());
            for (state, title) in &plan.rows {
                println!("{state:?}  {title}");
            }
            for warning in plan.warnings() {
                eprintln!("{warning}");
            }
            if apply {
                let choice = match choose {
                    Resolution::Mine => Choice::Mine,
                    Resolution::Theirs => Choice::Theirs,
                    Resolution::Both => Choice::Both,
                };
                plan.apply(choice, storage, &notes_path()?.1)?;
                println!("Imported. Undo with veyveytool notes undo");
            }
        }
        NotesAction::Undo => {
            storage.undo_note_import()?;
            println!("Undid note import");
        }
        NotesAction::List { game, enemy } => {
            let book = load_notes()?;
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
                    "# {} · {} ({})",
                    note.id,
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

#[cfg(all(test, feature = "inspector"))]
mod lua_export_tests {
    #[test]
    fn complete_exports_never_overwrite_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let first = super::save_lua(dir.path(), 410000, "return 1").unwrap();
        let second = super::save_lua(dir.path(), 410000, "return 2").unwrap();
        assert_eq!(first.file_name().unwrap(), "410000-battle.lua");
        assert_eq!(second.file_name().unwrap(), "410000-battle (2).lua");
        assert_eq!(std::fs::read_to_string(first).unwrap(), "return 1");
        assert_eq!(std::fs::read_to_string(second).unwrap(), "return 2");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
