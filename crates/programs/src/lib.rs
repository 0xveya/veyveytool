//! Starts other programs, like curl and Git.
//!
//! Windows looks for a program in the folder of the one that starts it first.
//! For a download that is the download folder, where anything may lie, so this
//! finds the program itself.
use std::ffi::OsStr;
use std::process::Command;

/// `program`, which never opens a console window on Windows. One given by name
/// comes from Windows itself or from a folder in `PATH`.
pub fn quiet(program: impl AsRef<OsStr>) -> Command {
    #[cfg(not(windows))]
    return Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        /// `CREATE_NO_WINDOW` from the Win32 process creation flags.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut command = Command::new(windows::find(program.as_ref()));
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }
}

#[cfg(windows)]
pub use windows::system_folder;

#[cfg(windows)]
mod windows {
    use std::ffi::{OsStr, OsString};
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    /// The folder with the programs of Windows, like `C:\Windows\System32`.
    pub fn system_folder() -> PathBuf {
        /// Longer than any path Windows may be installed to.
        const LONGEST: usize = 1024;
        let mut path = [0; LONGEST];
        // SAFETY: the buffer is as long as the call is told.
        let length = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), LONGEST as u32) };
        match path.get(..length as usize) {
            Some(path) if !path.is_empty() => OsString::from_wide(path).into(),
            _ => PathBuf::from(r"C:\Windows\System32"),
        }
    }

    /// The file `program` stands for. One that isn't installed gets a path at
    /// which there is nothing, so starting it says it wasn't found.
    pub(crate) fn find(program: &OsStr) -> PathBuf {
        let folders = std::env::var_os("PATH").unwrap_or_default();
        find_in(program, &system_folder(), std::env::split_paths(&folders))
    }

    pub(crate) fn find_in(
        program: &OsStr,
        system: &Path,
        folders: impl Iterator<Item = PathBuf>,
    ) -> PathBuf {
        let name = Path::new(program);
        if name.file_name() != Some(program) {
            return name.to_owned();
        }
        let mut file = program.to_owned();
        if name.extension().is_none() {
            file.push(".exe");
        }
        let own = system.join(&file);
        // A relative folder would be one in the current folder.
        let folders = folders.filter(|folder| folder.is_absolute());
        std::iter::once(own.clone())
            .chain(folders.map(|folder| folder.join(&file)))
            .find(|path| path.is_file())
            .unwrap_or(own)
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::windows::{find, find_in, system_folder};
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};

    #[test]
    fn windows_own_programs_come_first() {
        let curl = system_folder().join("curl.exe");
        assert_eq!(find(OsStr::new("curl")), curl);
        assert_eq!(find(OsStr::new("curl.exe")), curl);
    }

    #[test]
    fn a_program_beside_this_one_is_not_taken() {
        let own = std::env::current_exe().unwrap();
        let (folder, name) = (own.parent().unwrap(), own.file_name().unwrap());
        assert!(super::quiet(&own).arg("--list").output().is_ok());
        assert!(super::quiet(name).arg("--list").output().is_err());

        let find = |folders: &[&Path]| {
            let folders = folders.iter().map(PathBuf::from);
            find_in(name, &system_folder(), folders)
        };
        assert_eq!(find(&[Path::new("."), folder]), own);
        assert_ne!(find(&[Path::new(".")]), own);
    }

    #[test]
    fn a_path_stays_as_it_is() {
        for path in [r"C:\tools\git.exe", r".\git", r"tools\git"] {
            assert_eq!(find(OsStr::new(path)), Path::new(path));
        }
    }
}
