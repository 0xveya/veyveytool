//! Decrypt and read BND4 version metadata from Elden Ring and Dark Souls III
//! `regulation.bin` files to warn before launching mismatched regulations.

use anyhow::{Context, Result, bail, ensure};
use std::{fmt, fs, path::Path};
use veyveytool_launch::LaunchGame;
use veyveytool_params::{Layout, decrypt_regulation};

/// Parsed BND4 version tag from a `regulation.bin` (e.g. `"11730034"` -> `1.17.3`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegulationVersion {
    /// Raw 8-byte ASCII version tag from the BND4 header (trimmed of NULs).
    pub raw: String,
    /// Human-readable game version (e.g. `"1.17.3"` or raw fallback).
    pub display: String,
    /// Comparable `(major, minor)` pair when parsed (e.g. `(1, 17)`).
    pub major_minor: Option<(u32, u32)>,
}

impl fmt::Display for RegulationVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display)
    }
}

/// Result of comparing a mod's `regulation.bin` against the installed game's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegulationCheck {
    /// Versions match (or no regulation override is present).
    Match { version: RegulationVersion },
    /// Mod's regulation targets a different game version than installed.
    Mismatch {
        mod_version: RegulationVersion,
        game_version: RegulationVersion,
    },
    /// Mod's `regulation.bin` could not be decrypted as this game's format
    /// (corrupt or belongs to a different game).
    Unreadable { reason: String },
}

fn layout_for(game: LaunchGame) -> Option<Layout> {
    match game {
        LaunchGame::EldenRing => Some(Layout::Er),
        LaunchGame::DarkSouls3 => Some(Layout::Ds3),
        _ => None,
    }
}

/// Decrypt `path` as `game`'s `regulation.bin` and read its BND4 header version.
pub fn read_version(path: &Path, game: LaunchGame) -> Result<RegulationVersion> {
    let Some(layout) = layout_for(game) else {
        bail!("{} does not use encrypted regulation.bin", game.label());
    };
    let data = fs::read(path).with_context(|| format!("Read {}", path.display()))?;
    let bnd = decrypt_regulation(&data, layout)
        .with_context(|| format!("Decrypt {} as {}", path.display(), game.label()))?;
    parse_bnd4_version(&bnd)
}

/// Try to guess whether `path` is an Elden Ring or Dark Souls III `regulation.bin`.
pub fn detect_regulation_game(path: &Path) -> Option<LaunchGame> {
    let data = fs::read(path).ok()?;
    for (game, layout) in [
        (LaunchGame::EldenRing, Layout::Er),
        (LaunchGame::DarkSouls3, Layout::Ds3),
    ] {
        if let Ok(bnd) = decrypt_regulation(&data, layout)
            && bnd.starts_with(b"BND4")
        {
            return Some(game);
        }
    }
    None
}

/// Parse the 8-byte ASCII version tag at offset `0x18..0x20` of a BND4 header.
pub fn parse_bnd4_version(bnd: &[u8]) -> Result<RegulationVersion> {
    ensure!(
        bnd.len() >= 0x20 && &bnd[..4] == b"BND4",
        "Not a valid BND4 regulation"
    );
    let raw_bytes = &bnd[0x18..0x20];
    let raw = String::from_utf8_lossy(raw_bytes)
        .trim_matches('\0')
        .trim()
        .to_owned();
    ensure!(!raw.is_empty(), "Missing BND4 version string");
    Ok(format_version(&raw))
}

fn format_version(raw: &str) -> RegulationVersion {
    // FromSoftware encodes ER versions like "11730034" (1.17.3) or "11601000" (1.16.0).
    let digits = raw.as_bytes();
    if digits.len() >= 4 && digits.iter().all(u8::is_ascii_digit) {
        let major = (digits[0] - b'0') as u32;
        let minor = ((digits[1] - b'0') as u32) * 10 + (digits[2] - b'0') as u32;
        let patch = (digits[3] - b'0') as u32;
        let display = if patch > 0 {
            format!("{major}.{minor}.{patch}")
        } else {
            format!("{major}.{minor}")
        };
        return RegulationVersion {
            raw: raw.to_owned(),
            display,
            major_minor: Some((major, minor)),
        };
    }
    RegulationVersion {
        raw: raw.to_owned(),
        display: raw.to_owned(),
        major_minor: None,
    }
}

/// Compare `mod_reg` against `game_reg` for `game`.
pub fn check_regulation_version(
    mod_reg: &Path,
    game_reg: &Path,
    game: LaunchGame,
) -> Option<RegulationCheck> {
    layout_for(game)?;
    let mod_ver = match read_version(mod_reg, game) {
        Ok(v) => v,
        Err(err) => {
            return Some(RegulationCheck::Unreadable {
                reason: format!("{err:#}"),
            });
        }
    };
    let Ok(game_ver) = read_version(game_reg, game) else {
        return Some(RegulationCheck::Match { version: mod_ver });
    };
    let compatible = match (mod_ver.major_minor, game_ver.major_minor) {
        (Some(a), Some(b)) => a == b,
        _ => mod_ver.raw == game_ver.raw,
    };
    if compatible {
        Some(RegulationCheck::Match { version: mod_ver })
    } else {
        Some(RegulationCheck::Mismatch {
            mod_version: mod_ver,
            game_version: game_ver,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elden_ring_bnd4_version_tags() {
        let mut bnd = vec![0u8; 0x40];
        bnd[..4].copy_from_slice(b"BND4");
        bnd[0x18..0x20].copy_from_slice(b"11730034");
        let v1 = parse_bnd4_version(&bnd).unwrap();
        assert_eq!(v1.display, "1.17.3");
        assert_eq!(v1.major_minor, Some((1, 17)));

        bnd[0x18..0x20].copy_from_slice(b"11601000");
        let v2 = parse_bnd4_version(&bnd).unwrap();
        assert_eq!(v2.display, "1.16");
        assert_eq!(v2.major_minor, Some((1, 16)));
        assert_ne!(v1.major_minor, v2.major_minor);
    }
}
