//! Shortcuts and the list of installed apps.
use crate::listing::{self, Value};
use crate::setup::remove;
use crate::{Choices, Layout};
use anyhow::{Context, Result, bail};
use std::io::ErrorKind;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Child;
use veyveytool_programs::{quiet, system_folder};
use veyveytool_update::UNINSTALL_KEY;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::System::Threading::WaitForInputIdle;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{HSTRING, Interface};
use windows_registry::{CURRENT_USER, Key};

pub(crate) static ICON: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/veyveytool.ico"));

pub fn layout() -> Result<Layout> {
    let local = dirs::data_local_dir().context("Can't find your local app data folder")?;
    let roaming = dirs::data_dir().context("Can't find your app data folder")?;
    let desktop = dirs::desktop_dir();
    Ok(Layout::windows(&local, &roaming, desktop.as_deref()))
}

pub fn is_installed(layout: &Layout) -> bool {
    CURRENT_USER.open(key(layout)).is_ok()
}

fn key(layout: &Layout) -> &str {
    layout.listing.as_deref().unwrap_or(UNINSTALL_KEY)
}

pub fn register(layout: &Layout, version: &str, choices: Choices) -> Result<()> {
    if let Some(setup) = &layout.setup {
        copy_setup(setup)?;
    }
    let on_desktop = desktop_shortcut(layout, choices);
    let size = [Some(&layout.executable), layout.setup.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|file| std::fs::metadata(file).ok())
        .map(|file| file.len())
        .sum();
    let mut values = listing::values(layout, version, size);
    if let Some(shortcut) = on_desktop {
        let shortcut = Value::Text(shortcut.display().to_string());
        values.push((listing::DESKTOP_SHORTCUT, shortcut));
    }
    // First, as removing the desktop shortcut takes the list.
    list(key(layout), &values).context("Can't add veyveytool to the list of installed apps")?;

    std::fs::write(&layout.icon, ICON)
        .with_context(|| format!("Can't write {}", layout.icon.display()))?;
    if let Some(shortcut) = on_desktop {
        create_shortcut(shortcut, layout)?;
    }
    create_shortcut(&layout.launcher, layout)
}

/// The desktop shortcut, if one was asked for. Nobody touches it otherwise.
fn desktop_shortcut(layout: &Layout, choices: Choices) -> Option<&PathBuf> {
    layout
        .desktop_shortcut
        .as_ref()
        .filter(|_| choices.desktop_shortcut)
}

fn list(key: &str, values: &[(&str, Value)]) -> windows_registry::Result<()> {
    let key = CURRENT_USER.create(key)?;
    for (name, value) in values {
        match value {
            Value::Text(text) => key.set_string(name, text)?,
            Value::Number(number) => key.set_u32(name, *number)?,
        }
    }
    Ok(())
}

pub fn unregister(layout: &Layout) -> Result<()> {
    remove(&layout.icon)?;
    remove(&layout.launcher)?;
    let on_desktop = CURRENT_USER
        .open(key(layout))
        .and_then(|key| key.get_string(listing::DESKTOP_SHORTCUT));
    // The desktop can be elsewhere by now, but the shortcut kept its name.
    if let Ok(shortcut) = on_desktop.as_deref().map(Path::new)
        && shortcut.file_name() == layout.launcher.file_name()
    {
        remove(shortcut)?;
    }
    CURRENT_USER
        .remove_tree(key(layout))
        .context("Can't remove veyveytool from the list of installed apps")
}

/// What [`register`] changes, to put it back when that fails halfway.
pub struct Registration {
    /// The files and what was in them, if they were there.
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// The entry in the list of installed apps, if there was one.
    listing: Option<Vec<(String, windows_registry::Value)>>,
}

impl Registration {
    pub fn now(layout: &Layout, choices: Choices) -> Result<Self> {
        let files = [
            layout.setup.as_ref(),
            Some(&layout.icon),
            desktop_shortcut(layout, choices),
            Some(&layout.launcher),
        ];
        let files = files.into_iter().flatten().map(|file| {
            let content =
                content(file).with_context(|| format!("Can't read {}", file.display()))?;
            Ok((file.clone(), content))
        });
        let listed = |key: Key| -> windows_registry::Result<_> { Ok(key.values()?.collect()) };
        let listing = match CURRENT_USER.open(key(layout)) {
            Err(error) if is_missing(&error) => None,
            key => Some(key.and_then(listed)),
        };
        Ok(Self {
            files: files.collect::<Result<_>>()?,
            listing: listing
                .transpose()
                .context("Can't read the list of installed apps")?,
        })
    }

    /// Put all of it back. What can't be doesn't keep the rest from it.
    pub fn restore(self, layout: &Layout) -> Result<()> {
        let mut failed = Vec::new();
        for (file, before) in self.files {
            // Also skips setup's own file, which can't be written as it runs.
            if content(&file).is_ok_and(|now| now == before) {
                continue;
            }
            let restored = match before {
                Some(before) => std::fs::write(&file, before)
                    .with_context(|| format!("Can't write {}", file.display())),
                None => remove(&file),
            };
            failed.extend(restored.err());
        }
        let restore = || -> windows_registry::Result<()> {
            match CURRENT_USER.remove_tree(key(layout)) {
                Err(error) if !is_missing(&error) => return Err(error),
                _ => {}
            }
            let Some(listing) = self.listing else {
                return Ok(());
            };
            let key = CURRENT_USER.create(key(layout))?;
            for (name, value) in &listing {
                key.set_value(name, value)?;
            }
            Ok(())
        };
        failed.extend(
            restore()
                .context("Can't write the list of installed apps")
                .err(),
        );
        if failed.is_empty() {
            return Ok(());
        }
        let failed: Vec<_> = failed.iter().map(|error| format!("{error:#}")).collect();
        bail!(failed.join(". "))
    }
}

/// Whether a key isn't there, rather than unreadable.
fn is_missing(error: &windows::core::Error) -> bool {
    error.code() == windows::Win32::Foundation::ERROR_FILE_NOT_FOUND.to_hresult()
}

/// What is in a file, or `None` without one.
fn content(file: &Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(file) {
        // Also when its folder is a file.
        Err(error) if [ErrorKind::NotFound, ErrorKind::NotADirectory].contains(&error.kind()) => {
            Ok(None)
        }
        read => read.map(Some),
    }
}

/// Keeps this program for uninstalling, unless it already is that copy.
fn copy_setup(to: &Path) -> Result<()> {
    let this = std::env::current_exe().context("Can't find setup's own file")?;
    if is_same_file(&this, to) {
        return Ok(());
    }
    std::fs::copy(&this, to).with_context(|| format!("Can't write {}", to.display()))?;
    Ok(())
}

fn is_same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Windows can't delete a running program but can move it, so setup moves out
/// of the folder when it is `setup` itself. Returns where it went.
pub fn remove_setup(setup: &Path) -> Result<Option<PathBuf>> {
    let this = std::env::current_exe().context("Can't find setup's own file")?;
    if !is_same_file(&this, setup) {
        remove(setup)?;
        return Ok(None);
    }
    let name = format!("veyveytool-setup-{}.exe", std::process::id());
    // Beside setup's folder, as a program can't be moved to another drive.
    let beside = setup.parent().and_then(Path::parent);
    let moved = beside.context("Setup has no folder")?.join(name);
    std::fs::rename(setup, &moved)
        .with_context(|| format!("Can't move {} away", setup.display()))?;
    Ok(Some(moved))
}

/// Has a hidden shell delete `file` a moment after this program ended.
pub fn delete_after_exit(file: &Path) {
    // The path comes from a variable that is only expanded after the line was
    // parsed, so no character in it can end the command.
    let _ = quiet("cmd")
        .raw_arg("/d /v:on /c \"ping -n 3 127.0.0.1 >nul & del /f /q \"!VEYVEYTOOL_SETUP!\"\"")
        .env("VEYVEYTOOL_SETUP", file)
        // Where it finds the real `ping`, as it looks in this folder first.
        .current_dir(system_folder())
        .spawn();
}

/// Lets the window of `app` come to the front. Windows only allows that while
/// setup is there itself, so this returns once the app is up. It opens behind
/// other windows otherwise.
pub fn hand_over(app: &Child) {
    const LONGEST_MS: u32 = 5000;
    // SAFETY: the handle is that of `app`, which outlives both calls.
    unsafe {
        let _ = AllowSetForegroundWindow(app.id());
        WaitForInputIdle(HANDLE(app.as_raw_handle()), LONGEST_MS);
    }
}

/// COM on this thread, for as long as it lives.
struct Com;

impl Com {
    fn start() -> windows::core::Result<Self> {
        // SAFETY: no pointer is passed, and `drop` ends what succeeds here on
        // the same thread, because `Com` never leaves `create_shortcut`.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the successful `CoInitializeEx` of `start`. Every
        // interface was declared after `self` and is released already.
        unsafe { CoUninitialize() };
    }
}

fn create_shortcut(shortcut: &Path, layout: &Layout) -> Result<()> {
    let create = || -> windows::core::Result<()> {
        let _com = Com::start()?;
        let paths = [
            layout.executable.as_path(),
            layout.folder(),
            &layout.icon,
            shortcut,
        ];
        let [target, folder, icon, shortcut] = paths.map(HSTRING::from);
        // SAFETY: COM runs on this thread until `_com` drops, after `link` and
        // `file`. The strings are null-terminated and outlive the calls, which
        // only read them.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&target)?;
            link.SetWorkingDirectory(&folder)?;
            link.SetIconLocation(&icon, 0)?;
            let file: IPersistFile = link.cast()?;
            file.Save(&shortcut, true)
        }
    };
    let made = shortcut
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .map_err(anyhow::Error::from)
        .and_then(|()| Ok(create()?));
    made.with_context(|| format!("Can't create the shortcut {}", shortcut.display()))
}
