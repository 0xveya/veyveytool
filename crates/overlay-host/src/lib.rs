//! Loads the bundled overlay in the attached game and connects to its draw list.
//!
//! Handshake: the DLL exports its buffer as `VEYVEYTOOL_OVERLAY`. The app
//! finds the DLL's base in the game's module list (`/proc/<pid>/maps` under
//! Wine, a Toolhelp snapshot on Windows) and adds the export's RVA, read from
//! the same DLL file. Nothing is scanned and nothing has to be passed in.
use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use veyveytool_games::{Game, attached};
use veyveytool_memory::sys;
use veyveytool_overlay::{Overlay, RemoteMemory, protocol};

pub mod modules;
pub mod pe;

pub use veyveytool_overlay as overlay;

static BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/overlay.dll"));
const FILE_PREFIX: &str = "veyveytool-overlay-";

/// Check the embedded image, ignoring any runtime override.
pub fn check_bundle() -> Result<()> {
    ensure!(!BUNDLED.is_empty(), "This build has no overlay DLL");
    pe::export_rva(BUNDLED, protocol::EXPORT_NAME)?;
    pe::check_relocations(BUNDLED)
}

/// Memory of the attached game.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameMemory;

fn io_error(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

impl RemoteMemory for GameMemory {
    fn read(&self, address: u64, buf: &mut [u8]) -> std::io::Result<()> {
        sys::read_bytes(address, buf).map_err(io_error)
    }

    fn write(&self, address: u64, bytes: &[u8]) -> std::io::Result<()> {
        sys::write_bytes(address, bytes).map_err(io_error)
    }
}

/// The overlay DLL: `VEYVEYTOOL_OVERLAY_DLL` (a path) at runtime, else the
/// copy bundled at build time.
pub fn dll() -> Result<Cow<'static, [u8]>> {
    if let Some(path) = std::env::var_os("VEYVEYTOOL_OVERLAY_DLL") {
        let bytes =
            std::fs::read(&path).with_context(|| format!("read {}", Path::new(&path).display()))?;
        return Ok(Cow::Owned(bytes));
    }
    ensure!(
        !BUNDLED.is_empty(),
        "This build has no overlay DLL. Build with the `overlay` feature and the x86_64-pc-windows-gnu \
         target (or set VEYVEYTOOL_OVERLAY_DLL)"
    );
    Ok(Cow::Borrowed(BUNDLED))
}

/// 64-bit FNV-1a, for content-addressed file names.
fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

fn cache_dir() -> Result<PathBuf> {
    Ok(veyveytool_folders::cache_dir()
        .context("no cache folder")?
        .join("veyveytool")
        .join("overlay"))
}

/// Write the DLL to the cache folder once per build; a new build gets a new
/// name, so a DLL still loaded in a game never blocks the update.
pub fn install(bytes: &[u8]) -> Result<PathBuf> {
    let dir = cache_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join(format!("{FILE_PREFIX}{:016x}.dll", fnv(bytes)));
    if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(bytes.len() as u64) {
        let partial = path.with_extension("tmp");
        std::fs::write(&partial, bytes).with_context(|| format!("write {}", partial.display()))?;
        std::fs::rename(&partial, &path)?;
    }
    Ok(path)
}

/// The path as the game sees it, NUL-terminated UTF-16.
pub fn game_path(path: &Path) -> Vec<u16> {
    #[cfg(unix)]
    let text = format!("Z:{}", path.to_string_lossy().replace('/', "\\"));
    #[cfg(windows)]
    let text = path.to_string_lossy().into_owned();
    text.encode_utf16().chain([0]).collect()
}

/// Load the overlay using the same game-specific path as practice commands.
pub fn load_dll(game: Game, path: &Path) -> Result<()> {
    ensure!(attached::game()? == game, "Attached to a different game");
    let bytes: Vec<_> = game_path(path)
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    use veyveytool_games::{darksouls1, darksouls2, darksouls3, eldenring};
    match game {
        Game::DarkSouls1 => darksouls1::load_overlay(&bytes),
        Game::DarkSouls2 => darksouls2::load_overlay(&bytes),
        Game::DarkSouls3 => darksouls3::load_overlay(&bytes),
        Game::EldenRing => eldenring::load_overlay(&bytes),
        Game::Bloodborne => bail!("The overlay is not available for Bloodborne"),
    }
}

fn wait_for<T>(
    timeout: Duration,
    mut probe: impl FnMut() -> Result<Option<T>>,
) -> Result<Option<T>> {
    let start = Instant::now();
    loop {
        if let Some(v) = probe()? {
            return Ok(Some(v));
        }
        if start.elapsed() > timeout {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn find_module(pid: u32, name: &str) -> Result<Option<u64>> {
    Ok(modules::list(pid)?
        .into_iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
        .map(|m| m.base))
}

/// Ask older overlay builds still loaded in the game to unload, and wait
/// until they are gone, so two copies never hook the same swap chain.
fn eject_others(pid: u32, ours: &str) -> Result<()> {
    let dir = cache_dir()?;
    let mut leaving = Vec::new();
    for module in modules::list(pid)? {
        let name = module.name;
        if !name.starts_with(FILE_PREFIX) || name.eq_ignore_ascii_case(ours) {
            continue;
        }
        let asked = std::fs::read(dir.join(&name))
            .map_err(Into::into)
            .and_then(|dll| ask_to_unload(GameMemory, &dll, module.base));
        match asked {
            Ok(Asked::Unloads) => leaving.push(name),
            Ok(Asked::NeverRendered) => {}
            // Gone before it could be asked.
            Err(_) if find_module(pid, &name)?.is_none() => {}
            Err(error) => {
                return Err(error.context(format!(
                    "The game still has an older overlay ({name}) that can't be unloaded. \
                     Restart the game"
                )));
            }
        }
    }
    for name in leaving {
        wait_for(Duration::from_secs(5), || {
            Ok(find_module(pid, &name)?.is_none().then_some(()))
        })?
        .with_context(|| {
            format!("The previous overlay ({name}) did not unload; is the game rendering?")
        })?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Unloads,
    /// Its hooks never fired, so it can't unload itself, and does no harm. If
    /// they ever do, unloading is the first thing it does.
    NeverRendered,
}

/// Ask the overlay loaded from the file `dll` at `base` to unload.
fn ask_to_unload(memory: impl RemoteMemory, dll: &[u8], base: u64) -> Result<Asked> {
    let buffer = base + u64::from(pe::export_rva(dll, protocol::EXPORT_NAME)?);
    let mut overlay = Overlay::connect(memory, buffer)?;
    let rendered = overlay.status()?.frames != 0;
    overlay.eject()?;
    Ok(if rendered {
        Asked::Unloads
    } else {
        Asked::NeverRendered
    })
}

/// Whether the attached game has an overlay, of this build or another one.
pub fn is_loaded() -> bool {
    let modules = (attached::pid().ok()).and_then(|pid| modules::list(pid.as_u32()).ok());
    modules.is_some_and(|all| all.iter().any(|m| m.name.starts_with(FILE_PREFIX)))
}

/// Load the overlay into the attached game (once) and connect to it.
pub fn connect(game: Game) -> Result<Overlay<GameMemory>> {
    ensure!(attached::game()? == game, "Attached to a different game");
    let bytes = dll()?;
    let path = install(&bytes)?;
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let rva = u64::from(pe::export_rva(&bytes, protocol::EXPORT_NAME)?);
    let pid = attached::pid()?.as_u32();
    let base = match find_module(pid, &name)? {
        Some(base) => base,
        None => {
            eject_others(pid, &name)?;
            load_dll(game, &path)?;
            wait_for(Duration::from_secs(10), || find_module(pid, &name))?
                .context("The game could not load the overlay DLL. Check the build with `veyveytool agent overlay bundled`")?
        }
    };
    let buffer = base + rva;
    wait_for(Duration::from_secs(5), || {
        Ok(Overlay::connect(GameMemory, buffer).ok())
    })?
    .context("The overlay DLL loaded but its buffer never became ready")
}

/// Whether the DLL is rendering: its present counter moves within `within`.
pub fn wait_rendering(overlay: &Overlay<GameMemory>, within: Duration) -> Result<bool> {
    let first = overlay.status()?.frames;
    Ok(wait_for(within, || {
        Ok((overlay.status()?.frames != first).then_some(()))
    })?
    .is_some())
}

#[cfg(test)]
mod tests;
