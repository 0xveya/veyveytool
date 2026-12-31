//! Host tool availability detection (MangoHud, GameMode, gamescope, HDR).
//! Only reports tools relevant to the running operating system.

use std::path::{Path, PathBuf};

/// Optional launch wrappers and capabilities detected on this machine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SystemTools {
    /// Linux: path to `mangohud`, when installed.
    pub mangohud: Option<PathBuf>,
    /// Linux: whether the MangoHud Vulkan implicit layer is installed.
    pub mangohud_vulkan_layer: bool,
    /// Linux: path to `gamemoderun`, when installed.
    pub gamemode: Option<PathBuf>,
    /// Linux: path to `gamescope`, when installed.
    pub gamescope: Option<PathBuf>,
    /// Linux: whether HDR options are applicable on this OS.
    pub hdr_supported: bool,
}

impl SystemTools {
    /// Probe the current system's `PATH` and Vulkan layers.
    pub fn detect() -> Self {
        #[cfg(target_os = "linux")]
        {
            let path_env = std::env::var_os("PATH");
            let mut tools = Self::detect_with_path(path_env.as_deref());
            tools.mangohud_vulkan_layer = has_mangohud_vulkan_layer();
            tools.hdr_supported = true;
            tools
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self::default()
        }
    }

    /// Detect Linux wrappers from an explicit `PATH` value (used by tests too).
    pub fn detect_with_path(path_env: Option<&std::ffi::OsStr>) -> Self {
        let Some(path_env) = path_env else {
            return Self::default();
        };
        let dirs: Vec<PathBuf> = std::env::split_paths(path_env).collect();
        Self {
            mangohud: find_executable("mangohud", &dirs),
            mangohud_vulkan_layer: false,
            gamemode: find_executable("gamemoderun", &dirs),
            gamescope: find_executable("gamescope", &dirs),
            hdr_supported: cfg!(target_os = "linux"),
        }
    }

    pub fn has_mangohud(&self) -> bool {
        self.mangohud.is_some() || self.mangohud_vulkan_layer
    }

    pub fn has_gamemode(&self) -> bool {
        self.gamemode.is_some()
    }

    pub fn has_gamescope(&self) -> bool {
        self.gamescope.is_some()
    }
}

fn find_executable(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && (meta.permissions().mode() & 0o111) != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

#[cfg(target_os = "linux")]
fn has_mangohud_vulkan_layer() -> bool {
    let dirs = [
        Path::new("/usr/share/vulkan/implicit_layer.d"),
        Path::new("/usr/local/share/vulkan/implicit_layer.d"),
        Path::new("/etc/vulkan/implicit_layer.d"),
    ];
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name
                .to_string_lossy()
                .to_ascii_lowercase()
                .contains("mangohud")
            {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_only_installed_wrappers_in_path() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let mh = dir.path().join("mangohud");
        std::fs::write(&mh, "#!/bin/sh\n")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&mh, std::fs::Permissions::from_mode(0o755))?;
        }
        let tools = SystemTools::detect_with_path(Some(dir.path().as_os_str()));
        assert_eq!(tools.mangohud, Some(mh));
        assert!(tools.has_mangohud());
        assert!(!tools.has_gamemode());
        assert!(!tools.has_gamescope());
        Ok(())
    }
}
