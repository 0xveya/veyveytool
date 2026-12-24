//! Loaded modules of the game process, by file name.
use anyhow::Result;

/// A module loaded in the game: its file name and base address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub base: u64,
}

/// Parse `/proc/<pid>/maps`: Wine maps every PE image's header page from its
/// file at offset 0, so the start of that mapping is the module base.
pub fn parse_maps(maps: &str) -> Vec<Module> {
    let mut modules: Vec<Module> = Vec::new();
    for line in maps.lines() {
        let mut rest = line;
        let mut fields = [""; 5];
        for field in &mut fields {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            *field = &rest[..end];
            rest = &rest[end..];
        }
        // The kernel adds this once the file is gone from the disk. The module
        // is as loaded as before.
        let path = rest.trim();
        let path = path.strip_suffix(" (deleted)").unwrap_or(path);
        if path.is_empty() || u64::from_str_radix(fields[2], 16) != Ok(0) {
            continue;
        }
        let Some(start) = fields[0]
            .split('-')
            .next()
            .and_then(|s| u64::from_str_radix(s, 16).ok())
        else {
            continue;
        };
        let name = path.rsplit('/').next().unwrap_or(path).to_owned();
        if !name.to_ascii_lowercase().ends_with(".dll") {
            continue;
        }
        if let Some(existing) = modules.iter_mut().find(|m| m.name == name) {
            existing.base = existing.base.min(start);
        } else {
            modules.push(Module { name, base: start });
        }
    }
    modules
}

#[cfg(unix)]
pub fn list(pid: u32) -> Result<Vec<Module>> {
    use anyhow::Context;
    let maps = std::fs::read_to_string(format!("/proc/{pid}/maps"))
        .with_context(|| format!("read /proc/{pid}/maps"))?;
    Ok(parse_maps(&maps))
}

#[cfg(windows)]
pub fn list(pid: u32) -> Result<Vec<Module>> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW, Module32NextW, TH32CS_SNAPMODULE,
        TH32CS_SNAPMODULE32,
    };
    // SAFETY: plain snapshot walk with a correctly sized entry.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        anyhow::ensure!(
            snapshot != INVALID_HANDLE_VALUE,
            "could not list the game's modules"
        );
        let mut entry: MODULEENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<MODULEENTRY32W>() as u32;
        let mut modules = Vec::new();
        let mut more = Module32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry
                .szModule
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szModule.len());
            modules.push(Module {
                name: String::from_utf16_lossy(&entry.szModule[..len]),
                base: entry.modBaseAddr as u64,
            });
            more = Module32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        Ok(modules)
    }
}
