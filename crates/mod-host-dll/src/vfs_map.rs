//! Case-insensitive VFS override map, compact 7-char SSO UIDs, and savefile
//! redirection matching.

use crate::config::SaveOverrideSpec;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Compact 7-character UNC prefix (`\\v` + 4 base-36 digits) that fits inside
/// MSVC `std::wstring` SSO inline storage (`cap = 7`, 8 UTF-16 code units with
/// NUL) while indexing up to 1,679,616 files without allocating in the game heap.
pub const UID_LEN: usize = 7;

#[derive(Clone, Debug)]
pub struct OverrideEntry {
    pub display: String,
    pub wide_z: Vec<u16>,
}

impl OverrideEntry {
    fn from_path(path: &str) -> Self {
        let wide_z: Vec<u16> = path.encode_utf16().chain([0]).collect();
        Self {
            display: path.to_string(),
            wide_z,
        }
    }
}

pub struct VfsMap {
    /// The names of the game's folder, lowercase with forward slashes and a
    /// trailing `/`.
    game_dirs: Vec<String>,
    /// Key: lowercased `/` relative asset path (e.g. `parts/am_m_1100.partsbnd.dcx`).
    by_rel: HashMap<String, usize>,
    entries: Vec<OverrideEntry>,
    save_override: Option<SaveOverrideSpec>,
}

impl VfsMap {
    pub fn build(
        game_dirs: &[String],
        asset_dirs: &[String],
        save_override: Option<SaveOverrideSpec>,
    ) -> Self {
        let mut prefixes: Vec<String> = Vec::new();
        for dir in game_dirs {
            let mut prefix = normalize_slashes_lower(dir);
            if !prefix.ends_with('/') {
                prefix.push('/');
            }
            if prefix != "/" && !prefixes.contains(&prefix) {
                prefixes.push(prefix);
            }
        }
        let mut by_rel = HashMap::new();
        let mut entries = Vec::new();

        for dir in asset_dirs {
            let root = Path::new(dir);
            if !root.is_dir() {
                continue;
            }
            let mut stack = vec![root.to_path_buf()];
            while let Some(cur) = stack.pop() {
                let Ok(rd) = fs::read_dir(&cur) else {
                    continue;
                };
                for item in rd.flatten() {
                    let path = item.path();
                    let Ok(ft) = item.file_type() else {
                        continue;
                    };
                    if ft.is_dir() {
                        stack.push(path);
                    } else if ft.is_file() {
                        let Ok(rel) = path.strip_prefix(root) else {
                            continue;
                        };
                        let rel_norm = normalize_rel(rel);
                        if rel_norm.is_empty() || is_ignored_asset(&rel_norm) {
                            continue;
                        }
                        if by_rel.contains_key(&rel_norm) {
                            // Upper mod in `asset_dirs` wins.
                            continue;
                        }
                        let idx = entries.len();
                        let disk_str = path.to_string_lossy().into_owned();
                        entries.push(OverrideEntry::from_path(&disk_str));
                        by_rel.insert(rel_norm, idx);
                    }
                }
            }
        }

        Self {
            game_dirs: prefixes,
            by_rel,
            entries,
            save_override,
        }
    }

    pub fn game_dirs(&self) -> &[String] {
        &self.game_dirs
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Look up a FromSoftware virtual path (after `DlDeviceManager::expand_path`,
    /// e.g. `data0:/parts/am_m_1100.partsbnd.dcx` or `data0:\regulation.bin`).
    pub fn virtual_index(&self, vfs_path: &str) -> Option<usize> {
        let key = vfs_path_to_key(vfs_path)?;
        self.by_rel.get(&key).copied()
    }

    pub fn entry(&self, idx: usize) -> Option<&OverrideEntry> {
        self.entries.get(idx)
    }

    /// Resolve a 7-char SSO UID (`\\v0000`) back to its real disk path entry.
    pub fn resolve_uid(&self, path: &str) -> Option<&OverrideEntry> {
        let idx = parse_uid(path)?;
        self.entries.get(idx)
    }

    /// Resolve a direct disk path (e.g. `Z:\...\ELDEN RING\Game\regulation.bin`
    /// or `regulation.bin`) to an override entry.
    pub fn resolve_disk(&self, path: &str) -> Option<&OverrideEntry> {
        if let Some(entry) = self.resolve_uid(path) {
            return Some(entry);
        }
        let norm = normalize_slashes_lower(path);
        let inside = |dir: &String| norm.strip_prefix(dir);
        let rel = if let Some(stripped) = self.game_dirs.iter().find_map(inside) {
            stripped
        } else if let Some(stripped) = norm.strip_prefix("./") {
            stripped
        } else {
            norm.as_str()
        };
        let idx = *self.by_rel.get(rel)?;
        self.entries.get(idx)
    }

    /// If `path` is a save file in the game's save directory and isolated saves
    /// are enabled, return `(redirected_path, should_seed_from_original)`.
    pub fn resolve_save_override(&self, path: &str) -> Option<(String, bool)> {
        let spec = self.save_override.as_ref()?;
        let norm = normalize_slashes_lower(path);
        if !is_save_directory_path(&norm) {
            return None;
        }
        let (sep_idx, file_lower) = match norm.rfind('/') {
            Some(i) => (Some(i), &norm[i + 1..]),
            None => (None, norm.as_str()),
        };
        let target_lower = spec.file_name.to_ascii_lowercase();
        let target_bak_lower = format!("{target_lower}.bak");
        if file_lower == target_lower || file_lower == target_bak_lower {
            return None;
        }
        let (base_lower, is_bak) = if let Some(stripped) = file_lower.strip_suffix(".bak") {
            (stripped, true)
        } else {
            (file_lower, false)
        };
        let ext = base_lower.rsplit('.').next()?;
        let matches_ext = if spec.extensions.is_empty() {
            ext == "sl2"
        } else {
            spec.extensions
                .iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(ext))
        };
        if !matches_ext {
            return None;
        }

        let new_name = if is_bak {
            format!("{}.bak", spec.file_name)
        } else {
            spec.file_name.clone()
        };
        let redirected = match sep_idx {
            Some(i) => {
                // Preserve original separator style before filename.
                let prefix = &path[..=i];
                format!("{prefix}{new_name}")
            }
            None => new_name,
        };
        Some((redirected, !is_bak))
    }
}

/// What `dir` could be called on `drive`: a drive can start at any folder above
/// it, so `Z:\a\b` may be `S:\b` too.
pub fn names_on_drive(dir: &str, drive: char) -> impl Iterator<Item = String> + '_ {
    let rest = dir.split_once(':').map_or(dir, |(_, rest)| rest);
    rest.match_indices(['\\', '/'])
        .map(|(at, _)| &rest[at..])
        .filter(|end| end.len() > 1)
        .map(move |end| format!("{drive}:{end}"))
}

/// Encode an override index (`0..1_679_616`) into a 7-char UTF-16 SSO buffer
/// (`\\v0000` + NUL).
pub fn encode_uid_sso(idx: usize) -> Option<[u16; 8]> {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    if idx >= 36 * 36 * 36 * 36 {
        return None;
    }
    let d3 = DIGITS[idx % 36] as u16;
    let d2 = DIGITS[(idx / 36) % 36] as u16;
    let d1 = DIGITS[(idx / (36 * 36)) % 36] as u16;
    let d0 = DIGITS[(idx / (36 * 36 * 36)) % 36] as u16;
    Some([b'\\' as u16, b'\\' as u16, b'v' as u16, d0, d1, d2, d3, 0])
}

/// Parse a `\\vXXXX` UID string (tolerating forward slashes or `\\?\UNC` forms).
pub fn parse_uid(path: &str) -> Option<usize> {
    let tail = path
        .strip_prefix(r"\\v")
        .or_else(|| path.strip_prefix("//v"))
        .or_else(|| path.strip_prefix(r"\\V"))
        .or_else(|| path.strip_prefix("//V"))?;
    if tail.len() != 4 {
        return None;
    }
    let mut acc = 0usize;
    for b in tail.bytes() {
        let v = match b {
            b'0'..=b'9' => (b - b'0') as usize,
            b'a'..=b'z' => (b - b'a' + 10) as usize,
            b'A'..=b'Z' => (b - b'A' + 10) as usize,
            _ => return None,
        };
        acc = acc * 36 + v;
    }
    Some(acc)
}

pub fn vfs_path_to_key(vfs_path: &str) -> Option<String> {
    let norm = normalize_slashes_lower(vfs_path);
    // Strip leading `data0:/`, `chr:/`, `sd:/`, etc., or Windows drive `c:/`.
    let trimmed = if let Some(colon) = norm.find(':') {
        norm[colon + 1..].trim_start_matches('/')
    } else {
        norm.trim_start_matches('/')
    };
    if trimmed.is_empty() {
        return None;
    }
    Some(collapse_dots(trimmed))
}

fn normalize_slashes_lower(s: &str) -> String {
    let stripped = s
        .strip_prefix(r"\\?\")
        .or_else(|| s.strip_prefix(r"\??\"))
        .unwrap_or(s);
    let mut out = String::with_capacity(stripped.len());
    let mut prev_slash = false;
    for ch in stripped.chars() {
        let c = if ch == '\\' {
            '/'
        } else {
            ch.to_ascii_lowercase()
        };
        if c == '/' {
            if !prev_slash {
                out.push('/');
            }
            prev_slash = true;
        } else {
            out.push(c);
            prev_slash = false;
        }
    }
    out
}

fn normalize_rel(rel: &Path) -> String {
    let mut parts = Vec::new();
    for comp in rel.components() {
        if let std::path::Component::Normal(s) = comp {
            parts.push(s.to_string_lossy().to_ascii_lowercase());
        }
    }
    parts.join("/")
}

fn collapse_dots(rel: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in rel.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}

fn is_save_directory_path(norm_lower: &str) -> bool {
    norm_lower.contains("/appdata/roaming/eldenring/")
        || norm_lower.contains("/appdata/roaming/darksoulsiii/")
        || norm_lower.contains("/appdata/roaming/darksoulsii/")
        || norm_lower.contains("/appdata/roaming/sekiro/")
        || norm_lower.contains("/appdata/roaming/armoredcore6/")
        || norm_lower.contains("/appdata/roaming/nightreign/")
        || norm_lower.contains("/documents/nbgi/dark souls remastered/")
        || norm_lower.contains("/my documents/nbgi/dark souls remastered/")
}

fn is_ignored_asset(rel_lower: &str) -> bool {
    let file = rel_lower.rsplit('/').next().unwrap_or(rel_lower);
    if file.starts_with('.')
        || file == "project.json"
        || file == "thumbs.db"
        || file == "desktop.ini"
    {
        return true;
    }
    let ext = file.rsplit('.').next().unwrap_or("");
    matches!(
        ext,
        "txt"
            | "md"
            | "csv"
            | "prev"
            | "bak"
            | "orig"
            | "toml"
            | "me3"
            | "ini"
            | "bat"
            | "sh"
            | "log"
            | "dll"
            | "exe"
            | "zip"
            | "rar"
            | "7z"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_round_trips_within_sso_limit() {
        for idx in [0, 1, 35, 36, 4096, 123_456, 1_679_615] {
            let buf = encode_uid_sso(idx).unwrap();
            assert_eq!(buf[7], 0);
            let s = String::from_utf16(&buf[..UID_LEN]).unwrap();
            assert_eq!(s.len(), 7);
            assert_eq!(parse_uid(&s), Some(idx));
        }
        assert!(encode_uid_sso(1_679_616).is_none());
    }

    #[test]
    fn names_a_folder_on_another_drive() {
        let names: Vec<_> = names_on_drive(r"Z:\Steam\ELDEN RING\Game", 'S').collect();
        assert_eq!(
            names,
            [
                r"S:\Steam\ELDEN RING\Game",
                r"S:\ELDEN RING\Game",
                r"S:\Game"
            ]
        );
    }

    #[test]
    fn maps_vfs_and_disk_paths_with_upper_priority() {
        let tmp = tempfile::tempdir().unwrap();
        let top = tmp.path().join("top");
        let bot = tmp.path().join("bot");
        fs::create_dir_all(top.join("parts")).unwrap();
        fs::create_dir_all(bot.join("parts")).unwrap();
        fs::write(top.join("parts/am_m_1100.partsbnd.dcx"), b"top").unwrap();
        fs::write(bot.join("parts/am_m_1100.partsbnd.dcx"), b"bot").unwrap();
        fs::write(bot.join("regulation.bin"), b"reg").unwrap();
        fs::write(top.join("README.txt"), b"ignore").unwrap();

        let map = VfsMap::build(
            &[
                r"Z:\Games\ELDEN RING\Game".into(),
                r"S:\ELDEN RING\Game".into(),
            ],
            &[
                top.to_string_lossy().into_owned(),
                bot.to_string_lossy().into_owned(),
            ],
            Some(SaveOverrideSpec {
                file_name: "vt-test.sl2".into(),
                extensions: vec!["sl2".into()],
            }),
        );
        assert_eq!(map.len(), 2);

        let idx = map
            .virtual_index("data0:/parts/AM_M_1100.partsbnd.dcx")
            .unwrap();
        assert!(map.entry(idx).unwrap().display.contains("top"));

        let reg = map
            .resolve_disk(r"Z:\Games\ELDEN RING\Game\regulation.bin")
            .unwrap();
        assert!(reg.display.contains("bot"));
        // The game may know its folder by another drive letter.
        for path in [r"S:\ELDEN RING\Game\Regulation.bin", r"regulation.bin"] {
            assert!(map.resolve_disk(path).is_some(), "{path}");
        }
        assert!(map.resolve_disk(r"S:\Other\Game\regulation.bin").is_none());

        let (save, seed) = map
            .resolve_save_override(
                r"C:\users\steamuser\AppData\Roaming\EldenRing\76561198000000000\ER0000.sl2",
            )
            .unwrap();
        assert_eq!(
            save,
            r"C:\users\steamuser\AppData\Roaming\EldenRing\76561198000000000\vt-test.sl2"
        );
        assert!(seed);

        let (bak, seed_bak) = map
            .resolve_save_override(
                r"C:\users\steamuser\AppData\Roaming\EldenRing\76561198000000000\ER0000.sl2.bak",
            )
            .unwrap();
        assert_eq!(
            bak,
            r"C:\users\steamuser\AppData\Roaming\EldenRing\76561198000000000\vt-test.sl2.bak"
        );
        assert!(!seed_bak);

        // Already redirected save is not rewritten again.
        assert!(map.resolve_save_override(&save).is_none());
    }
}
