//! `veyveytool saves`: the save organizer without the window, on the library
//! the Saves tab and bawa use.
use crate::route::GameArg;
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use veyveytool_saves::{
    EntryId, Node, Organizer, Parent, Position, View, default_state_dir,
    filter::Filter,
    games,
    import::{self, Source},
    is_v0,
    meta::Meta,
    quick::{self, Quick},
    tree::Tree,
};

#[derive(Args)]
pub struct Saves {
    /// The library to work on, instead of the one bawa uses.
    #[arg(long, global = true)]
    dir: Option<PathBuf>,
    /// The game, by its name in the library or like `dsr`; the active one if
    /// left out.
    // `--game` of the window's own options has another type, and clap would
    // mix the two up under one id.
    #[arg(long, global = true, id = "saves_game", value_name = "GAME")]
    game: Option<String>,
    #[command(subcommand)]
    action: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Show the games, the profiles and the saves of the active profile.
    List {
        #[arg(long)]
        json: bool,
        /// Only saves that match, like `#hitless boss:sif ng:0`.
        #[arg(long)]
        filter: Option<String>,
    },
    /// Load a save by its path in the profile, or the active save.
    Load { save: Option<String> },
    /// Load the save after the active one.
    Next,
    /// Load the save before the active one.
    Previous,
    /// Load the save for the next split of a run.
    NextSplit {
        /// The run's name; the one the active save is for if left out.
        run: Option<String>,
    },
    /// Load the save for the split before.
    PreviousSplit { run: Option<String> },
    /// Load any save of the profile.
    Random,
    /// Copy the game's save into the library.
    Import {
        /// Its name; the save file's own name if left out.
        name: Option<String>,
        /// The folder of the profile to put it in.
        #[arg(long)]
        folder: Option<String>,
    },
    /// Keep the game from saving over its save file, or let it again.
    ReadOnly { state: Option<OnOff> },
    /// Add a game, with its save file found or given.
    AddGame {
        name: String,
        #[arg(long)]
        save_file: Option<PathBuf>,
    },
    /// Show the saves other organizers have on this computer.
    Organizers,
    /// Copy the saves of other organizers, or of any folder, into the library.
    /// The originals stay as they are, and doing it again only adds new saves.
    Migrate {
        /// Folders to copy instead of every organizer found.
        folders: Vec<PathBuf>,
    },
    /// Upgrade a library of bawa 0.1, which can't read it anymore after that.
    Upgrade,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum OnOff {
    On,
    Off,
}

pub fn run(saves: Saves) -> Result<()> {
    let dir = match saves.dir {
        Some(dir) => dir,
        None => default_state_dir().context("no folder for app data")?,
    };
    match &saves.action {
        Action::Organizers => {
            for source in import::detect() {
                println!("{}", describe(&source));
            }
            return Ok(());
        }
        Action::Upgrade => {
            if !is_v0(&dir) {
                println!("{} is up to date", dir.display());
                return Ok(());
            }
            Organizer::open(&dir)?;
            println!(
                "Upgraded {}; bawa 0.1's state is kept in {}",
                dir.display(),
                dir.join(".bawa-0.1-backup").display()
            );
            return Ok(());
        }
        _ => {}
    }
    let mut organizer = quick::open(&dir)?;
    // The short names every other command takes, before the library's own.
    let game = saves.game.map(|name| {
        use clap::ValueEnum;
        GameArg::from_str(&name, true)
            .map_or(name, |game| crate::route::game_id(game.into()).to_owned())
    });
    if let Action::Migrate { folders } = saves.action {
        return migrate(&mut organizer, &folders, game.as_deref());
    }
    if let Action::AddGame { name, save_file } = saves.action {
        return add_game(&mut organizer, &name, save_file);
    }
    if let Some(game) = &game {
        quick::choose_game(&mut organizer, game)?;
    }
    let done = match saves.action {
        Action::List { json, filter } => {
            return list(&organizer.view(), json, &filter.unwrap_or_default());
        }
        Action::Load { save: None } => Quick::Load.run(&mut organizer, None)?.said,
        Action::Load { save: Some(path) } => {
            let save = entry(&organizer.view(), &path, false)?;
            format!("Loaded {}", organizer.load(save, true)?)
        }
        Action::Next => Quick::Next.run(&mut organizer, None)?.said,
        Action::Previous => Quick::Previous.run(&mut organizer, None)?.said,
        Action::NextSplit { run } => load_split(&mut organizer, run.as_deref(), 1)?,
        Action::PreviousSplit { run } => load_split(&mut organizer, run.as_deref(), -1)?,
        Action::Random => Quick::Random.run(&mut organizer, None)?.said,
        Action::ReadOnly { state } => {
            Quick::ReadOnly(state.map(|state| matches!(state, OnOff::On)))
                .run(&mut organizer, None)?
                .said
        }
        Action::Import { name, folder } => {
            let view = organizer.view();
            let folder = folder
                .map(|folder| entry(&view, &folder, true))
                .transpose()?;
            let parent = folder.and_then(|folder| view.position(folder));
            if let Some(name) = &name {
                let taken = |node: &Node| node.parent == parent && node.name == name.trim();
                ensure!(!view.nodes.iter().any(taken), "{name:?} is taken");
            }
            let at = folder.map(|folder| Position::Last(Parent::Folder(folder)));
            let save = organizer.import(at, Default::default(), true)?;
            if let Some(name) = name
                && let Err(error) = organizer.rename(save, &name)
            {
                let view = organizer.view();
                let kept = view.position(save).map(|at| view.path(at));
                return Err(error.context(format!(
                    "imported as {:?}, but couldn't name it {name:?}",
                    kept.unwrap_or_default()
                )));
            }
            let view = organizer.view();
            let path = view.position(save).map(|at| view.path(at));
            format!("Imported {}", path.unwrap_or_default())
        }
        Action::Organizers | Action::Upgrade | Action::Migrate { .. } | Action::AddGame { .. } => {
            unreachable!("handled above")
        }
    };
    println!("{done}");
    Ok(())
}

fn load_split(organizer: &mut Organizer, run: Option<&str>, step: isize) -> Result<String> {
    use veyveytool_core::saves;
    let order = match run {
        Some(name) => {
            let runs = saves::load_runs()?;
            let run = (runs.entries.iter())
                .find(|run| run.name.eq_ignore_ascii_case(name))
                .with_context(|| format!("no run is called {name:?}"))?;
            saves::order(run)
        }
        None => saves::active_order(organizer)?,
    };
    Ok(Quick::Split(step).run(organizer, Some(&order))?.said)
}

fn entry(view: &View, path: &str, folder: bool) -> Result<EntryId> {
    let kind = if folder { "folder" } else { "save" };
    let path = path.trim_matches('/');
    let mut found = (0..view.nodes.len())
        .filter(|&at| view.nodes[at].is_folder == folder && view.path(at) == path);
    if let Some(at) = found.next() {
        return Ok(view.nodes[at].id);
    }
    // A bare name is enough when there's one of it.
    let mut named = view
        .nodes
        .iter()
        .filter(|node| node.is_folder == folder && node.name == path);
    match (named.next(), named.next()) {
        (Some(node), None) => Ok(node.id),
        (Some(_), Some(_)) => bail!("more than one {kind} is named {path:?}; give its path"),
        _ => bail!("the profile has no {kind} {path:?}"),
    }
}

fn add_game(organizer: &mut Organizer, name: &str, save_file: Option<PathBuf>) -> Result<()> {
    let known = games::named(name);
    let file = match save_file {
        Some(file) => std::path::absolute(file)?,
        None => {
            let mut files = known
                .map(|known| known.save_files())
                .unwrap_or_default()
                .into_iter();
            match (files.next(), files.next()) {
                (Some(file), None) => file,
                (None, _) => bail!("no save file found for {name:?}; give it with --save-file"),
                (Some(first), Some(second)) => bail!(
                    "more than one save file; choose with --save-file:\n{}",
                    [first, second]
                        .into_iter()
                        .chain(files)
                        .map(|file| file.display().to_string())
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            }
        }
    };
    ensure!(file.is_file(), "{} is not a file", file.display());
    let name = known.map_or_else(|| name.to_owned(), |known| known.folder_name());
    organizer.create_game(&name, &file)?;
    println!("Added {name} with {}", file.display());
    Ok(())
}

fn migrate(organizer: &mut Organizer, folders: &[PathBuf], game: Option<&str>) -> Result<()> {
    let mut sources = import::detect();
    if !folders.is_empty() {
        let mut chosen = Vec::new();
        for folder in folders {
            chosen.extend(import::folder(&std::path::absolute(folder)?, &sources)?);
        }
        sources = chosen;
    }
    if let Some(game) = game {
        if folders.is_empty() {
            let known = games::named(game).with_context(|| format!("unknown game {game:?}"))?;
            sources.retain(|source| {
                games::named(&source.game).is_some_and(|other| other.name == known.name)
            });
        } else {
            // A game of the library, or one that's added for them.
            let name = match quick::choose_game(organizer, game) {
                Ok(()) => (organizer.view().game_row()).map(|row| row.name.clone()),
                Err(error) => match games::named(game) {
                    Some(known) => Some(known.name.to_owned()),
                    None => return Err(error),
                },
            };
            for source in &mut sources {
                source.set_game(name.as_deref().unwrap_or(game));
            }
        }
    }
    if sources.is_empty() {
        println!("No other organizer's saves found");
        return Ok(());
    }
    (sources.iter_mut()).for_each(|source| source.measure(organizer.dir()));
    let space: import::Space = sources.iter().filter_map(|source| source.space).sum();
    println!("Copying the saves {space}");
    let results = organizer.import_sources(&mut sources, &AtomicBool::new(false), |_, _| {})?;
    let mut failed = 0;
    for (source, result) in sources.iter().zip(results) {
        match result {
            Ok(done) => {
                println!(
                    "{}: {} copied, {} already there",
                    describe(source),
                    done.copied,
                    done.there
                );
                for file in &source.unread {
                    eprintln!("  couldn't read {}", file.display());
                }
                for (_, error) in &done.failed {
                    eprintln!("  {error}");
                }
                if !organizer.has_save_file(done.game) {
                    eprintln!("  its save file wasn't found; add it in the Saves tab");
                }
            }
            Err(error) => {
                failed += 1;
                eprintln!("{}: {error:#}", describe(source));
            }
        }
    }
    ensure!(
        failed == 0,
        "{failed} of {} couldn't be imported",
        sources.len()
    );
    Ok(())
}

fn describe(source: &Source) -> String {
    let game = if source.game.is_empty() {
        "unknown game"
    } else {
        &source.game
    };
    format!(
        "{} · {game} · {} saves in {} profiles · {}",
        source.organizer,
        source.saves(),
        source.profiles.len(),
        source.folder.display()
    ) + &(source.problem.as_ref()).map_or_else(String::new, |problem| format!(" · {problem}"))
}

fn list(view: &View, json: bool, filter: &str) -> Result<()> {
    let mut tree = Tree::default();
    tree.filter(view, Filter::parse(filter));
    let shown: Vec<_> = if tree.is_filtered() {
        tree.rows
    } else {
        (0..view.nodes.len()).collect()
    };
    if json {
        println!("{:#}", to_json(view, &shown));
        return Ok(());
    }
    for game in &view.games {
        let mark = if Some(game.id) == view.game { '*' } else { ' ' };
        println!("{mark} {}", game.name);
    }
    if let Some(file) = &view.save_file {
        let state = match view.read_only {
            Some(true) => " (read-only)",
            Some(false) => "",
            None => " (missing)",
        };
        println!("\nSave file: {}{state}", file.display());
    }
    if !view.profiles.is_empty() {
        println!("\nProfiles");
    }
    for profile in &view.profiles {
        let active = Some(profile.id) == view.profile;
        println!("{} {}", if active { '*' } else { ' ' }, profile.name);
    }
    if !shown.is_empty() {
        println!("\nSaves");
    }
    for node in shown.iter().map(|at| &view.nodes[*at]) {
        let active = Some(node.id) == view.active_save;
        let slash = if node.is_folder { "/" } else { "" };
        let mark = if active { '*' } else { ' ' };
        let indent = "  ".repeat(node.depth);
        let bound = node.meta.as_deref().map(bound).unwrap_or_default();
        println!("{mark} {indent}{}{slash}{bound}", node.name);
    }
    for problem in &view.problems {
        eprintln!("{problem}");
    }
    Ok(())
}

fn bound(meta: &Meta) -> String {
    let text = meta.text();
    if text.is_empty() {
        text
    } else {
        format!("  [{text}]")
    }
}

fn to_json(view: &View, shown: &[usize]) -> serde_json::Value {
    let path = |path: &Path| path.display().to_string();
    let saves: Vec<_> = (shown.iter())
        .map(|&at| {
            let node = &view.nodes[at];
            let meta = node.meta.as_deref().cloned().unwrap_or_default();
            serde_json::json!({
                "path": view.path(at),
                "folder": node.is_folder,
                "active": Some(node.id) == view.active_save,
                "note": meta.note,
                "links": meta.links,
                "fields": meta.fields().iter().map(|field| (field.key, field.value)).collect::<BTreeMap<_, _>>(),
                "tags": meta.tags,
                "runs": meta.runs,
                "snapshot": meta.snapshot,
            })
        })
        .collect();
    serde_json::json!({
        "library": path(&view.state_dir),
        "games": view.games.iter().map(|game| &game.name).collect::<Vec<_>>(),
        "game": view.game_row().map(|game| &game.name),
        "save_file": view.save_file.as_deref().map(path),
        "read_only": view.read_only,
        "profiles": view.profiles.iter().map(|profile| &profile.name).collect::<Vec<_>>(),
        "profile": view.profile_row().map(|profile| &profile.name),
        "entries": saves,
        "problems": view.problems,
    })
}
