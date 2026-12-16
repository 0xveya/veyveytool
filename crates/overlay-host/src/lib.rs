//! Puts veyveytool's overlay DLL into the game gubtool is attached to and
//! connects to its draw-list buffer.
//!
//! Loading: the DLL is written to the cache folder under a content-hashed
//! name and loaded with `LoadLibraryW` by gubtool's worker DLL (its
//! `LoadLibrary` request), with the path written into the game's gubtool code
//! cave. Under Wine the path is the `Z:\…` form of the Linux path.
//!
//! Handshake: the DLL exports its buffer as `VEYVEYTOOL_OVERLAY`. The app
//! finds the DLL's base in the game's module list (`/proc/<pid>/maps` under
//! Wine, a Toolhelp snapshot on Windows) and adds the export's RVA, read from
//! the same DLL file. Nothing is scanned and nothing has to be passed in.
use anyhow::{Context, Result, bail, ensure};
use gubtool_bindings::{Game, attached};
use gubtool_core::sys;
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use veyveytool_overlay::{Overlay, RemoteMemory, protocol};

pub mod modules;
pub mod pe;

pub use veyveytool_overlay as overlay;

static BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/overlay.dll"));
const FILE_PREFIX: &str = "veyveytool-overlay-";

/// The game memory gubtool is attached to.
#[derive(Clone, Copy, Debug, Default)]
pub struct GameMemory;

fn io_error(e: impl std::fmt::Display) -> std::io::Error {
    std::io::Error::other(e.to_string())
}

impl RemoteMemory for GameMemory {
    fn read(&self, address: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let at = address + done as u64;
            let rest = &mut buf[done..];
            if rest.len() >= 256 {
                rest[..256].copy_from_slice(&sys::read::<[u8; 256]>(at).map_err(io_error)?);
                done += 256;
            } else if rest.len() >= 16 {
                rest[..16].copy_from_slice(&sys::read::<[u8; 16]>(at).map_err(io_error)?);
                done += 16;
            } else {
                rest[0] = sys::read::<u8>(at).map_err(io_error)?;
                done += 1;
            }
        }
        Ok(())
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
    Ok(dirs::cache_dir()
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

fn read_u16(address: u64) -> Result<u16> {
    Ok(sys::read::<u16>(address)?)
}

/// DSR's gubtool cave: its bootstrap gap after the first executable section
/// with room records the allocation (see gubtool's `darksouls1/src/mem.rs`).
fn ds1_cave() -> Result<Option<u64>> {
    let base = attached::module_base();
    let mut headers = vec![0u8; 0x1000];
    GameMemory.read(base, &mut headers)?;
    let section = pe::sections(&headers)?.into_iter().find(|s| {
        s.characteristics & pe::SECTION_EXECUTE != 0
            && (0x1000 - (s.virtual_address + s.virtual_size) % 0x1000) % 0x1000 >= 0x300
    });
    let Some(section) = section else {
        return Ok(None);
    };
    let gap = base + u64::from(section.virtual_address + section.virtual_size);
    let magic = sys::read::<u64>(gap + 0x100)?;
    let allocation = sys::read::<u64>(gap + 0x108)?;
    Ok((magic == u64::from_le_bytes(*b"GUBDSR01") && allocation != 0).then_some(allocation))
}

/// Where gubtool's worker keeps its port, and room for a DLL path, per game
/// (mirrors gubtool's `offsets/code_cave.rs`).
fn worker_cave(game: Game) -> Result<(u64, u64, usize)> {
    let base = attached::module_base();
    Ok(match game {
        Game::EldenRing => (base + 0x400_0000, base + 0x400_3000, 0x208),
        Game::DarkSouls3 => (base + 0x4cc_f4ed, base + 0x4cc_f5ed, 0x208),
        Game::DarkSouls2 => {
            ensure!(
                !attached::is_32(),
                "The overlay needs 64-bit Dark Souls II (Scholar of the First Sin)"
            );
            (base + 0x180_0000, base + 0x180_3000, 0x208)
        }
        Game::DarkSouls1 => {
            let cave = match ds1_cave()? {
                Some(cave) => cave,
                None => {
                    wake_worker(game);
                    ds1_cave()?.context("gubtool's DSR helper is not set up")?
                }
            };
            (cave, cave + 0x100, 0x300)
        }
        Game::Bloodborne => bail!("The overlay is not available for Bloodborne"),
    })
}

/// Have gubtool start its worker in the game.
fn wake_worker(game: Game) {
    let _ = match game {
        // A plain event flag read runs a thunk on the worker.
        Game::DarkSouls1 => gubtool_bindings::darksouls1::event::get_event(16).map(drop),
        Game::EldenRing => gubtool_bindings::eldenring::worker_port().map(drop),
        Game::DarkSouls3 => gubtool_bindings::darksouls3::worker_port().map(drop),
        Game::DarkSouls2 => gubtool_bindings::darksouls2::worker_port().map(drop),
        Game::Bloodborne => Ok(()),
    };
}

/// Load a DLL into the attached game through gubtool's worker.
pub fn load_dll(game: Game, path: &Path) -> Result<()> {
    ensure!(attached::game()? == game, "Attached to a different game");
    let (port_address, path_address, room) = worker_cave(game)?;
    let mut port = read_u16(port_address)?;
    if port == 0 {
        wake_worker(game);
        port = read_u16(port_address)?;
    }
    ensure!(
        port != 0,
        "gubtool's helper is not running in the game yet; use any practice command once, then try again"
    );
    let wide = game_path(path);
    let bytes: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
    ensure!(
        bytes.len() <= room,
        "The overlay DLL path is too long: {}",
        path.display()
    );
    sys::write_bytes(path_address, &bytes)?;
    match sys::ipc::send_dll_request(port, path_address) {
        // LoadLibraryW may take longer than the worker's reply timeout.
        Ok(()) | Err(sys::ipc::ipc_error::IpcError::NoResponse) => Ok(()),
        Err(e) => Err(e).context("gubtool's helper refused to load the overlay"),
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
/// until they are gone, so two copies never hook the same swap chain. A copy
/// that never rendered (its hooks never fired) cannot unload itself and is
/// left behind harmlessly.
fn eject_others(pid: u32, ours: &str) -> Result<()> {
    let dir = cache_dir()?;
    let others: Vec<String> = modules::list(pid)?
        .into_iter()
        .filter(|m| m.name.starts_with(FILE_PREFIX) && !m.name.eq_ignore_ascii_case(ours))
        .filter_map(|m| {
            let bytes = std::fs::read(dir.join(&m.name)).ok()?;
            let rva = pe::export_rva(&bytes, protocol::EXPORT_NAME).ok()?;
            let mut overlay = Overlay::connect(GameMemory, m.base + u64::from(rva)).ok()?;
            overlay.eject().ok()?;
            (overlay.status().ok()?.frames != 0).then_some(m.name)
        })
        .collect();
    for name in others {
        wait_for(Duration::from_secs(5), || {
            Ok(find_module(pid, &name)?.is_none().then_some(()))
        })?
        .with_context(|| {
            format!("The previous overlay ({name}) did not unload; is the game rendering?")
        })?;
    }
    Ok(())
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
                .context("The game did not load the overlay DLL")?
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
