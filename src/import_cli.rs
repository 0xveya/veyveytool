//! `veyveytool import`: what other tools on this computer have that can be
//! taken over, and taking it over. Setup shows it after installing.
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::json;
use std::{collections::BTreeSet, io::Write, sync::atomic::AtomicBool};
use veyveytool_saves::{
    default_state_dir,
    import::{self, Source},
    migrate, quick,
};

#[derive(Args)]
pub struct Import {
    /// What to take over, by the ids `--json` lists; without any, everything
    /// that can be is shown.
    ids: Vec<String>,
    /// Take over everything found.
    #[arg(long, conflicts_with = "ids")]
    all: bool,
    /// Print JSON: the offers as one array, or while importing one object per
    /// line, `{"done":3,"total":40}` and last `{"imported":"…"}`.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Import) -> Result<()> {
    let mut sources = import::detect();
    // The others need a question answered, which the Saves tab asks.
    sources.retain(Source::is_ready);
    if args.ids.is_empty() && !args.all {
        list(&sources, args.json);
        return Ok(());
    }
    if !args.all {
        for id in &args.ids {
            let known = sources.iter().any(|source| source.id == *id);
            ensure!(known, "{id:?} isn't there anymore");
        }
        sources.retain(|source| args.ids.contains(&source.id));
    }
    ensure!(!sources.is_empty(), "Nothing to import was found");

    let dir = default_state_dir().context("no folder for app data")?;
    let mut organizer = quick::open(&dir)?;
    let never = AtomicBool::new(false);
    let migrated = migrate(&mut organizer, sources, &never, |done, total| {
        if args.json {
            say(&json!({ "done": done, "total": total }).to_string());
        }
    })?;
    if !migrated.done.is_empty() {
        remember(migrated.done)?;
    }
    if let Some(message) = &migrated.message {
        if args.json {
            say(&json!({ "imported": message }).to_string());
        } else {
            println!("{message}");
        }
    }
    ensure!(migrated.errors.is_empty(), migrated.errors.join("; "));
    Ok(())
}

/// A line for whoever reads along, who may have left; the import goes on.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn list(sources: &[Source], json: bool) {
    if json {
        let offers: Vec<_> = sources.iter().map(offer).collect();
        println!("{}", json!(offers));
        return;
    }
    for source in sources {
        println!("{} · {}", source.game, detail(source));
    }
    if sources.is_empty() {
        println!("Nothing to import was found");
    }
}

fn offer(source: &Source) -> serde_json::Value {
    json!({ "id": source.id, "title": source.game, "detail": detail(source) })
}

fn detail(source: &Source) -> String {
    let saves = source.saves();
    let word = if saves == 1 { "save" } else { "saves" };
    format!("{saves} {word} from {}", source.organizer)
}

/// The window doesn't offer again what's been imported.
fn remember(ids: Vec<String>) -> Result<()> {
    let session = veyveytool_storage::session()?;
    let mut imported: BTreeSet<String> = session.load("saves-imported")?.unwrap_or_default();
    imported.extend(ids);
    session.set("saves-imported", &imported)
}

#[cfg(test)]
mod tests {
    use super::{detail, offer};

    #[test]
    fn an_offer_says_what_it_brings() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Any%");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("asylum.sl2"), "save").unwrap();
        let mut sources = veyveytool_saves::import::folder(dir.path(), &[]).unwrap();
        let mut source = sources.remove(0);
        source.set_game("Dark Souls Remastered");
        assert!(detail(&source).starts_with("1 save from "));
        std::fs::write(folder.join("capra.sl2"), "another").unwrap();
        source.read();
        let offer = offer(&source);
        assert_eq!(offer["title"], "Dark Souls Remastered");
        assert_eq!(offer["id"], source.id);
        assert!(offer["detail"].as_str().unwrap().starts_with("2 saves"));
    }
}
