//! `veyveytool-setup`: a window that installs, updates and removes veyveytool,
//! or the same from a script with `--silent`.
#![cfg_attr(windows, windows_subsystem = "windows")]
mod window;

use anyhow::Result;
use clap::Parser;
use std::ops::ControlFlow;
use std::process::ExitCode;
use std::sync::Arc;
use veyveytool_installer::{Choices, REPOSITORY, Setup, Step};
use veyveytool_update::GitHub;

/// Installs the newest veyveytool for the current user, or updates it.
#[derive(Parser)]
#[command(name = "veyveytool-setup", version)]
struct Cli {
    /// Remove veyveytool, keeping its settings and saves.
    #[arg(long)]
    uninstall: bool,
    /// Work without a window.
    #[arg(long)]
    silent: bool,
    /// Open veyveytool when it is installed.
    #[arg(long, requires = "silent", conflicts_with = "uninstall")]
    open: bool,
    /// Add a desktop shortcut (Windows).
    #[arg(long, conflicts_with = "uninstall")]
    desktop_shortcut: bool,
    /// Replace a veyveytool that came from somewhere else.
    #[arg(long, requires = "silent", conflicts_with = "uninstall")]
    replace: bool,
    /// Print the licences of the software and data in this program.
    #[arg(long, exclusive = true)]
    licenses: bool,
    /// Stand-in for GitHub's API, for tests.
    #[arg(long, hide = true)]
    api: Option<String>,
    /// `owner/name` of another repository, for tests.
    #[arg(long, hide = true)]
    repository: Option<String>,
}

impl Cli {
    fn setup(&self) -> Result<Setup> {
        let setup = Setup::for_this_user()?;
        let github = GitHub::new(self.repository.as_deref().unwrap_or(REPOSITORY));
        Ok(setup.with_github(match &self.api {
            Some(api) => github.with_api(api),
            None => github,
        }))
    }

    fn choices(&self) -> Choices {
        Choices {
            desktop_shortcut: self.desktop_shortcut,
            replace: self.replace,
        }
    }

    fn run(&self) -> Result<()> {
        if self.licenses {
            return Ok(veyveytool_notices::print()?);
        }
        let setup = Arc::new(self.setup()?);
        let done = if self.silent {
            self.run_silently(&setup)
        } else {
            window::run(setup.clone(), self.choices(), self.uninstall)
        };
        setup.finish();
        done
    }

    fn run_silently(&self, setup: &Setup) -> Result<()> {
        if self.uninstall {
            setup.uninstall()?;
            println!("Removed veyveytool");
            return Ok(());
        }
        let mut downloading = false;
        let version = setup.install(self.choices(), &mut |step| {
            match step {
                Step::Downloading { version, total, .. } if !downloading => {
                    downloading = true;
                    println!("Downloading {version} ({} MB)", total / 1_000_000);
                }
                Step::Downloading { .. } => {}
                Step::Installing { version } => println!("Installing {version}"),
            }
            ControlFlow::Continue(())
        })?;
        let folder = setup.layout().folder().display();
        println!("Installed veyveytool {version} in {folder}");
        if self.open {
            setup.open()?;
        }
        Ok(())
    }
}

/// A windowed program has no console on Windows; use the one of the terminal
/// it was started from, if any. Output that goes to a file stays there.
#[cfg(windows)]
fn attach_parent_console() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    if !std::io::stdout().as_raw_handle().is_null() {
        return;
    }
    // SAFETY: AttachConsole has no preconditions; failure just means no console.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Tells someone who has no terminal why there is no window.
#[cfg(windows)]
fn show_error(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::{HSTRING, w};
    // SAFETY: both strings are null-terminated and outlive the call, and no
    // owner window is passed.
    unsafe {
        let text = HSTRING::from(text);
        MessageBoxW(None, &text, w!("veyveytool setup"), MB_OK | MB_ICONERROR);
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    attach_parent_console();
    let cli = Cli::parse();
    #[cfg(windows)]
    if !cli.silent {
        std::panic::set_hook(Box::new(|panic| show_error(&panic.to_string())));
    }
    match cli.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            #[cfg(windows)]
            if !cli.silent {
                show_error(&format!("{error:#}"));
            }
            ExitCode::FAILURE
        }
    }
}
