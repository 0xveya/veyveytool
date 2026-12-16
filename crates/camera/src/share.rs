//! Versioned JSON and compact share-code import/export for camera paths.
use super::*;
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

pub const SHARE_FORMAT: &str = "veyveytool.camera-path";
pub const SHARE_VERSION: u32 = 1;
pub const SHARE_PREFIX: &str = "vvcam1:";
/// Discord's per-message character limit for regular accounts.
pub const DISCORD_LIMIT: usize = 2000;
/// Refuse codes longer than this before decoding anything.
pub const MAX_CODE: usize = 1 << 20;
/// Refuse to inflate payloads beyond this size.
const MAX_DECODED: u64 = 1 << 20;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SharedPath {
    pub format: String,
    pub version: u32,
    pub game: String,
    pub path: CameraPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    version: Option<u32>,
    game: Option<String>,
}

impl SharedPath {
    pub fn new(game: impl Into<String>, path: CameraPath, notes: Option<String>) -> Self {
        Self {
            format: SHARE_FORMAT.to_owned(),
            version: SHARE_VERSION,
            game: game.into(),
            path,
            notes: notes.filter(|n| !n.trim().is_empty()),
        }
    }

    /// Pretty-printed JSON suitable for `.json` files.
    pub fn to_json(&self) -> Result<String> {
        serde_json::to_string_pretty(self).context("Serialize camera path")
    }

    /// Parse and validate a versioned JSON camera path for `expected_game`.
    pub fn from_json(json: &str, expected_game: &str) -> Result<Self> {
        ensure!(
            json.len() as u64 <= MAX_DECODED,
            "Camera path file is larger than {} KB; refusing it",
            MAX_DECODED / 1024
        );
        let header: Header =
            serde_json::from_str(json).context("Invalid camera path JSON")?;
        match header.format.as_deref() {
            Some(SHARE_FORMAT) => {}
            Some(other) => bail!(
                "Unsupported camera path format {other:?} (expected {SHARE_FORMAT:?})"
            ),
            None => bail!("Not a veyveytool camera path file (missing format field)"),
        }
        match header.version {
            Some(v) if v == SHARE_VERSION => {}
            Some(0) => bail!("Unsupported camera path version 0"),
            Some(v) => bail!(
                "Camera path version {v} is newer than this version of veyveytool supports (v{SHARE_VERSION}); update veyveytool to import it"
            ),
            None => bail!("Camera path is missing a format version"),
        }
        match header.game.as_deref() {
            Some(game) if game == expected_game => {}
            Some(other) => bail!("This camera path is for {other:?}, not {expected_game:?}"),
            None => bail!("Camera path is missing a game identifier"),
        }
        let mut shared: Self =
            serde_json::from_str(json).context("Camera path data is damaged or incomplete")?;
        shared.path.validate_and_normalize()?;
        Ok(shared)
    }

    /// Compact chat-friendly share code (`vvcam1:<deflated-base64url>`).
    pub fn to_code(&self) -> Result<String> {
        let json = serde_json::to_vec(self).context("Serialize camera path")?;
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(&json)?;
        let compressed = encoder.finish()?;
        Ok(format!(
            "{SHARE_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(compressed)
        ))
    }

    /// Decode and validate a `vvcam1:` share code (tolerating chat whitespace and code fences).
    pub fn from_code(code: &str, expected_game: &str) -> Result<Self> {
        if code.len() > MAX_CODE * 2 {
            bail!("That is far too long to be a camera path share code");
        }
        let cleaned = clean_code(code);
        if cleaned.len() > MAX_CODE {
            bail!("That is far too long to be a camera path share code");
        }
        let payload_str = if let Some(rest) = cleaned.strip_prefix(SHARE_PREFIX) {
            rest
        } else if let Some((prefix, _)) = cleaned.split_once(':')
            && prefix.starts_with("vvcam")
        {
            bail!(
                "Camera path share code {prefix:?} is from an unsupported version; update veyveytool to import it"
            );
        } else {
            bail!("Not a camera path share code (expected prefix {SHARE_PREFIX})");
        };
        let compressed = URL_SAFE_NO_PAD
            .decode(payload_str)
            .context("The share code is incomplete or damaged")?;
        let mut json_bytes = Vec::new();
        DeflateDecoder::new(compressed.as_slice())
            .take(MAX_DECODED + 1)
            .read_to_end(&mut json_bytes)
            .context("The share code is incomplete or damaged")?;
        if json_bytes.len() as u64 > MAX_DECODED {
            bail!(
                "The share code unpacks to more than {} KB; refusing it",
                MAX_DECODED / 1024
            );
        }
        let json = String::from_utf8(json_bytes)
            .context("The share code is incomplete or damaged")?;
        Self::from_json(&json, expected_game)
    }

    /// Parse either a `vvcam1:` share code or raw JSON.
    pub fn from_text(text: &str, expected_game: &str) -> Result<Self> {
        let trimmed = text.trim();
        if trimmed.starts_with('{') {
            Self::from_json(trimmed, expected_game)
        } else {
            Self::from_code(trimmed, expected_game)
        }
    }
}

/// Strip surrounding Markdown code fences and all whitespace from a pasted share code.
fn clean_code(text: &str) -> String {
    text.trim()
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim_matches('`')
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

/// Describe a share code's length relative to Discord's message limit.
pub fn share_size_note(code: &str) -> String {
    let length = code.chars().count();
    if length <= DISCORD_LIMIT {
        format!("{length} characters, fits in one Discord message")
    } else {
        format!(
            "{length} characters, longer than Discord's {DISCORD_LIMIT}-character limit; share it as a file"
        )
    }
}

/// Choose a unique path name, appending `" 2"`, `" 3"`, ... on clash.
pub fn unique_path_name(existing: &[impl AsRef<str>], desired: &str) -> String {
    let base = desired.trim();
    let base = if base.is_empty() {
        "Imported path"
    } else {
        base
    };
    let taken = |candidate: &str| existing.iter().any(|name| name.as_ref() == candidate);
    if !taken(base) {
        return base.to_owned();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base} {n}");
        if !taken(&candidate) {
            return candidate;
        }
        n += 1;
    }
}
