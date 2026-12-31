//! Persistent updater configuration (`update.toml`), shared by the GUI and CLI.
use crate::Provenance;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How updates are obtained and applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateMode {
    /// Fetch a git checkout and build from source with Cargo.
    #[default]
    Source,
    /// Swap in a prebuilt binary from a local file, folder, or HTTP(S) URL.
    Binary,
    /// Download the newest GitHub release.
    Release,
}

impl UpdateMode {
    /// How a build updates until something else is chosen: the way it came.
    fn default_for(provenance: &Provenance) -> Self {
        if provenance.kind == "release" {
            Self::Release
        } else {
            Self::Source
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Binary => "binary",
            Self::Release => "release",
        }
    }

    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "source" => Ok(Self::Source),
            "binary" => Ok(Self::Binary),
            "release" => Ok(Self::Release),
            other => bail!(
                "Unknown update mode {other:?} (expected \"release\", \"source\" or \"binary\")"
            ),
        }
    }
}

/// User-configured updater paths and mode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateConfig {
    pub mode: UpdateMode,
    /// Automatically install updates and restart the desktop app.
    pub auto_update: bool,
    /// Git checkout folder for Source updates. When set, the updater builds
    /// here and keeps `<repo_dir>/target` across updates for incremental builds.
    pub repo_dir: Option<PathBuf>,
    /// Prebuilt binary source for Binary updates: a file path, a folder
    /// containing `veyveytool[.exe]`, or an `http://` / `https://` URL.
    pub binary_path: Option<String>,
}

impl UpdateConfig {
    /// What a build does until something else is saved.
    pub fn default_for(provenance: &Provenance) -> Self {
        Self {
            mode: UpdateMode::default_for(provenance),
            ..Self::default()
        }
    }

    /// Why updates of this kind can't install themselves unasked: anyone on
    /// the way could answer a plain `http://` address.
    pub fn no_auto_update(&self) -> Option<&'static str> {
        let plain = self.mode == UpdateMode::Binary
            && (self.normalized_binary_path()).is_some_and(|path| path.starts_with("http://"));
        plain.then_some("Automatic updates need an https:// address or a file")
    }

    /// Configured repo folder with leading `~` expanded, or `None` when blank.
    pub fn normalized_repo_dir(&self) -> Option<PathBuf> {
        let raw = self.repo_dir.as_ref()?.to_string_lossy();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        Some(expand_tilde(trimmed))
    }

    /// Configured binary path or URL, or `None` when blank.
    pub fn normalized_binary_path(&self) -> Option<String> {
        let trimmed = self.binary_path.as_deref()?.trim();
        if trimmed.is_empty() {
            return None;
        }
        if is_url(trimmed) {
            Some(trimmed.to_owned())
        } else {
            Some(expand_tilde(trimmed).to_string_lossy().into_owned())
        }
    }
}

pub(crate) fn is_url(s: &str) -> bool {
    s.starts_with("https://") || s.starts_with("http://")
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if raw == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    PathBuf::from(raw)
}

/// Default location of the updater config file (`update.toml`).
pub fn config_path() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("VEYVEYTOOL_UPDATE_CONFIG")
        && !custom.is_empty()
    {
        return Some(PathBuf::from(custom));
    }
    Some(
        veyveytool_folders::config_dir()?
            .join("veyveytool")
            .join("update.toml"),
    )
}

/// What `update.toml` holds. What it leaves out keeps this build's default.
#[derive(Default, Serialize, Deserialize)]
struct Stored {
    mode: Option<UpdateMode>,
    auto_update: Option<bool>,
    repo_dir: Option<PathBuf>,
    binary_path: Option<String>,
}

/// Load the saved updater configuration on top of the defaults for this build.
pub fn load_config(provenance: &Provenance) -> Result<UpdateConfig> {
    let defaults = UpdateConfig::default_for(provenance);
    match config_path() {
        Some(path) => load_config_from(&path, defaults),
        None => Ok(defaults),
    }
}

/// Save the updater configuration to [`config_path`].
pub fn save_config(config: &UpdateConfig) -> Result<()> {
    let path = config_path().context("Couldn't determine config directory")?;
    save_config_to(&path, config)
}

fn read(path: &Path) -> Result<Stored> {
    let text = match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Stored::default()),
        text => text.with_context(|| format!("Read {}", path.display()))?,
    };
    toml::from_str(&text).with_context(|| format!("Read {}", path.display()))
}

pub(crate) fn load_config_from(path: &Path, defaults: UpdateConfig) -> Result<UpdateConfig> {
    let stored = read(path)?;
    Ok(UpdateConfig {
        mode: stored.mode.unwrap_or(defaults.mode),
        auto_update: stored.auto_update.unwrap_or(defaults.auto_update),
        repo_dir: stored.repo_dir.or(defaults.repo_dir),
        binary_path: stored.binary_path.or(defaults.binary_path),
    })
}

pub(crate) fn save_config_to(path: &Path, config: &UpdateConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Create config folder {}", parent.display()))?;
    }
    if read(path).is_err() {
        // Whoever wrote it by hand gets it back.
        let kept = path.with_added_extension("invalid");
        std::fs::rename(path, &kept).with_context(|| format!("Keep {}", kept.display()))?;
    }
    let set = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
    let stored = Stored {
        mode: Some(config.mode),
        auto_update: Some(config.auto_update),
        repo_dir: (config.repo_dir.as_ref())
            .and_then(|dir| set(&dir.to_string_lossy()))
            .map(PathBuf::from),
        binary_path: config.binary_path.as_deref().and_then(set),
    };
    let text = toml::to_string(&stored)?;
    std::fs::write(path, format!("# veyveytool updater settings\n{text}"))
        .with_context(|| format!("Write updater config {}", path.display()))
}
