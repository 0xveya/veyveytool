use crate::import::{self, Chosen, Offer};
use crate::{Layout, REPOSITORY, system};
use anyhow::{Context, Result, bail};
use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use veyveytool_update::{DOWNLOAD, GitHub, InstallLock, lock_folder};

/// What the user chose before installing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Choices {
    /// Also put a shortcut on the desktop, where the layout has one.
    pub desktop_shortcut: bool,
    /// Replace a veyveytool that came from somewhere else.
    pub replace: bool,
}

/// Progress of [`Setup::install`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Downloading {
        version: String,
        bytes: u64,
        total: u64,
    },
    Installing {
        version: String,
    },
}

pub struct Setup {
    layout: Layout,
    github: GitHub,
    /// Where what locks out other updates is.
    locks: PathBuf,
    /// Where a running copy of setup went when it uninstalled itself.
    moved: Mutex<Option<PathBuf>>,
}

impl Setup {
    pub fn new(layout: Layout, github: GitHub) -> Self {
        Self {
            layout,
            github,
            locks: lock_folder(),
            moved: Mutex::default(),
        }
    }

    /// For the current user, from the published releases.
    pub fn for_this_user() -> Result<Self> {
        Ok(Self::new(system::layout()?, GitHub::new(REPOSITORY)))
    }

    /// Takes releases from elsewhere.
    pub fn with_github(self, github: GitHub) -> Self {
        Self { github, ..self }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// Whether setup installed the app for this user.
    pub fn is_installed(&self) -> bool {
        system::is_installed(&self.layout)
    }

    /// A veyveytool in the way that didn't come from setup.
    pub fn occupied(&self) -> Option<&Path> {
        let taken = [&self.layout.executable, &self.layout.launcher];
        let taken = taken.into_iter().find(|file| is_there(file))?;
        (!self.is_installed()).then_some(taken)
    }

    /// Installs the newest release, or replaces what is installed with it, and
    /// returns its version. A failed or cancelled download changes nothing.
    pub fn install(
        &self,
        choices: Choices,
        progress: &mut dyn FnMut(Step) -> ControlFlow<()>,
    ) -> Result<String> {
        let executable = &self.layout.executable;
        let folder = self.layout.folder();
        // Until the end, as another one could take this one's backup for its
        // own, or its download for a leftover.
        let lock = InstallLock::take(&self.locks, executable)?;
        if !choices.replace
            && let Some(file) = self.occupied()
        {
            bail!(
                "{} is already there, but not from this setup",
                file.display()
            );
        }
        ensure_closed(executable)?;
        let unwritable = || format!("Can't write to {}", folder.display());
        std::fs::create_dir_all(folder).with_context(unwritable)?;

        let download = tempfile::Builder::new()
            .prefix(DOWNLOAD.0)
            .suffix(DOWNLOAD.1)
            .tempfile_in(folder)
            .with_context(unwritable)?
            .into_temp_path();
        let version = self.github.download_newest(&download, &mut |at| {
            progress(Step::Downloading {
                version: at.version.to_owned(),
                bytes: at.bytes,
                total: at.total,
            })
        })?;

        if progress(Step::Installing {
            version: version.clone(),
        })
        .is_break()
        {
            bail!("The installation was cancelled");
        }
        // It may have been opened while the download ran.
        ensure_closed(executable)?;
        let registered = system::Registration::now(&self.layout, choices)?;
        let previous = veyveytool_update::install(&download, executable, &lock)?;
        if let Err(mut error) = system::register(&self.layout, &version, choices) {
            for undone in [
                registered.restore(&self.layout),
                undo(executable, previous.as_deref()),
            ] {
                if let Err(undoing) = undone {
                    error = error.context(format!("{undoing:#}"));
                }
            }
            return Err(error);
        }
        self.remove_leftovers();
        Ok(version)
    }

    /// Removes what [`install`](Self::install) and later updates put there.
    pub fn uninstall(&self) -> Result<()> {
        if !self.is_installed() {
            bail!("Setup hasn't installed veyveytool for this user");
        }
        let layout = &self.layout;
        let _lock = InstallLock::take(&self.locks, &layout.executable)?;
        ensure_closed(&layout.executable)?;
        remove(&layout.executable)?;
        self.remove_leftovers();
        if let Some(setup) = &layout.setup {
            *self.moved.lock().unwrap() = system::remove_setup(setup)?;
        }
        system::unregister(layout)?;
        if layout.setup.is_some() {
            // The folder is only setup's own there. Stays if something else is in it.
            let _ = std::fs::remove_dir(layout.folder());
        }
        Ok(())
    }

    /// What the installed app can take over from other tools, on this computer
    /// or in a file or folder.
    pub fn offers(&self, from: Option<&Path>, cancel: &AtomicBool) -> Result<Vec<Offer>> {
        import::offers(&self.layout.executable, from, cancel)
    }

    /// Has the installed app import what was chosen and returns what
    /// it says about it. `progress` gets how many files are done, and of how
    /// many. The app finishes on its own if setup ends early.
    pub fn import(
        &self,
        chosen: &Chosen,
        progress: &mut dyn FnMut(usize, usize),
    ) -> Result<String> {
        import::import(&self.layout.executable, chosen, progress)
    }

    /// Starts the installed app, which goes on when setup ends. On Windows this
    /// waits until its window can come to the front.
    pub fn open(&self) -> Result<()> {
        let mut command = Command::new(&self.layout.executable);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let app = command
            .spawn()
            .with_context(|| format!("Can't start {}", self.layout.executable.display()))?;
        system::hand_over(&app);
        Ok(())
    }

    /// Call when setup is about to end: deletes the running copy that
    /// uninstalled itself.
    pub fn finish(&self) {
        if let Some(moved) = self.moved.lock().unwrap().take() {
            system::delete_after_exit(&moved);
        }
    }

    fn remove_leftovers(&self) {
        for file in self.layout.leftovers() {
            let _ = std::fs::remove_file(file);
        }
    }
}

/// Puts back what was there before the installation.
fn undo(executable: &Path, previous: Option<&Path>) -> Result<()> {
    match previous {
        Some(previous) => std::fs::rename(previous, executable).with_context(|| {
            let previous = previous.display();
            format!("The earlier veyveytool is now {previous}")
        }),
        None => remove(executable),
    }
}

/// Also true for a link that leads nowhere.
fn is_there(file: &Path) -> bool {
    file.symlink_metadata().is_ok()
}

/// Deletes a file, which may be gone already.
pub(crate) fn remove(file: &Path) -> Result<()> {
    match std::fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            Err(error).with_context(|| format!("Can't remove {}", file.display()))
        }
        _ => Ok(()),
    }
}

/// Neither system lets a program that is running be opened for writing.
fn is_running(executable: &Path) -> bool {
    /// `ERROR_SHARING_VIOLATION`
    const IN_USE: i32 = 32;
    match std::fs::OpenOptions::new().write(true).open(executable) {
        Ok(_) => false,
        Err(error) => {
            error.kind() == ErrorKind::ExecutableFileBusy
                || (cfg!(windows) && error.raw_os_error() == Some(IN_USE))
        }
    }
}

fn ensure_closed(executable: &Path) -> Result<()> {
    // A virus scanner or a closing app holds the file for a moment.
    for _ in 0..10 {
        if !is_running(executable) {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("veyveytool is running. Close it, then try again");
}

#[cfg(test)]
mod tests;
