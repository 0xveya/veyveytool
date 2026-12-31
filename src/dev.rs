//! `veyveytool dev`: anything else, with a copy of the user's settings and data.
use anyhow::{Context, Result};
use std::path::PathBuf;
use veyveytool_dev_home::{Prepared, Start};

#[derive(clap::Args)]
pub struct Dev {
    /// Copy your settings and data again, over the changes made here.
    #[arg(long)]
    fresh: bool,
    /// Start without your settings and data.
    #[arg(long)]
    empty: bool,
    /// Where the copy is. Usually it's `.dev` in a checkout of veyveytool, and
    /// `veyveytool-dev` beside your data elsewhere.
    #[arg(long, value_name = "FOLDER")]
    home: Option<PathBuf>,
    /// What to run, such as `open --mock` or `saves list`. Opens the app
    /// without it.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}

impl Dev {
    /// Has everything after this use the copy, and returns what to run.
    ///
    /// # Safety
    /// No other thread may run yet, as this changes the environment.
    pub unsafe fn enter(self) -> Result<Vec<String>> {
        let home = match self.home {
            Some(home) => home,
            None => usual_home()?,
        };
        let home = std::path::absolute(home)?;
        // Before the copy, which starts a thread for the databases.
        // SAFETY: no other thread runs, as the caller promises.
        unsafe {
            std::env::set_var(veyveytool_folders::HOME, &home);
            // They would go before it.
            std::env::remove_var("VEYVEYTOOL_CONFIG_DIR");
            std::env::remove_var("VEYVEYTOOL_UPDATE_CONFIG");
        }
        let start = Start {
            fresh: self.fresh,
            empty: self.empty,
        };
        if let Prepared::Made { without } = veyveytool_dev_home::prepare(&home, start)? {
            let what = if self.empty {
                "Made"
            } else {
                "Copied your settings and data to"
            };
            eprintln!("{what} {}", home.display());
            if let Some(saves) = without {
                let saves = saves.display();
                eprintln!("Left out your saves, which are too large to copy here: {saves}");
            }
        }
        Ok(self.command)
    }
}

/// `.dev` in the checkout or worktree of veyveytool that this is run in, or
/// else a folder beside the user's own data.
fn usual_home() -> Result<PathBuf> {
    let here = std::env::current_dir()?;
    if let Some(checkout) = (here.ancestors()).find(|dir| dir.join("crates/dev-home").is_dir()) {
        return Ok(checkout.join(".dev"));
    }
    let data = veyveytool_folders::Kind::Data
        .users()
        .context("Can't find your data folder. Choose a folder with `--home`")?;
    Ok(data.join("veyveytool-dev"))
}
