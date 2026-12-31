use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use veyveytool_core::{
    launch::LaunchGame,
    mods,
    textures::{self, Change, Library},
};

#[derive(Args)]
pub struct Textures {
    #[command(subcommand)]
    action: Action,
    /// Print JSON.
    #[arg(long, global = true)]
    json: bool,
}

#[derive(Subcommand)]
enum Action {
    /// Match by picture name or specify a texture (file::name for one file).
    Replace {
        game: String,
        #[arg(required = true)]
        pictures: Vec<PathBuf>,
        #[arg(long = "as", value_name = "NAME")]
        name: Option<String>,
    },
    /// Show replaced textures, also those of the chosen mods.
    List { game: String },
    /// Remove a replacement by name or ID.
    Remove { game: String, name: String },
}

pub fn run(args: Textures) -> Result<()> {
    let json = args.json;
    let result = execute(args);
    if json && let Err(error) = &result {
        println!("{}", serde_json::json!({"error": format!("{error:#}")}));
    }
    result
}

fn execute(args: Textures) -> Result<()> {
    let id = match &args.action {
        Action::Replace { game, .. } | Action::List { game } | Action::Remove { game, .. } => game,
    };
    let game = LaunchGame::parse(id).with_context(|| format!("Unknown game {id}"))?;
    let store = textures::store(game)?;
    let mods = matches!(args.action, Action::List { .. })
        .then(|| textures::of_mods(game, &textures::files(game)?, &AtomicBool::new(false)))
        .transpose()?
        .unwrap_or_default();
    let library = match args.action {
        Action::List { .. } => store.load()?,
        Action::Remove { name, .. } => {
            let library = store.load()?;
            let mut matches = library
                .items
                .iter()
                .filter(|r| r.name.eq_ignore_ascii_case(&name) || r.id == name);
            let item = matches.next().context("No replacement with that name")?;
            ensure!(
                matches.next().is_none(),
                "Several replacements. Use the ID from list --json"
            );
            textures::apply(
                game,
                &textures::files(game)?,
                vec![Change::Remove(item.id.clone())],
            )?
        }
        Action::Replace { pictures, name, .. } => replace(game, pictures, name)?,
    };
    let folder = (!library.items.is_empty())
        .then(|| store.folder(&library))
        .transpose()?;
    let supported = mods::support(game) == mods::Support::Full;
    if args.json {
        println!(
            "{}",
            serde_json::json!({"game":game.id(), "folder":folder, "items":library.items,
            "loaded_on_start": supported && library.active(),
            "mods": mods.textures.iter().map(|texture| serde_json::json!({
                "mod": mods.names[texture.of], "textures": texture.after,
            })).collect::<Vec<_>>()})
        );
    } else {
        for item in &library.items {
            let state = if item.enabled { "" } else { " · off" };
            let count = item.file_count();
            let unit = if count == 1 { "file" } else { "files" };
            println!("{} · {count} {unit}{state}", item.name);
        }
        if let Some(folder) = folder {
            println!("{}", folder.display());
            if !supported {
                println!("Export only · {} can't load changed files", game.label());
            }
        } else if mods.textures.is_empty() {
            println!("No replacements");
        }
        for texture in &mods.textures {
            println!("{} · {}", texture.after[0].name, mods.names[texture.of]);
        }
    }
    Ok(())
}

fn replace(game: LaunchGame, pictures: Vec<PathBuf>, name: Option<String>) -> Result<Library> {
    ensure!(
        name.is_none() || pictures.len() == 1,
        "Use --as with one picture"
    );
    let files = textures::files(game)?;
    let mut index = Vec::new();
    let mut first_error = None;
    if let Some((file, _)) = name.as_deref().and_then(|n| n.rsplit_once("::")) {
        index = textures::inspect(&files, &file.to_ascii_lowercase())?;
    } else {
        textures::scan(
            &files,
            &textures::cache(game)?,
            &AtomicBool::new(false),
            |batch| {
                if first_error.is_none() {
                    first_error = batch.errors.into_iter().next();
                }
                index.extend(batch.targets);
                !batch.settled
                    || pictures
                        .iter()
                        .any(|p| textures::groups(&index, p, name.as_deref()).is_empty())
            },
        )?;
    }
    let mut changes = Vec::new();
    for picture in pictures {
        let mut choices = textures::groups(&index, &picture, name.as_deref());
        if choices.is_empty() {
            let error = first_error
                .map(|e| format!(" (couldn't read {e})"))
                .unwrap_or_default();
            bail!("No matching texture for {}{error}", picture.display());
        }
        if choices.len() > 1 {
            let options = choices
                .iter()
                .map(|g| format!("{}::{}", g[0].file, g[0].name))
                .collect::<Vec<_>>()
                .join(", ");
            bail!(
                "Different pictures match {}. Pick one with --as {options}",
                picture.display()
            );
        }
        changes.push(Change::Put(picture, choices.remove(0)));
    }
    textures::apply(game, &files, changes)
}
