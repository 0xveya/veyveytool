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
use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Pluggable compressed cache backend (e.g. `veyveytool-storage`'s `session.sqlite`).
pub trait CacheBackend: Send + Sync {
    fn get(&self, kind: &str, key: &str) -> Option<Vec<u8>>;
    fn put(&self, kind: &str, key: &str, source: &str, raw: &[u8]);
}

static CACHE_BACKEND: OnceLock<Arc<dyn CacheBackend>> = OnceLock::new();

/// Register a process-wide cache backend (e.g. SQLite `session.sqlite` blob cache).
/// First caller wins; subsequent calls are ignored.
pub fn install_cache_backend(backend: Arc<dyn CacheBackend>) {
    let _ = CACHE_BACKEND.set(backend);
}

/// Look up a cached blob via the registered backend, if any.
pub fn cache_backend() -> Option<&'static dyn CacheBackend> {
    CACHE_BACKEND.get().map(|b| &**b)
}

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

#[inline]
fn utf8_valid_lines(raw: &[u8]) -> &str {
    match std::str::from_utf8(raw) {
        Ok(s) => s,
        Err(e) => {
            let valid = &raw[..e.valid_up_to()];
            let cut = memchr::memrchr(b'\n', valid).map_or(0, |i| i + 1);
            std::str::from_utf8(&raw[..cut]).unwrap_or("")
        }
    }
}

fn gunzip_into_arena<'a>(
    packed: &[u8],
    arena: &'a veyveytool_arena::Arena,
) -> Option<veyveytool_arena::ArenaVec<'a, u8>> {
    // Gzip trailer stores uncompressed size mod 2^32 in its final 4 little-endian bytes.
    let hint = if packed.len() >= 4 {
        let isize_len =
            u32::from_le_bytes(packed[packed.len() - 4..].try_into().expect("4 bytes")) as usize;
        isize_len.min(packed.len().saturating_mul(64).max(1 << 16))
    } else {
        0
    };
    let mut out = veyveytool_arena::ArenaVec::with_capacity_in(hint, arena);
    let mut dec = flate2::read::GzDecoder::new(packed);
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = dec.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Some(out)
}

/// Where RSA keys and dictionaries come from.
#[derive(Clone, Debug, Default)]
pub struct KeySource {
    /// A BinderKeys checkout; overrides the bundled copy.
    pub dir: Option<PathBuf>,
}

impl KeySource {
    fn read(&self, game: GameKind, kind: &str, file: &str) -> Option<Cow<'static, [u8]>> {
        let folder = game.keys()?;
        if let Some(dir) = &self.dir {
            let path = dir.join(folder).join(kind).join(file);
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(Cow::Owned(bytes));
            }
        }
        bundled::file(&format!("{folder}/{kind}/{file}")).map(Cow::Borrowed)
    }

    fn key_cow(&self, game: GameKind, game_dir: &Path, bhd: &str) -> Option<Cow<'static, str>> {
        let stem = Path::new(bhd).file_stem()?.to_str()?;
        if matches!(game, GameKind::DarkSouls2 | GameKind::DarkSouls2Scholar) {
            let shipped = format!("{}KeyCode.pem", stem.trim_end_matches("Ebl"));
            if let Some(path) = resolve_ci(game_dir, &shipped)
                && let Ok(text) = std::fs::read_to_string(path)
            {
                return Some(Cow::Owned(text));
            }
        }
        match self.read(game, "Key", &format!("{stem}.pem"))? {
            Cow::Borrowed(s) => std::str::from_utf8(s).ok().map(Cow::Borrowed),
            Cow::Owned(v) => String::from_utf8(v).ok().map(Cow::Owned),
        }
    }

    /// The RSA key for `bhd`. DS2 changed keys per patch, so the `.pem`
    /// files shipped next to its archives win.
    pub fn key(&self, game: GameKind, game_dir: &Path, bhd: &str) -> Option<String> {
        self.key_cow(game, game_dir, bhd).map(Cow::into_owned)
    }

    fn with_dictionary_text<R>(
        &self,
        game: GameKind,
        bhd: &str,
        f: impl FnOnce(&str) -> R,
    ) -> Option<R> {
        let stem = Path::new(bhd).file_stem().and_then(|s| s.to_str())?;
        if let Some(plain) = self.dir.as_ref().and_then(|dir| {
            std::fs::read(
                dir.join(game.keys()?)
                    .join("Hash")
                    .join(format!("{stem}.txt")),
            )
            .ok()
        }) {
            return Some(f(utf8_valid_lines(&plain)));
        }
        let packed = self.read(game, "Hash", &format!("{stem}.txt.gz"))?;
        veyveytool_arena::scratch_streaming(|arena| {
            let out = gunzip_into_arena(&packed, arena)?;
            Some(f(utf8_valid_lines(&out)))
        })
    }

    /// Known paths for `bhd`, normalised.
    pub fn dictionary(&self, game: GameKind, bhd: &str) -> Vec<String> {
        self.with_dictionary_text(game, bhd, |text| {
            let est = memchr::memchr_iter(b'\n', text.as_bytes()).count() + 1;
            let mut out = Vec::with_capacity(est);
            for line in text.lines() {
                if !line.trim().is_empty() {
                    out.push(bhd5::normalize(line));
                }
            }
            out
        })
        .unwrap_or_default()
    }

    fn dictionary_map(&self, game: GameKind, bhd: &str) -> HashMap<u64, String> {
        let format = game.format();
        self.with_dictionary_text(game, bhd, |text| {
            let est = memchr::memchr_iter(b'\n', text.as_bytes()).count() + 1;
            let mut names = HashMap::with_capacity(est);
            for line in text.lines() {
                if !line.trim().is_empty() {
                    let norm = bhd5::normalize(line);
                    let hash = bhd5::hash_normalized(&norm, format);
                    names.insert(hash, norm);
                }
            }
            names
        })
        .unwrap_or_default()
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
    /// Pre-opened BDT file handle + length for lock-free positional `pread` reads.
    data_file: File,
    data_len: u64,
}

fn bhd_cache_dir() -> Option<PathBuf> {
    if std::env::var_os("VEYVEYTOOL_NO_BHD_CACHE").is_some() {
        return None;
    }
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("veyveytool").join("bhd-v2"))
}

fn bhd_cache_key(header_path: &Path, pem: &str) -> Option<(String, String)> {
    if std::env::var_os("VEYVEYTOOL_NO_BHD_CACHE").is_some() {
        return None;
    }
    let meta = std::fs::metadata(header_path).ok()?;
    let canon = std::fs::canonicalize(header_path).unwrap_or_else(|_| header_path.to_path_buf());
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .unwrap_or_default();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let source = canon.to_string_lossy().into_owned();
    mix(&mut h, source.as_bytes());
    mix(&mut h, &meta.len().to_le_bytes());
    mix(&mut h, &modified.as_secs().to_le_bytes());
    mix(&mut h, &modified.subsec_nanos().to_le_bytes());
    mix(&mut h, pem.as_bytes());
    Some((format!("{h:016x}"), source))
}

fn read_bhd_cache<'a>(
    key: &str,
    arena: &'a veyveytool_arena::Arena,
) -> Option<veyveytool_arena::ArenaVec<'a, u8>> {
    if let Some(backend) = cache_backend() {
        let raw = backend.get("bhd5", key)?;
        let mut out = veyveytool_arena::ArenaVec::with_capacity_in(raw.len(), arena);
        out.extend_from_slice(&raw);
        return Some(out);
    }
    let path = bhd_cache_dir()?.join(format!("{key}.bhd5z"));
    let compressed = read_file_into_arena(&path, arena).ok()?;
    let mut dec = flate2::read::DeflateDecoder::new(compressed.as_slice());
    let mut out = veyveytool_arena::ArenaVec::with_capacity_in(compressed.len() * 3, arena);
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let n = dec.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(&chunk[..n]);
    }
    Some(out)
}

fn write_bhd_cache(key: &str, source: &str, data: &[u8]) {
    if let Some(backend) = cache_backend() {
        backend.put("bhd5", key, source, data);
        return;
    }
    let Some(dir) = bhd_cache_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(format!("{key}.bhd5z"));
    let mut enc = flate2::write::DeflateEncoder::new(
        Vec::with_capacity(data.len() / 2),
        flate2::Compression::fast(),
    );
    if enc.write_all(data).is_err() {
        return;
    }
    let Ok(compressed) = enc.finish() else { return };
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&tmp, &compressed).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

#[allow(unused_mut)]
fn read_exact_positional(file: &File, mut offset: u64, mut buf: &mut [u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(buf, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        while !buf.is_empty() {
            let n = file.seek_read(buf, offset)?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "unexpected EOF",
                ));
            }
            offset += n as u64;
            buf = &mut buf[n..];
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (file, offset, buf);
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "positional read unsupported",
        ))
    }
}

fn read_file_into_arena<'a>(
    path: &Path,
    arena: &'a veyveytool_arena::Arena,
) -> Result<veyveytool_arena::ArenaVec<'a, u8>> {
    let mut file = File::open(path).with_context(|| format!("read {}", path.display()))?;
    let len = file.metadata().map(|m| m.len() as usize).unwrap_or(0);
    let mut buf = veyveytool_arena::ArenaVec::with_capacity_in(len, arena);
    if len > 0 {
        buf.resize(len, 0);
        if file.read_exact(&mut buf).is_ok() {
            return Ok(buf);
        }
        buf.clear();
        file.seek(SeekFrom::Start(0))?;
    }
    let mut tmp = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut tmp)
            .with_context(|| format!("read {}", path.display()))?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    Ok(buf)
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
        let name = header_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_owned();
        let (header, encrypted_header) =
            veyveytool_arena::scratch_streaming(|arena| -> Result<_> {
                let raw = read_file_into_arena(header_path, arena)?;
                let encrypted_header = !raw.starts_with(b"BHD5");
                let decrypted;
                let plain: &[u8] = if encrypted_header {
                    let pem = keys
                        .key_cow(game, game_dir, &name)
                        .with_context(|| format!("no RSA key for {name}"))?;
                    let cache_info = bhd_cache_key(header_path, &pem);
                    if let Some((ref key, _)) = cache_info
                        && let Some(cached) = read_bhd_cache(key, arena)
                        && cached.starts_with(b"BHD5")
                    {
                        decrypted = cached;
                    } else {
                        decrypted = crypto::RsaKey::from_pem(&pem)?.decrypt_in(&raw, arena)?;
                        if let Some((ref key, ref source)) = cache_info
                            && decrypted.starts_with(b"BHD5")
                        {
                            write_bhd_cache(key, source, &decrypted);
                        }
                    }
                    &decrypted
                } else {
                    &raw
                };
                let mut header =
                    bhd5::parse(plain, game.format()).with_context(|| format!("parse {name}"))?;
                if game.format() == Format::EldenRing {
                    fix_elden_ring_aes(plain, &mut header);
                }
                Ok((header, encrypted_header))
            })?;
        let ext_len = if name.len() >= 5 && name[name.len() - 5..].eq_ignore_ascii_case(".bhd5") {
            5
        } else {
            4
        };
        let data_name = format!("{}.bdt", &name[..name.len().saturating_sub(ext_len)]);
        let data_path = header_path.with_file_name(&data_name);
        let data_file = File::open(&data_path)
            .with_context(|| format!("{} not found", data_path.display()))?;
        let data_len = data_file
            .metadata()
            .with_context(|| format!("stat {}", data_path.display()))?
            .len();
        let names = keys.dictionary_map(game, &name);
        Ok(Self {
            name,
            header_path: header_path.to_path_buf(),
            data_path,
            header,
            encrypted_header,
            names,
            data_file,
            data_len,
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
        // Expand the AES key schedule once for the whole entry.
        let cipher = entry
            .aes
            .as_ref()
            .filter(|a| !a.ranges.is_empty())
            .map(|a| crypto::aes128_cipher(&a.key));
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
            if let Some(cipher) = &cipher {
                crypto::aes_decrypt_window_with(&mut buffer[..len], position, cipher, ranges)?;
            }
            let keep = (total.saturating_sub(position)).min(len as u64) as usize;
            out.write_all(&buffer[..keep])?;
            position = end;
        }
        Ok(total)
    }

    /// Read and decrypt one entry into `data` (reusing its allocation).
    pub fn read_entry_into(
        &self,
        file: &mut File,
        entry: &Entry,
        data: &mut Vec<u8>,
    ) -> Result<()> {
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
        let padded = usize::try_from(entry.padded_size)?;
        data.clear();
        data.resize(padded, 0);
        file.seek(SeekFrom::Start(entry.offset))?;
        file.read_exact(data).with_context(|| {
            format!(
                "read {:#x} bytes at {:#x} from {}",
                entry.padded_size, entry.offset, self.name
            )
        })?;
        if let Some(aes) = &entry.aes {
            crypto::aes_decrypt(data, &aes.key, &aes.ranges)?;
        }
        if let Some(size) = entry.size
            && (size as usize) < data.len()
        {
            data.truncate(size as usize);
        }
        Ok(())
    }

    /// Read and decrypt one entry using the archive's pre-opened BDT handle (lock-free `pread`).
    pub fn read_entry_fast(&self, entry: &Entry) -> Result<Vec<u8>> {
        ensure!(
            entry
                .offset
                .checked_add(entry.padded_size)
                .is_some_and(|end| end <= self.data_len),
            "entry of {:#x} bytes at {:#x} is past the end of {} ({:#x})",
            entry.padded_size,
            entry.offset,
            self.name,
            self.data_len
        );
        let padded = usize::try_from(entry.padded_size)?;
        let mut data = vec![0u8; padded];
        read_exact_positional(&self.data_file, entry.offset, &mut data).with_context(|| {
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

    /// Read and decrypt one entry using `file` (an open handle on the BDT).
    pub fn read_entry(&self, file: &mut File, entry: &Entry) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.read_entry_into(file, entry, &mut data)?;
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
    index: FxHashMap<u64, (usize, usize)>,
    loose: std::sync::OnceLock<FxHashMap<String, PathBuf>>,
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
        let total: usize = archives.iter().map(|a| a.header.entries.len()).sum();
        let mut index = FxHashMap::with_capacity_and_hasher(total, Default::default());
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
        use rayon::prelude::*;
        let present: Vec<(&str, PathBuf)> = game
            .archives()
            .iter()
            .filter_map(|&bhd| resolve_ci(dir, bhd).map(|path| (bhd, path)))
            .collect();
        let results: Vec<Result<Archive, String>> = present
            .par_iter()
            .map(|(bhd, path)| {
                Archive::open_path(game, dir, path, keys)
                    .map_err(|error| format!("{bhd}: {error:#}"))
            })
            .collect();
        let mut archives = Vec::with_capacity(results.len());
        let mut errors = Vec::new();
        for res in results {
            match res {
                Ok(archive) => archives.push(archive),
                Err(error) => errors.push(error),
            }
        }
        if archives.is_empty() && !errors.is_empty() {
            bail!("could not open any archive:\n{}", errors.join("\n"));
        }
        let mut files = Self::from_archives(game, dir, archives);
        files.skipped = errors;
        Ok(files)
    }

    fn loose(&self) -> &FxHashMap<String, PathBuf> {
        self.loose.get_or_init(|| {
            let mut map = FxHashMap::default();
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
        let loose = self.loose();
        let hash = if loose.is_empty() {
            bhd5::hash(path, self.game.format())
        } else {
            let found = veyveytool_arena::scratch_small(|arena| {
                let norm = bhd5::normalize_in(path, arena);
                if let Some(real) = loose.get(norm.as_str()) {
                    return Ok(Location::Loose(real.clone()));
                }
                Err(bhd5::hash_normalized(norm.as_str(), self.game.format()))
            });
            match found {
                Ok(loc) => return Some(loc),
                Err(h) => h,
            }
        };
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
                archive.read_entry_fast(&archive.header.entries[entry])
            }
        }
    }

    /// Read many files in parallel, sorting archive entries by `(archive, offset)`
    /// for sequential disk/page-cache reads and issuing OS read-ahead hints.
    pub fn read_batch(&self, paths: &[&str]) -> Vec<Result<Vec<u8>>> {
        use rayon::prelude::*;
        if paths.is_empty() {
            return Vec::new();
        }
        enum Job {
            Missing(String),
            Loose(PathBuf),
            Archive {
                archive: usize,
                entry: usize,
                offset: u64,
            },
        }
        let mut jobs: Vec<(usize, Job)> = paths
            .iter()
            .enumerate()
            .map(|(idx, &path)| {
                let job = match self.locate(path) {
                    None => Job::Missing(path.to_owned()),
                    Some(Location::Loose(p)) => Job::Loose(p),
                    Some(Location::Archive { archive, entry }) => {
                        let offset = self.archives[archive].header.entries[entry].offset;
                        Job::Archive {
                            archive,
                            entry,
                            offset,
                        }
                    }
                };
                (idx, job)
            })
            .collect();

        // Sort archive jobs by `(archive, offset)` for sequential `.bdt` access.
        jobs.sort_unstable_by_key(|(_, job)| match job {
            Job::Archive {
                archive, offset, ..
            } => (0u8, *archive, *offset),
            Job::Loose(_) => (1u8, 0, 0),
            Job::Missing(_) => (2u8, 0, 0),
        });

        let results: Vec<(usize, Result<Vec<u8>>)> = jobs
            .into_par_iter()
            .map(|(idx, job)| {
                let res = match job {
                    Job::Missing(path) => Err(anyhow::anyhow!("{path} not found")),
                    Job::Loose(real) => {
                        std::fs::read(&real).with_context(|| format!("read {}", real.display()))
                    }
                    Job::Archive { archive, entry, .. } => {
                        let arch = &self.archives[archive];
                        arch.read_entry_fast(&arch.header.entries[entry])
                    }
                };
                (idx, res)
            })
            .collect();

        let mut ordered: Vec<Option<Result<Vec<u8>>>> = (0..paths.len()).map(|_| None).collect();
        for (idx, res) in results {
            ordered[idx] = Some(res);
        }
        ordered
            .into_iter()
            .map(|slot| slot.expect("every batch index filled"))
            .collect()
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

#[inline(always)]
fn utf8_char_width(first_byte: u8) -> usize {
    if first_byte < 0x80 {
        1
    } else if first_byte < 0xE0 {
        2
    } else if first_byte < 0xF0 {
        3
    } else {
        4
    }
}

/// Simple glob: `*` matches anything (including `/`), `?` one character.
/// Operates directly over UTF-8 byte slices with zero allocations.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p = pattern.as_bytes();
    let t = text.as_bytes();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ti < t.len() {
        if pi < p.len() {
            let pb = p[pi];
            if pb == b'*' {
                star = Some(pi);
                mark = ti;
                pi += 1;
                continue;
            }
            let tb = t[ti];
            if pb == b'?' {
                pi += 1;
                ti += utf8_char_width(tb);
                continue;
            }
            if pb < 0x80 && tb < 0x80 {
                if pb == tb {
                    pi += 1;
                    ti += 1;
                    continue;
                }
            } else {
                let pw = utf8_char_width(pb);
                let tw = utf8_char_width(tb);
                if pw == tw && p[pi..pi + pw] == t[ti..ti + tw] {
                    pi += pw;
                    ti += tw;
                    continue;
                }
            }
        }
        if let Some(s) = star {
            pi = s + 1;
            mark += utf8_char_width(t[mark]);
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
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
        let data_file = File::open(&data_path).unwrap();
        let data_len = data.len() as u64;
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
            data_file,
            data_len,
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
                    ranges: smallvec::SmallVec::from_vec(ranges),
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
        // Multi-byte UTF-8 characters with `?` and `*`
        assert!(glob_match("a?b", "aéb"));
        assert!(!glob_match("a??b", "aéb"));
        assert!(glob_match("a*é*b", "axxxéyyyb"));
        assert!(!glob_match("aéb", "aèb"));
        assert!(glob_match("*テスト*", "/path/テスト_file.bin"));
        assert!(glob_match("*", ""));
        assert!(glob_match("***", ""));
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
