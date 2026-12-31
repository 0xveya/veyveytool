//! In-process Windows x64 mod host DLL for veyveytool.
//!
//! Loaded into the suspended game process by `veyveytool-mod-bootstrap.exe`,
//! initialized via exported `vt_mod_host_init` (outside `DllMain`), and never
//! patches `.text` or `.rdata` of the game executable itself.

pub mod config;
pub mod hook;
pub mod vfs_map;

#[cfg(windows)]
mod big_regulation;
#[cfg(windows)]
mod dl_vfs;
#[cfg(windows)]
mod dll_loader;
#[cfg(windows)]
mod fs_hooks;

#[cfg(windows)]
mod state {
    use crate::config::RuntimeConfig;
    use crate::vfs_map::{self, VfsMap};
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetDriveTypeW,
        GetFileInformationByHandle,
    };

    pub struct HostState {
        pub config: RuntimeConfig,
        pub vfs: VfsMap,
        log: Mutex<Option<File>>,
    }

    static HOST: OnceLock<HostState> = OnceLock::new();
    /// Lines after which the log stops growing.
    const MAX_LINES: usize = 20_000;
    static LINES: AtomicUsize = AtomicUsize::new(0);

    pub fn init(config: RuntimeConfig) -> &'static HostState {
        HOST.get_or_init(|| {
            let log_file = config.log_path.as_deref().and_then(|p| {
                if let Some(parent) = std::path::Path::new(p).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(p)
                    .ok()
            });
            let game_dirs = names_of(&config.game_dir);
            let vfs = VfsMap::build(&game_dirs, &config.asset_dirs, config.save_override.clone());
            HostState {
                config,
                vfs,
                log: Mutex::new(log_file),
            }
        })
    }

    /// The names of the game's folder: Proton can give it to the game as `S:\…`,
    /// while it's `Z:\…` for everyone else.
    fn names_of(game_dir: &str) -> Vec<String> {
        // Removable and fixed ones, as a network drive that's away would hold up
        // the start.
        const LOCAL: [u32; 2] = [2, 3];
        let mut names = vec![game_dir.to_owned()];
        let Some(id) = folder_id(game_dir) else {
            return names;
        };
        let is_local = |drive: &char| {
            let root = [*drive as u16, u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: `root` ends with a zero.
            LOCAL.contains(&unsafe { GetDriveTypeW(root.as_ptr()) })
        };
        for drive in ('C'..='Z').filter(is_local) {
            names.extend(
                vfs_map::names_on_drive(game_dir, drive).filter(|name| folder_id(name) == Some(id)),
            );
        }
        names
    }

    /// Which folder it is on its disk. Wine names a folder after the drive it was
    /// opened by, so the full path doesn't tell.
    fn folder_id(dir: &str) -> Option<u64> {
        let folder = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)
            .ok()?;
        // SAFETY: plain numbers, for which zero is fine.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: the handle is open, and `info` is ours.
        let is_known = unsafe { GetFileInformationByHandle(folder.as_raw_handle(), &mut info) };
        (is_known != 0)
            .then(|| (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow))
    }

    pub fn get() -> Option<&'static HostState> {
        HOST.get()
    }

    pub fn log_line(msg: &str) {
        let Some(host) = HOST.get() else {
            return;
        };
        if LINES.fetch_add(1, Ordering::Relaxed) >= MAX_LINES {
            return;
        }
        if let Ok(mut guard) = host.log.lock()
            && let Some(file) = guard.as_mut()
        {
            let _ = writeln!(file, "{msg}");
            let _ = file.flush();
        }
    }
}

#[cfg(windows)]
mod win_entry {
    use crate::config::RuntimeConfig;
    use crate::{big_regulation, dl_vfs, dll_loader, fs_hooks, state};
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::HINSTANCE;
    use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

    /// Minimal `DllMain`: does zero work under the Windows loader lock.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllMain(
        _module: HINSTANCE,
        reason: u32,
        _reserved: *mut c_void,
    ) -> i32 {
        let _ = reason == DLL_PROCESS_ATTACH;
        1
    }

    /// Invoked by `veyveytool-mod-bootstrap.exe` via `CreateRemoteThread` while
    /// the game's primary thread is still suspended.
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn vt_mod_host_init(_param: *mut c_void) -> u32 {
        let res = std::panic::catch_unwind(init_inner);
        match res {
            Ok(Ok(())) => 1,
            Ok(Err(err)) => {
                state::log_line(&format!("[error] init failed: {err}"));
                0
            }
            Err(_) => {
                state::log_line("[error] panic during vt_mod_host_init");
                0
            }
        }
    }

    fn init_inner() -> Result<(), String> {
        let cfg_path = std::env::var("VEYVEYTOOL_MOD_CONFIG")
            .map_err(|_| "VEYVEYTOOL_MOD_CONFIG not set".to_string())?;
        let raw =
            std::fs::read_to_string(&cfg_path).map_err(|e| format!("read {cfg_path}: {e}"))?;
        let cfg: RuntimeConfig =
            serde_json::from_str(&raw).map_err(|e| format!("parse {cfg_path}: {e}"))?;

        let host = state::init(cfg);
        state::log_line(&format!(
            "[init] game={} vfs_enabled={} msvc2012={} mapped_files={} game_dirs={:?} dlls={} save_override={}",
            host.config.game_id,
            host.config.vfs_enabled,
            host.config.msvc2012,
            host.vfs.len(),
            host.vfs.game_dirs(),
            host.config.dlls.len(),
            host.config
                .save_override
                .as_ref()
                .map_or("none", |s| s.file_name.as_str()),
        ));

        fs_hooks::install()?;
        if host.config.vfs_enabled {
            dl_vfs::arm();
            if !host.config.msvc2012 {
                big_regulation::watch();
            }
        }
        if !host.config.dlls.is_empty() {
            dll_loader::spawn(host.config.dlls.clone());
        }
        state::log_line("[init] ready");
        Ok(())
    }
}
