//! `veyveytool import`: what other tools on this computer have that can be
//! taken over, and taking it over. Setup shows it after installing.
use crate::import::{self, Offer};
use anyhow::{Result, ensure};
use clap::Args;
use serde_json::json;
use std::{io::Write, path::PathBuf};

#[derive(Args)]
pub struct Import {
    /// What to take over, by the ids `--json` lists; without any, everything
    /// that can be is shown.
    ids: Vec<String>,
    /// Take over everything found.
    #[arg(long, conflicts_with = "ids")]
    all: bool,
    /// Look only in this file or folder.
    #[arg(long, value_name = "PATH", hide = true)]
    from: Option<PathBuf>,
    /// Replace what is set here already. Saves always come beside the others.
    #[arg(long, hide = true)]
    replace: bool,
    /// Print JSON: the offers as one array, or while importing one object per
    /// line, `{"done":3,"total":40}` and last `{"imported":"…"}`.
    #[arg(long)]
    json: bool,
}

pub fn run(args: &Import) -> Result<()> {
    let mut found = import::find(args.from.as_deref())?;
    if args.ids.is_empty() && !args.all {
        let offers: Vec<_> = found.iter().map(import::Found::offer).collect();
        if args.json {
            println!("{}", json!(offers));
        } else {
            print!("{}", listed(&offers));
        }
        return Ok(());
    }
    if !args.all {
        let offered: Vec<_> = found.iter().map(|found| found.offer().id).collect();
        for id in &args.ids {
            ensure!(offered.contains(id), "{id:?} isn't there anymore");
        }
        found.retain(|found| args.ids.contains(&found.offer().id));
    }
    ensure!(!found.is_empty(), "Nothing to import was found");

    let imported = import::import(found, args.replace, &mut |done, total| {
        if args.json {
            say(&json!({ "done": done, "total": total }).to_string());
        }
    })?;
    if !imported.messages.is_empty() {
        let message = imported.messages.join("\n");
        if args.json {
            say(&json!({ "imported": message }).to_string());
        } else {
            println!("{message}");
        }
    }
    ensure!(imported.errors.is_empty(), imported.errors.join("; "));
    Ok(())
}

/// A line for whoever reads along, who may have left; the import goes on.
fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}").and_then(|()| out.flush());
}

fn listed(offers: &[Offer]) -> String {
    if offers.is_empty() {
        return "Nothing to import was found\n".into();
    }
    let mut text = String::new();
    for offer in offers {
        text += &format!("{} · {}\n", offer.title, offer.detail);
        for (sign, lines) in [
            ('+', &offer.brings),
            ('~', &offer.replaces),
            ('-', &offer.left),
        ] {
            for line in lines {
                text += &format!("  {sign} {line}\n");
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::{Offer, listed};

    #[test]
    fn a_list_tells_apart_what_comes_and_what_stays() {
        let offer = Offer {
            title: "TarnishedTool".into(),
            detail: "Elden Ring".into(),
            brings: vec!["No Death · F1".into()],
            replaces: vec!["One Shot · F2 → F3".into()],
            left: vec!["Set Scadu Level".into()],
            ..Offer::default()
        };
        assert_eq!(
            listed(&[offer]),
            "TarnishedTool · Elden Ring\n  + No Death · F1\n  ~ One Shot · F2 → F3\n  - Set Scadu Level\n"
        );
        assert_eq!(listed(&[]), "Nothing to import was found\n");
    }
}
