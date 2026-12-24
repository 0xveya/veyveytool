//! Locks between processes: one works on an installation, and one on a source
//! checkout, at a time. They end with the process that holds them.
use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// Held while the files of an installation change.
pub struct InstallLock {
    file: File,
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        // Closing isn't enough: a process that another thread starts right now
        // has a copy of the file until it runs its program.
        let _ = self.file.unlock();
    }
}

impl InstallLock {
    /// For the installation with this `executable`, or an error when another
    /// update or setup works on it. `folder` is [`lock_folder`].
    pub fn take(folder: &Path, executable: &Path) -> Result<Self> {
        let file = open(folder, "install", executable)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => {
                bail!("Another update or setup is running. Try again when it is done")
            }
            Err(TryLockError::Error(error)) => Err(error).context("Lock the installation"),
        }
    }

    /// Like [`take`](Self::take), but waits for the other to finish.
    pub(crate) fn wait(executable: &Path) -> Result<Self> {
        let file = open(&lock_folder(), "install", executable)?;
        file.lock().context("Wait for another update to finish")?;
        Ok(Self { file })
    }
}

/// Fetching, checking out and building in the clone at `dir` must see one
/// commit. Waits for another process that uses it.
pub(crate) fn checkout(dir: &Path) -> Result<File> {
    let file = open(&lock_folder(), "checkout", dir)?;
    file.lock().context("Lock the update checkout")?;
    Ok(file)
}

fn open(folder: &Path, kind: &str, path: &Path) -> Result<File> {
    std::fs::create_dir_all(folder).with_context(|| format!("Create {}", folder.display()))?;
    let file = folder.join(format!("{kind}-{}.lock", name(path)?));
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(&file)
        .with_context(|| format!("Open {}", file.display()))
}

/// The same for every way to write `path`, which may not exist yet.
fn name(path: &Path) -> Result<String> {
    let path = std::path::absolute(path)?;
    let folder = path.parent().and_then(|folder| folder.canonicalize().ok());
    let path = match (folder, path.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => path,
    };
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    Ok(hash[..8].iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Where the lock files are: a folder of our own, not beside what they are for,
/// where a file of that name could be someone else's.
pub fn lock_folder() -> PathBuf {
    if cfg!(test) {
        return std::env::temp_dir().join("veyveytool-test-locks");
    }
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("veyveytool")
        .join("locks")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time_works_on_an_installation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let executable = temp.path().join("veyveytool");
        let held = InstallLock::take(&lock_folder(), &executable)?;
        let same = temp.path().join(".").join("veyveytool");
        assert!(InstallLock::take(&lock_folder(), &same).is_err());
        InstallLock::take(&lock_folder(), &temp.path().join("other"))?;
        let waiting = std::thread::spawn(move || InstallLock::wait(&executable).is_ok());
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(held);
        assert!(waiting.join().unwrap());
        InstallLock::take(&lock_folder(), &same)?;
        Ok(())
    }

    #[test]
    fn locking_a_checkout_touches_nothing_beside_it() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let foreign = temp.path().join("update.lock");
        std::fs::write(&foreign, "someone else's")?;
        let checkout = temp.path().join("checkout");
        std::fs::create_dir(&checkout)?;
        drop(super::checkout(&checkout)?);
        assert_eq!(std::fs::read_to_string(&foreign)?, "someone else's");
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
        Ok(())
    }
}
