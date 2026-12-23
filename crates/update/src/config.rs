//! Persistent updater configuration (`update.toml`), shared by the GUI and CLI.
use crate::Provenance;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// How updates are obtained and applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
    Some(dirs::config_dir()?.join("veyveytool").join("update.toml"))
}

/// Load the saved updater configuration, or the defaults for this build.
pub fn load_config(provenance: &Provenance) -> UpdateConfig {
    let defaults = UpdateConfig {
        mode: UpdateMode::default_for(provenance),
        ..UpdateConfig::default()
    };
    config_path()
        .and_then(|path| load_config_from(&path, defaults.clone()).ok())
        .unwrap_or(defaults)
}

/// Save the updater configuration to [`config_path`].
pub fn save_config(config: &UpdateConfig) -> Result<()> {
    let path = config_path().context("Couldn't determine config directory")?;
    save_config_to(&path, config)
}

pub(crate) fn load_config_from(path: &Path, defaults: UpdateConfig) -> Result<UpdateConfig> {
    if !path.is_file() {
        return Ok(defaults);
    }
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("Read updater config {}", path.display()))?;
    Ok(parse_config_toml(&text, defaults))
}

pub(crate) fn save_config_to(path: &Path, config: &UpdateConfig) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("Create config folder {}", parent.display()))?;
    }
    let content = format_config_toml(config);
    std::fs::write(path, content)
        .with_context(|| format!("Write updater config {}", path.display()))?;
    Ok(())
}

fn escape_toml(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn unescape_toml(raw: &str) -> String {
    let s = raw.trim();
    if let Some(inner) = s.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => out.push('\\'),
                }
            } else {
                out.push(ch);
            }
        }
        out
    } else if let Some(inner) = s.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        inner.to_owned()
    } else {
        s.to_owned()
    }
}

pub(crate) fn format_config_toml(config: &UpdateConfig) -> String {
    let mut out = String::new();
    out.push_str("# veyveytool updater settings\n");
    out.push_str(&format!("mode = {}\n", escape_toml(config.mode.as_str())));
    out.push_str(&format!("auto_update = {}\n", config.auto_update));
    if let Some(dir) = &config.repo_dir {
        let text = dir.to_string_lossy();
        if !text.trim().is_empty() {
            out.push_str(&format!("repo_dir = {}\n", escape_toml(text.trim())));
        }
    }
    if let Some(bin) = &config.binary_path
        && !bin.trim().is_empty()
    {
        out.push_str(&format!("binary_path = {}\n", escape_toml(bin.trim())));
    }
    out
}

/// What `text` sets, on top of `cfg`.
pub(crate) fn parse_config_toml(text: &str, mut cfg: UpdateConfig) -> UpdateConfig {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let value = unescape_toml(val);
        match key.trim() {
            "auto_update" => cfg.auto_update = val.trim() == "true",
            "mode" if !value.is_empty() => {
                if let Ok(m) = UpdateMode::parse(&value) {
                    cfg.mode = m;
                }
            }
            "repo_dir" if !value.trim().is_empty() => {
                cfg.repo_dir = Some(PathBuf::from(value.trim()));
            }
            "binary_path" if !value.trim().is_empty() => {
                cfg.binary_path = Some(value.trim().to_owned());
            }
            _ => {}
        }
    }
    cfg
}
