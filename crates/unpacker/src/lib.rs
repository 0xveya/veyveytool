//! BDT archives: game detection, key/dictionary lookup and entry reads.
//!
//! This is a cross-platform Rust port of nuxe (itself a fork of JKAnderson's
//! Nuxe): RSA headers and AES payloads are handled in pure Rust, filenames
//! come from BinderKeys dictionaries, and single files can be read without
//! unpacking the whole game.
pub mod bhd5;
mod bundled;
#[cfg(feature = "cli")]
pub mod cli;
pub mod crypto;
pub mod unpack;

use anyhow::{Context, Result, bail, ensure};
use bhd5::{Entry, Format, Header};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufRead as _;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A FromSoftware PC release whose files the unpacker understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize)]
pub enum GameKind {
    DarkSoulsPtde,
    DarkSoulsRemastered,
    DarkSouls2,
    DarkSouls2Scholar,
    DarkSouls3,
    Sekiro,
    EldenRing,
    Nightreign,
}

impl GameKind {
    pub const ALL: [Self; 8] = [
        Self::DarkSoulsPtde,
        Self::DarkSoulsRemastered,
        Self::DarkSouls2,
        Self::DarkSouls2Scholar,
        Self::DarkSouls3,
        Self::Sekiro,
        Self::EldenRing,
        Self::Nightreign,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DarkSoulsPtde => "Dark Souls (Prepare to Die)",
            Self::DarkSoulsRemastered => "Dark Souls Remastered",
            Self::DarkSouls2 => "Dark Souls II",
            Self::DarkSouls2Scholar => "Dark Souls II: Scholar of the First Sin",
            Self::DarkSouls3 => "Dark Souls III",
            Self::Sekiro => "Sekiro",
            Self::EldenRing => "Elden Ring",
            Self::Nightreign => "Elden Ring Nightreign",
        }
    }

    /// Files whose presence identifies the game directory.
    fn expected(self) -> &'static [&'static str] {
        match self {
            Self::DarkSoulsPtde => &["DARKSOULS.exe"],
            Self::DarkSoulsRemastered => &["DarkSoulsRemastered.exe"],
            Self::DarkSouls2 => &["DarkSoulsII.exe", "HqChrEbl.bhd"],
            Self::DarkSouls2Scholar => &["DarkSoulsII.exe", "LqChrEbl.bhd"],
            Self::DarkSouls3 => &["DarkSoulsIII.exe"],
            Self::Sekiro => &["sekiro.exe"],
            Self::EldenRing => &["eldenring.exe"],
            Self::Nightreign => &["nightreign.exe"],
        }
    }

    pub fn format(self) -> Format {
        match self {
            Self::DarkSoulsPtde | Self::DarkSoulsRemastered => Format::DarkSouls1,
            Self::DarkSouls2 | Self::DarkSouls2Scholar => Format::DarkSouls2,
            Self::DarkSouls3 | Self::Sekiro => Format::DarkSouls3,
            Self::EldenRing | Self::Nightreign => Format::EldenRing,
        }
    }

    /// BinderKeys directory name.
    fn keys(self) -> Option<&'static str> {
        Some(match self {
            Self::DarkSoulsPtde => "DarkSouls_PC",
            Self::DarkSoulsRemastered => return None,
            Self::DarkSouls2 => "DarkSouls2_PC",
            Self::DarkSouls2Scholar => "DarkSouls2Scholar_PC",
            Self::DarkSouls3 => "DarkSouls3_PC",
            Self::Sekiro => "Sekiro_PC",
            Self::EldenRing => "EldenRing_PC",
            Self::Nightreign => "EldenRingNightreign_PC",
        })
    }

    /// Archive headers in load order (later archives override earlier ones).
    fn archives(self) -> &'static [&'static str] {
        match self {
            Self::DarkSoulsPtde => &[
                "dvdbnd0.bhd5",
                "dvdbnd1.bhd5",
                "dvdbnd2.bhd5",
                "dvdbnd3.bhd5",
            ],
            Self::DarkSoulsRemastered => &[],
            Self::DarkSouls2 => &[
                "GameDataEbl.bhd",
                "HqChrEbl.bhd",
                "HqMapEbl.bhd",
                "HqObjEbl.bhd",
                "HqPartsEbl.bhd",
            ],
            Self::DarkSouls2Scholar => &[
                "GameDataEbl.bhd",
                "LqChrEbl.bhd",
                "LqMapEbl.bhd",
                "LqObjEbl.bhd",
                "LqPartsEbl.bhd",
            ],
            Self::DarkSouls3 => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "Data4.bhd",
                "Data5.bhd",
                "DLC1.bhd",
                "DLC2.bhd",
            ],
            Self::Sekiro => &[
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "Data4.bhd",
                "Data5.bhd",
            ],
            Self::EldenRing => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "DLC.bhd",
                "sd/sd.bhd",
                "sd/sd_dlc02.bhd",
            ],
            Self::Nightreign => &[
                "Data0.bhd",
                "Data1.bhd",
                "Data2.bhd",
                "Data3.bhd",
                "sd/sd.bhd",
            ],
        }
    }

    /// Detect the game in `dir` (the folder holding the exe).
    pub fn detect(dir: &Path) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|game| game.expected().iter().all(|file| exists_ci(dir, file)))
            .with_context(|| {
                format!(
                    "{} is not a supported FromSoftware game directory",
                    dir.display()
                )
            })
    }
}

fn exists_ci(dir: &Path, name: &str) -> bool {
    resolve_ci(dir, name).is_some()
}

/// Find `rel` under `dir`, ignoring ASCII case (game files mix cases).
pub(crate) fn resolve_ci(dir: &Path, rel: &str) -> Option<PathBuf> {
    let mut current = dir.to_path_buf();
    for part in rel.split(['/', '\\']).filter(|p| !p.is_empty()) {
        let direct = current.join(part);
        if direct.exists() {
            current = direct;
            continue;
        }
        let found = std::fs::read_dir(&current).ok()?.flatten().find(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(part))
        })?;
        current = found.path();
    }
    Some(current)
}

/// Where RSA keys and dictionaries come from.
#[derive(Clone, Debug, Default)]
pub struct KeySource {
    /// A BinderKeys checkout; overrides the bundled copy.
    pub dir: Option<PathBuf>,
}

impl KeySource {
    fn read(&self, game: GameKind, kind: &str, file: &str) -> Option<Vec<u8>> {
        let folder = game.keys()?;
        if let Some(dir) = &self.dir {
            let path = dir.join(folder).join(kind).join(file);
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
        bundled::file(&format!("{folder}/{kind}/{file}")).map(<[u8]>::to_vec)
    }

    /// The RSA key for `bhd`. DS2 changed keys per patch, so the `.pem`
    /// files shipped next to its archives win.
    pub fn key(&self, game: GameKind, game_dir: &Path, bhd: &str) -> Option<String> {
        let stem = Path::new(bhd).file_stem()?.to_str()?;
        if matches!(game, GameKind::DarkSouls2 | GameKind::DarkSouls2Scholar) {
            let shipped = format!("{}KeyCode.pem", stem.trim_end_matches("Ebl"));
            if let Some(path) = resolve_ci(game_dir, &shipped)
                && let Ok(text) = std::fs::read_to_string(path)
            {
                return Some(text);
            }
        }
        self.read(game, "Key", &format!("{stem}.pem"))
            .and_then(|b| String::from_utf8(b).ok())
    }

    /// Known paths for `bhd`, normalised.
    pub fn dictionary(&self, game: GameKind, bhd: &str) -> Vec<String> {
        let Some(stem) = Path::new(bhd).file_stem().and_then(|s| s.to_str()) else {
            return Vec::new();
        };
        let text = if let Some(plain) = self.dir.as_ref().and_then(|dir| {
            std::fs::read(
                dir.join(game.keys()?)
                    .join("Hash")
                    .join(format!("{stem}.txt")),
            )
            .ok()
        }) {
            plain
        } else if let Some(packed) = self.read(game, "Hash", &format!("{stem}.txt.gz")) {
            let mut out = Vec::new();
            if flate2::read::GzDecoder::new(packed.as_slice())
                .read_to_end(&mut out)
                .is_err()
            {
                return Vec::new();
            }
            out
        } else {
            return Vec::new();
        };
        text.lines()
            .map_while(|l| l.ok())
            .filter(|l| !l.trim().is_empty())
            .map(|l| bhd5::normalize(&l))
            .collect()
    }
}

/// One opened BHD/BDT pair.
pub struct Archive {
    pub name: String,
    pub header_path: PathBuf,
    pub data_path: PathBuf,
    pub header: Header,
    pub encrypted_header: bool,
    /// Dictionary names by hash.
    pub names: HashMap<u64, String>,
}

impl Archive {
    pub fn open(game: GameKind, game_dir: &Path, bhd: &str, keys: &KeySource) -> Result<Self> {
        let header_path = resolve_ci(game_dir, bhd)
            .with_context(|| format!("{bhd} not found in {}", game_dir.display()))?;
        Self::open_path(game, game_dir, &header_path, keys)
    }

    pub fn open_path(
        game: GameKind,
        game_dir: &Path,
        header_path: &Path,
        keys: &KeySource,
    ) -> Result<Self> {
        let raw = std::fs::read(header_path)
            .with_context(|| format!("read {}", header_path.display()))?;
        let name = header_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        let encrypted_header = !raw.starts_with(b"BHD5");
        let plain = if encrypted_header {
            let pem = keys
                .key(game, game_dir, &name)
                .with_context(|| format!("no RSA key for {name}"))?;
            crypto::RsaKey::from_pem(&pem)?.decrypt(&raw)?
        } else {
            raw
        };
        let mut header =
            bhd5::parse(&plain, game.format()).with_context(|| format!("parse {name}"))?;
        if game.format() == Format::EldenRing {
            fix_elden_ring_aes(&plain, &mut header);
        }
        let ext = if name.to_ascii_lowercase().ends_with(".bhd5") {
            "bhd5"
        } else {
            "bhd"
        };
        let data_name = format!("{}.bdt", &name[..name.len() - ext.len() - 1]);
        let data_path = header_path.with_file_name(&data_name);
        ensure!(data_path.exists(), "{} not found", data_path.display());
        let names = keys
            .dictionary(game, &name)
            .into_iter()
            .map(|path| (bhd5::hash(&path, game.format()), path))
            .collect();
        Ok(Self {
            name,
            header_path: header_path.to_path_buf(),
            data_path,
            header,
            encrypted_header,
            names,
        })
    }

    pub fn name_of(&self, entry: &Entry) -> Option<&str> {
        self.names.get(&entry.hash).map(String::as_str)
    }

    /// Stream one entry into `out` through `buffer` (kept between calls, so a
    /// worker never holds more than one chunk), decrypting AES ranges chunk
    /// by chunk. `cancelled` is checked between chunks. Returns the bytes
    /// written (the exact size when the header records it).
    pub fn copy_entry(
        &self,
        file: &mut File,
        entry: &Entry,
        out: &mut impl std::io::Write,
        buffer: &mut Vec<u8>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<u64> {
        /// Bytes read per step.
        const CHUNK: u64 = 1 << 20;
        let file_len = file.metadata()?.len();
        ensure!(
            entry
                .offset
                .checked_add(entry.padded_size)
                .is_some_and(|end| end <= file_len),
            "entry of {:#x} bytes at {:#x} is past the end of {} ({file_len:#x})",
            entry.padded_size,
            entry.offset,
            self.name
        );
        let ranges: &[(i64, i64)] = entry.aes.as_ref().map_or(&[], |a| &a.ranges);
        for &(start, end) in ranges {
            if start < 0 || end < 0 || start == end {
                continue;
            }
            ensure!(
                start < end && end as u64 <= entry.padded_size && (end - start) % 16 == 0,
                "AES range {start:#x}..{end:#x} is out of bounds or not block aligned"
            );
        }
        let total = entry
            .size
            .map_or(entry.padded_size, |s| s.min(entry.padded_size));
        // Read whole blocks so the last encrypted block decrypts completely.
        let limit = total.div_ceil(16).saturating_mul(16).min(entry.padded_size);
        file.seek(SeekFrom::Start(entry.offset))?;
        // Reserve one chunk once, so resizing below never reallocates.
        let chunk = CHUNK.min(limit) as usize;
        if buffer.capacity() < chunk {
            buffer.clear();
            buffer.reserve_exact(chunk);
        }
        let mut position = 0u64;
        while position < limit {
            if cancelled() {
                bail!(Cancelled);
            }
            let mut end = (position + CHUNK).min(limit);
            // Don't cut an encrypted block in half: pull the end back to the
            // block edge of any range it falls inside (ranges start on block
            // edges and the chunk is far larger than a block, so this never
            // reaches `position`).
            loop {
                let cut = ranges
                    .iter()
                    .filter(|(start, stop)| *start >= 0 && *stop >= 0)
                    .find_map(|&(start, stop)| {
                        let (start, stop) = (start as u64, stop as u64);
                        (start < end && end < stop && !(end - start).is_multiple_of(16))
                            .then(|| start + (end - start) / 16 * 16)
                    });
                match cut {
                    Some(edge) => end = edge,
                    None => break,
                }
            }
            ensure!(
                end > position,
                "cannot split {} at {position:#x}",
                self.name
            );
            let len = (end - position) as usize;
            buffer.resize(len, 0);
            file.read_exact(&mut buffer[..len]).with_context(|| {
                format!(
                    "read {len:#x} bytes at {:#x} from {}",
                    entry.offset + position,
                    self.name
                )
            })?;
            if let Some(aes) = &entry.aes {
                crypto::aes_decrypt_window(&mut buffer[..len], position, &aes.key, &aes.ranges)?;
            }
            let keep = (total.saturating_sub(position)).min(len as u64) as usize;
            out.write_all(&buffer[..keep])?;
            position = end;
        }
        Ok(total)
    }

    /// Read and decrypt one entry using `file` (an open handle on the BDT).
    pub fn read_entry(&self, file: &mut File, entry: &Entry) -> Result<Vec<u8>> {
        let file_len = file.metadata()?.len();
        ensure!(
            entry
                .offset
                .checked_add(entry.padded_size)
                .is_some_and(|end| end <= file_len),
            "entry of {:#x} bytes at {:#x} is past the end of {} ({file_len:#x})",
            entry.padded_size,
            entry.offset,
            self.name
        );
        let mut data = vec![0u8; usize::try_from(entry.padded_size)?];
        file.seek(SeekFrom::Start(entry.offset))?;
        file.read_exact(&mut data).with_context(|| {
            format!(
                "read {:#x} bytes at {:#x} from {}",
                entry.padded_size, entry.offset, self.name
            )
        })?;
        if let Some(aes) = &entry.aes {
            crypto::aes_decrypt(&mut data, &aes.key, &aes.ranges)?;
        }
        if let Some(size) = entry.size
            && (size as usize) < data.len()
        {
            data.truncate(size as usize);
        }
        Ok(data)
    }
}

/// Returned (as an error) when a copy stops because it was cancelled.
#[derive(Debug, Clone, Copy)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("cancelled")
    }
}

impl std::error::Error for Cancelled {}

/// SoulsFormats and its writer disagree on the order of Elden Ring's SHA and
/// AES offsets; keep whichever block parses as plausible AES ranges.
fn fix_elden_ring_aes(_plain: &[u8], header: &mut Header) {
    for entry in &mut header.entries {
        if let Some(aes) = &entry.aes {
            let plausible = aes.ranges.iter().all(|&(s, e)| {
                (s == -1 && e == -1) || (0 <= s && s <= e && e as u64 <= entry.padded_size)
            });
            if !plausible {
                entry.aes = None;
            }
        }
    }
}

/// Where a game file lives.
#[derive(Clone, Debug)]
pub enum Location {
    Loose(PathBuf),
    Archive { archive: usize, entry: usize },
}

/// A game's files as one tree: loose files first, then archive entries.
pub struct GameFiles {
    pub game: GameKind,
    pub dir: PathBuf,
    pub archives: Vec<Archive>,
    /// hash -> (archive, entry); later archives win.
    index: HashMap<u64, (usize, usize)>,
    loose: std::sync::OnceLock<HashMap<String, PathBuf>>,
    /// Archives that exist but could not be opened (for example DS3's
    /// Data0, whose key is not public).
    pub skipped: Vec<String>,
}

impl GameFiles {
    /// Open `dir` (the folder with the game exe), detecting the game.
    pub fn open(dir: &Path, keys: &KeySource) -> Result<Self> {
        let game = GameKind::detect(dir)?;
        Self::open_as(game, dir, keys)
    }

    /// Wrap already opened archives (for example a single header).
    pub fn from_archives(game: GameKind, dir: &Path, archives: Vec<Archive>) -> Self {
        let mut index = HashMap::new();
        for (a, archive) in archives.iter().enumerate() {
            for (e, entry) in archive.header.entries.iter().enumerate() {
                index.insert(entry.hash, (a, e));
            }
        }
        Self {
            game,
            dir: dir.to_path_buf(),
            archives,
            index,
            loose: std::sync::OnceLock::new(),
            skipped: Vec::new(),
        }
    }

    pub fn open_as(game: GameKind, dir: &Path, keys: &KeySource) -> Result<Self> {
        let mut archives = Vec::with_capacity(game.archives().len());
        let mut errors = Vec::new();
        for bhd in game.archives() {
            if resolve_ci(dir, bhd).is_none() {
                continue;
            }
            match Archive::open(game, dir, bhd, keys) {
                Ok(archive) => archives.push(archive),
                Err(error) => errors.push(format!("{bhd}: {error:#}")),
            }
        }
        if archives.is_empty() && !errors.is_empty() {
            bail!("could not open any archive:\n{}", errors.join("\n"));
        }
        let mut files = Self::from_archives(game, dir, archives);
        files.skipped = errors;
        Ok(files)
    }

    fn loose(&self) -> &HashMap<String, PathBuf> {
        self.loose.get_or_init(|| {
            let mut map = HashMap::new();
            let mut stack = vec![self.dir.clone()];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if let Ok(rel) = path.strip_prefix(&self.dir)
                        && let Some(rel) = rel.to_str()
                    {
                        map.insert(bhd5::normalize(rel), path);
                    }
                }
            }
            map
        })
    }

    pub fn locate(&self, path: &str) -> Option<Location> {
        let path = bhd5::normalize(path);
        if let Some(real) = self.loose().get(&path) {
            return Some(Location::Loose(real.clone()));
        }
        let hash = bhd5::hash(&path, self.game.format());
        self.index
            .get(&hash)
            .map(|&(archive, entry)| Location::Archive { archive, entry })
    }

    pub fn exists(&self, path: &str) -> bool {
        self.locate(path).is_some()
    }

    /// Read one file (decrypted, still DCX-compressed if it was).
    pub fn read(&self, path: &str) -> Result<Vec<u8>> {
        match self
            .locate(path)
            .with_context(|| format!("{path} not found"))?
        {
            Location::Loose(real) => {
                std::fs::read(&real).with_context(|| format!("read {}", real.display()))
            }
            Location::Archive { archive, entry } => {
                let archive = &self.archives[archive];
                let mut file = File::open(&archive.data_path)?;
                archive.read_entry(&mut file, &archive.header.entries[entry])
            }
        }
    }

    /// Known paths starting with `prefix` (loose files and dictionary names
    /// of present entries), sorted.
    pub fn list(&self, prefix: &str) -> Vec<String> {
        let prefix = bhd5::normalize(prefix);
        let mut out: Vec<String> = self
            .loose()
            .keys()
            .filter(|p| p.starts_with(&prefix))
            .cloned()
            .collect();
        for archive in &self.archives {
            for entry in &archive.header.entries {
                if let Some(name) = archive.name_of(entry)
                    && name.starts_with(&prefix)
                    && self.index.contains_key(&entry.hash)
                {
                    out.push(name.to_owned());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }
}

/// Simple glob: `*` matches anything (including `/`), `?` one character.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti, mut star, mut mark) = (0, 0, None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive_with(data: &[u8], entries: Vec<bhd5::Entry>) -> (tempfile::TempDir, Archive) {
        let dir = tempfile::tempdir().unwrap();
        let data_path = dir.path().join("Test.bdt");
        std::fs::write(&data_path, data).unwrap();
        let archive = Archive {
            name: "Test".into(),
            header_path: dir.path().join("Test.bhd"),
            data_path,
            header: bhd5::Header {
                format: bhd5::Format::DarkSouls3,
                big_endian: false,
                salt: String::new(),
                buckets: 1,
                entries,
            },
            encrypted_header: false,
            names: HashMap::new(),
        };
        (dir, archive)
    }

    #[test]
    fn streamed_copy_matches_whole_read_across_chunks() {
        // Pseudo-random bytes so wrong decryption or offsets can't match.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let data: Vec<u8> = (0..(3 << 20) + 4096)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state as u8
            })
            .collect();
        let entry =
            |offset: u64, padded: u64, size: Option<u64>, ranges: Vec<(i64, i64)>| bhd5::Entry {
                bucket: 0,
                index: 0,
                hash: 1,
                padded_size: padded,
                size,
                offset,
                aes: Some(bhd5::AesInfo {
                    key: *b"0123456789abcdef",
                    ranges,
                }),
            };
        let entries = vec![
            // Ranges that cross both 1 MiB chunk edges off their block grid.
            entry(
                16,
                3 << 20,
                Some((3 << 20) - 5),
                vec![
                    (8, 8 + 16 * 100_000),
                    (2_000_008, 2_000_008 + 16 * 50_000),
                    (-1, -1),
                ],
            ),
            // Unencrypted, shorter than one chunk, exact size inside a block.
            entry(64, 4096, Some(4001), Vec::new()),
        ];
        let (_dir, archive) = archive_with(&data, entries);
        let mut file = File::open(&archive.data_path).unwrap();
        let mut buffer = Vec::new();
        for entry in &archive.header.entries {
            let whole = archive.read_entry(&mut file, entry).unwrap();
            let mut streamed = Vec::new();
            let written = archive
                .copy_entry(&mut file, entry, &mut streamed, &mut buffer, &|| false)
                .unwrap();
            assert_eq!(written as usize, streamed.len());
            assert!(whole == streamed, "streamed bytes differ");
            assert!(buffer.capacity() <= 1 << 20, "one chunk at most");
        }
        // Cancelling stops with the marker error.
        let error = archive
            .copy_entry(
                &mut file,
                &archive.header.entries[0],
                &mut Vec::new(),
                &mut buffer,
                &|| true,
            )
            .unwrap_err();
        assert!(error.is::<Cancelled>());
    }

    #[test]
    fn globs() {
        assert!(glob_match("/chr/c2240*", "/chr/c2240.anibnd.dcx"));
        assert!(glob_match("*.luabnd.dcx", "/script/aicommon.luabnd.dcx"));
        assert!(!glob_match("/chr/c22?0.x", "/chr/c2241.x"));
    }

    #[test]
    fn bundled_keys_parse() {
        let keys = KeySource::default();
        let pem = keys.key(GameKind::DarkSouls3, Path::new("/nonexistent"), "Data1.bhd");
        if cfg!(feature = "bundled-keys") {
            crypto::RsaKey::from_pem(&pem.expect("bundled key")).unwrap();
            assert!(
                keys.dictionary(GameKind::DarkSouls3, "Data3.bhd")
                    .iter()
                    .any(|p| p == "/chr/c1000.chrbnd.dcx")
            );
        }
    }
}
