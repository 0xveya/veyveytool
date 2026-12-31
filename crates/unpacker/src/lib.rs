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
#[cfg(feature = "cli")]
mod cli_repack;
pub mod compare;
pub mod crypto;
pub mod unpack;
pub use veyveytool_repack as repack;

use anyhow::{Context, Result, bail, ensure};
use bhd5::{Entry, Format, Header};
use rustc_hash::FxHashMap;
use std::borrow::Cow;
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::panic::resume_unwind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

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

mod game;
pub use game::GameKind;
pub(crate) use game::resolve_ci;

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

    fn gunzip_dictionary(&self, game: GameKind, bhd: &str) -> Option<String> {
        let stem = Path::new(bhd).file_stem().and_then(|s| s.to_str())?;
        if let Some(plain) = self.dir.as_ref().and_then(|dir| {
            std::fs::read(
                dir.join(game.keys()?)
                    .join("Hash")
                    .join(format!("{stem}.txt")),
            )
            .ok()
        }) {
            return Some(utf8_valid_lines(&plain).to_owned());
        }
        let packed = self.read(game, "Hash", &format!("{stem}.txt.gz"))?;
        let hint = if packed.len() >= 4 {
            let isize_len =
                u32::from_le_bytes(packed[packed.len() - 4..].try_into().expect("4 bytes"))
                    as usize;
            isize_len.min(packed.len().saturating_mul(64).max(1 << 16))
        } else {
            0
        };
        let mut out = Vec::with_capacity(hint);
        let mut dec = flate2::read::GzDecoder::new(packed.as_ref());
        dec.read_to_end(&mut out).ok()?;
        match String::from_utf8(out) {
            Ok(s) => Some(s),
            Err(e) => {
                let mut raw = e.into_bytes();
                let valid = utf8_valid_lines(&raw).len();
                raw.truncate(valid);
                String::from_utf8(raw).ok()
            }
        }
    }

    fn build_name_table(&self, game: GameKind, bhd: &str) -> NameTable {
        let Some(text) = self.gunzip_dictionary(game, bhd) else {
            return NameTable::default();
        };
        NameTable::from_text(text, game.format())
    }
}

/// Compact single-buffer hash-to-path lookup table using Fibonacci open addressing.
///
/// Bundled dictionaries are already normalized ASCII, so their decompressed text
/// is indexed in place in parallel with zero per-line `String` allocations.
#[derive(Default)]
struct NameTable {
    buf: Box<str>,
    /// Flat open-addressed slots: `(hash, byte_offset, byte_len)`. `len == 0` marks empty.
    slots: Box<[(u64, u32, u32)]>,
    shift: u32,
}

impl NameTable {
    fn from_text(text: String, format: Format) -> Self {
        let bytes = text.as_bytes();
        // Fast path: index already-normalized ASCII lines directly inside `text`
        // without copying or allocating per line.
        if let Some(pairs) = Self::hash_normalized_lines(bytes, format) {
            return Self::from_buf_and_pairs(text.into_boxed_str(), &pairs);
        }
        // Fallback for external dictionaries containing unnormalized paths.
        let mut norm_buf = String::with_capacity(text.len());
        let mut pairs = Vec::with_capacity(memchr::memchr_iter(b'\n', bytes).count() + 1);
        for line in text.lines() {
            if !line.trim().is_empty() {
                let norm = bhd5::normalize(line);
                let hash = bhd5::hash_normalized(&norm, format);
                let start = norm_buf.len();
                norm_buf.push_str(&norm);
                if let (Ok(off), Ok(len)) = (u32::try_from(start), u32::try_from(norm.len()))
                    && len > 0
                {
                    pairs.push((hash, off, len));
                }
            }
        }
        Self::from_buf_and_pairs(norm_buf.into_boxed_str(), &pairs)
    }

    /// Hash lines of `bytes` in place if every non-empty line is already normalized ASCII.
    /// Splits large dictionaries across threads of their own: a table is made while
    /// others wait for it. In rayon's pool the thread that makes it would take up
    /// other work meanwhile, and could end up waiting for itself.
    fn hash_normalized_lines(bytes: &[u8], format: Format) -> Option<Vec<(u64, u32, u32)>> {
        if bytes.len() < 128 * 1024 {
            return Self::hash_chunk(bytes, 0, format);
        }
        let chunks =
            std::thread::available_parallelism().map_or(2, |threads| threads.get().clamp(2, 4));
        let target = bytes.len() / chunks;
        let mut bounds = Vec::with_capacity(chunks + 1);
        bounds.push(0usize);
        let mut pos = 0usize;
        while pos + target < bytes.len() {
            let cut = memchr::memchr(b'\n', &bytes[pos + target..])
                .map_or(bytes.len(), |i| pos + target + i + 1);
            if cut > *bounds.last().unwrap() {
                bounds.push(cut);
            }
            pos = cut;
        }
        if *bounds.last().unwrap() < bytes.len() {
            bounds.push(bytes.len());
        }
        let parts: Option<Vec<_>> = std::thread::scope(|threads| {
            let parts: Vec<_> = (bounds.windows(2))
                .map(|w| (w[0], &bytes[w[0]..w[1]]))
                .map(|(start, part)| threads.spawn(move || Self::hash_chunk(part, start, format)))
                .collect();
            (parts.into_iter())
                .map(|part| part.join().unwrap_or_else(|panic| resume_unwind(panic)))
                .collect()
        });
        let parts = parts?;
        let total: usize = parts.iter().map(Vec::len).sum();
        let mut out = Vec::with_capacity(total);
        for part in parts {
            out.extend(part);
        }
        Some(out)
    }

    fn hash_chunk(chunk: &[u8], base_off: usize, format: Format) -> Option<Vec<(u64, u32, u32)>> {
        let est = memchr::memchr_iter(b'\n', chunk).count() + 1;
        let mut out = Vec::with_capacity(est);
        let mut start = 0usize;
        let is_er = format >= Format::EldenRing;
        while start < chunk.len() {
            let end = memchr::memchr(b'\n', &chunk[start..]).map_or(chunk.len(), |i| start + i);
            let mut s = start;
            let mut e = end;
            while s < e && matches!(chunk[s], b' ' | b'\t' | b'\r') {
                s += 1;
            }
            while e > s && matches!(chunk[e - 1], b' ' | b'\t' | b'\r') {
                e -= 1;
            }
            if s < e {
                let line = &chunk[s..e];
                if line[0] != b'/' {
                    return None;
                }
                let hash = if is_er {
                    let mut h = 0u64;
                    for &b in line {
                        if !b.is_ascii() || b == b':' || b == b'\\' || b.is_ascii_uppercase() {
                            return None;
                        }
                        h = h.wrapping_mul(133).wrapping_add(u64::from(b));
                    }
                    h
                } else {
                    let mut h = 0u32;
                    for &b in line {
                        if !b.is_ascii() || b == b':' || b == b'\\' || b.is_ascii_uppercase() {
                            return None;
                        }
                        h = h.wrapping_mul(37).wrapping_add(u32::from(b));
                    }
                    u64::from(h)
                };
                let off = u32::try_from(base_off + s).ok()?;
                let len = u32::try_from(e - s).ok()?;
                out.push((hash, off, len));
            }
            start = if end < chunk.len() { end + 1 } else { end };
        }
        Some(out)
    }

    fn from_buf_and_pairs(buf: Box<str>, pairs: &[(u64, u32, u32)]) -> Self {
        if pairs.is_empty() {
            return Self::default();
        }
        let cap = (pairs.len().saturating_mul(2)).next_power_of_two().max(16);
        let mask = cap - 1;
        let shift = 64 - cap.trailing_zeros();
        let mut slots = vec![(0u64, 0u32, 0u32); cap].into_boxed_slice();
        for &(hash, off, len) in pairs {
            if len == 0 {
                continue;
            }
            let mut idx = (hash.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> shift) as usize;
            loop {
                let slot = &mut slots[idx];
                if slot.2 == 0 || slot.0 == hash {
                    *slot = (hash, off, len);
                    break;
                }
                idx = (idx + 1) & mask;
            }
        }
        Self { buf, slots, shift }
    }

    #[inline]
    fn get(&self, hash: u64) -> Option<&str> {
        if self.slots.is_empty() {
            return None;
        }
        let mask = self.slots.len() - 1;
        let mut idx = (hash.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> self.shift) as usize;
        loop {
            let (h, off, len) = self.slots[idx];
            if len == 0 {
                return None;
            }
            if h == hash {
                let start = off as usize;
                return Some(&self.buf[start..start + len as usize]);
            }
            idx = (idx + 1) & mask;
        }
    }
}

/// Backing store for lazy on-demand AES metadata reads from a BHD5 header.
///
/// Only the header, bucket table, and entry records are decrypted when opening
/// an archive; SHA tables are never read and AES key/range blocks are decrypted
/// only for entries whose payloads are actually accessed.
enum AesSource {
    PlainFile {
        file: File,
        len: usize,
    },
    Encrypted {
        file: File,
        file_len: usize,
        pem: Option<Cow<'static, str>>,
        key: OnceLock<Arc<crypto::RsaKey>>,
        blocks: RwLock<FxHashMap<u32, Box<[u8]>>>,
    },
}

impl AesSource {
    fn rsa_key<'a>(
        pem: &Option<Cow<'static, str>>,
        slot: &'a OnceLock<Arc<crypto::RsaKey>>,
    ) -> Result<&'a Arc<crypto::RsaKey>> {
        if let Some(key) = slot.get() {
            return Ok(key);
        }
        let pem = pem
            .as_deref()
            .context("missing RSA key for lazy AES resolution")?;
        let parsed = Arc::new(crypto::RsaKey::from_pem(pem)?);
        let _ = slot.set(parsed);
        Ok(slot.get().expect("just initialized"))
    }

    fn read_plain_bytes(&self, offset: usize, dst: &mut [u8]) -> Result<()> {
        if dst.is_empty() {
            return Ok(());
        }
        match self {
            Self::PlainFile { file, len } => {
                ensure!(
                    offset.checked_add(dst.len()).is_some_and(|end| end <= *len),
                    "AES metadata at {offset:#x}+{} is out of bounds",
                    dst.len()
                );
                read_exact_positional(file, offset as u64, dst)?;
                Ok(())
            }
            Self::Encrypted {
                file,
                file_len,
                pem,
                key,
                blocks,
            } => {
                let key = Self::rsa_key(pem, key)?;
                let key_size = key.key_size();
                let plain_size = key.plain_block_size();
                let plain_len = (*file_len / key_size) * plain_size;
                ensure!(
                    offset
                        .checked_add(dst.len())
                        .is_some_and(|end| end <= plain_len),
                    "AES metadata at {offset:#x}+{} is out of bounds ({plain_len:#x})",
                    dst.len()
                );
                let first_block = (offset / plain_size) as u32;
                let last_block = ((offset + dst.len() - 1) / plain_size) as u32;

                // Fast path: every needed block is already cached.
                {
                    let guard = blocks.read().expect("blocks lock");
                    if (first_block..=last_block).all(|b| guard.contains_key(&b)) {
                        copy_from_blocks(&guard, plain_size, offset, dst);
                        return Ok(());
                    }
                }

                // Slow path: decrypt missing block(s) outside the write lock.
                let mut missing = Vec::new();
                {
                    let guard = blocks.read().expect("blocks lock");
                    for b in first_block..=last_block {
                        if !guard.contains_key(&b) {
                            missing.push(b);
                        }
                    }
                }
                if !missing.is_empty() {
                    let mut enc_buf = vec![0u8; missing.len() * key_size];
                    for (i, &b) in missing.iter().enumerate() {
                        read_exact_positional(
                            file,
                            u64::from(b) * key_size as u64,
                            &mut enc_buf[i * key_size..(i + 1) * key_size],
                        )?;
                    }
                    let mut plain_buf = vec![0u8; missing.len() * plain_size];
                    key.decrypt_blocks_into(&enc_buf, &mut plain_buf)?;
                    let mut guard = blocks.write().expect("blocks lock");
                    for (i, &b) in missing.iter().enumerate() {
                        let slice = &plain_buf[i * plain_size..(i + 1) * plain_size];
                        guard.entry(b).or_insert_with(|| slice.into());
                    }
                }
                let guard = blocks.read().expect("blocks lock");
                copy_from_blocks(&guard, plain_size, offset, dst);
                Ok(())
            }
        }
    }

    /// Decrypt the RSA blocks covering every non-zero offset in `offsets` in
    /// one batched parallel pass (used before bulk extraction / batch reads).
    fn prefetch(&self, offsets: &[u64]) -> Result<()> {
        let Self::Encrypted {
            file,
            file_len,
            pem,
            key,
            blocks,
        } = self
        else {
            return Ok(());
        };
        if offsets.is_empty() {
            return Ok(());
        }
        let key = Self::rsa_key(pem, key)?;
        let key_size = key.key_size();
        let plain_size = key.plain_block_size();
        let total_blocks = *file_len / key_size;
        let plain_len = total_blocks * plain_size;
        if plain_len == 0 {
            return Ok(());
        }
        // Standard AES record with 2 ranges is 20 + 32 = 52 bytes; cover up to 52 bytes
        // upfront (rarer longer records fall back to on-demand reads for extra blocks).
        let mut needed: Vec<u32> = Vec::with_capacity(offsets.len());
        {
            let guard = blocks.read().expect("blocks lock");
            for &off in offsets {
                let Ok(off) = usize::try_from(off) else {
                    continue;
                };
                if off == 0 || off >= plain_len {
                    continue;
                }
                let end = (off + 52).min(plain_len) - 1;
                let first = (off / plain_size) as u32;
                let last = (end / plain_size) as u32;
                for b in first..=last {
                    if !guard.contains_key(&b) {
                        needed.push(b);
                    }
                }
            }
        }
        if needed.is_empty() {
            return Ok(());
        }
        needed.sort_unstable();
        needed.dedup();

        // Read contiguous runs of encrypted blocks into one flat buffer, then
        // decrypt the whole batch in parallel (using 4-way AVX2 / 8-way IFMA).
        let mut enc_buf = vec![0u8; needed.len() * key_size];
        let mut run_start = 0usize;
        while run_start < needed.len() {
            let mut run_end = run_start + 1;
            while run_end < needed.len() && needed[run_end] == needed[run_end - 1] + 1 {
                run_end += 1;
            }
            let file_off = u64::from(needed[run_start]) * key_size as u64;
            read_exact_positional(
                file,
                file_off,
                &mut enc_buf[run_start * key_size..run_end * key_size],
            )?;
            run_start = run_end;
        }
        let mut plain_buf = vec![0u8; needed.len() * plain_size];
        key.decrypt_blocks_into(&enc_buf, &mut plain_buf)?;

        let mut guard = blocks.write().expect("blocks lock");
        guard.reserve(needed.len());
        for (i, &b) in needed.iter().enumerate() {
            let slice = &plain_buf[i * plain_size..(i + 1) * plain_size];
            guard.entry(b).or_insert_with(|| slice.into());
        }
        Ok(())
    }
}

fn copy_from_blocks(
    blocks: &FxHashMap<u32, Box<[u8]>>,
    plain_size: usize,
    offset: usize,
    mut dst: &mut [u8],
) {
    let mut cur = offset;
    while !dst.is_empty() {
        let b = (cur / plain_size) as u32;
        let in_block = cur % plain_size;
        let take = dst.len().min(plain_size - in_block);
        let block = &blocks[&b];
        dst[..take].copy_from_slice(&block[in_block..in_block + take]);
        cur += take;
        dst = &mut dst[take..];
    }
}

/// One opened BHD/BDT pair.
pub struct Archive {
    pub name: String,
    pub header_path: PathBuf,
    pub data_path: PathBuf,
    pub header: Header,
    pub encrypted_header: bool,
    /// Lazily loaded compact dictionary table (skipped completely for single-file reads).
    names: OnceLock<NameTable>,
    dict_source: Option<(GameKind, KeySource)>,
    /// Pre-opened BDT file handle + length for lock-free positional `pread` reads.
    data_file: File,
    data_len: u64,
    /// Backing store for lazy on-demand AES metadata resolution.
    aes_source: Option<AesSource>,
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
    Some(base.join("veyveytool").join("bhd-v3"))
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
        let raw = backend.get("bhd5-tree", key)?;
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
        backend.put("bhd5-tree", key, source, data);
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
        let format = game.format();
        let header_file =
            File::open(header_path).with_context(|| format!("read {}", header_path.display()))?;
        let enc_len = usize::try_from(
            header_file
                .metadata()
                .with_context(|| format!("stat {}", header_path.display()))?
                .len(),
        )?;
        let mut magic = [0u8; 4];
        if enc_len >= 4 {
            read_exact_positional(&header_file, 0, &mut magic)
                .with_context(|| format!("read {}", header_path.display()))?;
        }
        let encrypted_header = enc_len >= 4 && &magic != b"BHD5";

        let (header, aes_source) = veyveytool_arena::scratch_streaming(|arena| -> Result<_> {
            if !encrypted_header {
                let prefix_len = enc_len.min(bhd5::HEADER_PREFIX_LEN);
                let mut prefix = veyveytool_arena::ArenaVec::with_capacity_in(prefix_len, arena);
                prefix.resize(prefix_len, 0);
                read_exact_positional(&header_file, 0, &mut prefix)
                    .with_context(|| format!("read {}", header_path.display()))?;
                let meta = bhd5::parse_header_meta(&prefix, format, enc_len)
                    .with_context(|| format!("parse {name}"))?;
                let mut buf = veyveytool_arena::ArenaVec::with_capacity_in(meta.buckets_end, arena);
                buf.resize(meta.buckets_end, 0);
                read_exact_positional(&header_file, 0, &mut buf)
                    .with_context(|| format!("read {}", header_path.display()))?;
                let tree_end = bhd5::scan_entries_end(&buf, &meta, format, enc_len)
                    .with_context(|| format!("parse {name}"))?;
                if tree_end > buf.len() {
                    let old = buf.len();
                    buf.resize(tree_end, 0);
                    read_exact_positional(&header_file, old as u64, &mut buf[old..tree_end])
                        .with_context(|| format!("read {}", header_path.display()))?;
                }
                let header = bhd5::parse_tree(&buf, format, enc_len)
                    .with_context(|| format!("parse {name}"))?;
                return Ok((
                    header,
                    AesSource::PlainFile {
                        file: header_file,
                        len: enc_len,
                    },
                ));
            }

            let pem = keys
                .key_cow(game, game_dir, &name)
                .with_context(|| format!("no RSA key for {name}"))?;
            let cache_info = bhd_cache_key(header_path, &pem);
            if let Some((ref cache_key, _)) = cache_info
                && let Some(cached) = read_bhd_cache(cache_key, arena)
                && cached.starts_with(b"BHD5")
            {
                let header = bhd5::parse_tree(&cached, format, enc_len)
                    .with_context(|| format!("parse {name}"))?;
                return Ok((
                    header,
                    AesSource::Encrypted {
                        file: header_file,
                        file_len: enc_len,
                        pem: Some(pem),
                        key: OnceLock::new(),
                        blocks: RwLock::new(FxHashMap::default()),
                    },
                ));
            }

            let rsa = Arc::new(crypto::RsaKey::from_pem(&pem)?);
            let key_size = rsa.key_size();
            let plain_size = rsa.plain_block_size();
            ensure!(
                enc_len > 0 && enc_len.is_multiple_of(key_size),
                "header length {enc_len} is not a multiple of the {key_size}-byte key"
            );
            let total_blocks = enc_len / key_size;
            let plain_len = total_blocks * plain_size;

            // Decrypt only the contiguous prefix covering header + buckets +
            // entry records, leaving SHA tables unread and AES blocks lazy.
            let mut decrypted = veyveytool_arena::ArenaVec::new_in(arena);
            let mut enc_scratch = veyveytool_arena::ArenaVec::new_in(arena);
            let mut ensure_plain = |decrypted: &mut veyveytool_arena::ArenaVec<'_, u8>,
                                    needed: usize|
             -> Result<()> {
                let blocks_needed = needed.div_ceil(plain_size).min(total_blocks);
                let already = decrypted.len() / plain_size;
                if blocks_needed <= already {
                    return Ok(());
                }
                let add_blocks = blocks_needed - already;
                let enc_bytes = add_blocks * key_size;
                enc_scratch.resize(enc_bytes, 0);
                read_exact_positional(
                    &header_file,
                    (already * key_size) as u64,
                    &mut enc_scratch[..enc_bytes],
                )
                .with_context(|| format!("read {}", header_path.display()))?;
                let old_plain = decrypted.len();
                decrypted.resize(blocks_needed * plain_size, 0);
                rsa.decrypt_blocks_into(&enc_scratch[..enc_bytes], &mut decrypted[old_plain..])?;
                Ok(())
            };

            ensure_plain(&mut decrypted, bhd5::HEADER_PREFIX_LEN)?;
            let meta = bhd5::parse_header_meta(&decrypted, format, plain_len)
                .with_context(|| format!("parse {name}"))?;
            ensure_plain(&mut decrypted, meta.buckets_end)?;
            let tree_end = bhd5::scan_entries_end(&decrypted, &meta, format, plain_len)
                .with_context(|| format!("parse {name}"))?;
            ensure_plain(&mut decrypted, tree_end)?;
            let header = bhd5::parse_tree(&decrypted, format, plain_len)
                .with_context(|| format!("parse {name}"))?;
            if let Some((ref cache_key, ref source)) = cache_info
                && decrypted.starts_with(b"BHD5")
            {
                write_bhd_cache(cache_key, source, &decrypted[..tree_end]);
            }
            Ok((
                header,
                AesSource::Encrypted {
                    file: header_file,
                    file_len: enc_len,
                    pem: None,
                    key: OnceLock::from(rsa),
                    blocks: RwLock::new(FxHashMap::default()),
                },
            ))
        })?;
        let ext_len = if name.len() >= 5 && name[name.len() - 5..].eq_ignore_ascii_case(".bhd5") {
            5
        } else {
            4
        };
        let data_name = format!("{}.bdt", &name[..name.len().saturating_sub(ext_len)]);
        let data_path = header_path.with_file_name(&data_name);
        let data_file =
            File::open(&data_path).with_context(|| format!("{} not found", data_path.display()))?;
        let data_len = data_file
            .metadata()
            .with_context(|| format!("stat {}", data_path.display()))?
            .len();
        Ok(Self {
            name,
            header_path: header_path.to_path_buf(),
            data_path,
            header,
            encrypted_header,
            names: OnceLock::new(),
            dict_source: Some((game, keys.clone())),
            data_file,
            data_len,
            aes_source: Some(aes_source),
        })
    }

    #[inline]
    fn name_table(&self) -> &NameTable {
        self.names.get_or_init(|| match &self.dict_source {
            Some((game, keys)) => keys.build_name_table(*game, &self.name),
            None => NameTable::default(),
        })
    }

    pub(crate) fn warm_name_table(&self) {
        let _ = self.name_table();
    }

    pub fn name_of(&self, entry: &Entry) -> Option<&str> {
        self.name_table().get(entry.hash)
    }

    /// Look up an entry index by path hash using BHD5's native hash buckets
    /// (`bucket = hash % buckets`) without building an external HashMap.
    #[inline]
    pub fn find_entry(&self, hash: u64) -> Option<usize> {
        let h = &self.header;
        if h.bucket_indexed && h.buckets > 0 && h.bucket_offsets.len() == h.buckets as usize + 1 {
            let b = (hash % u64::from(h.buckets)) as usize;
            let start = h.bucket_offsets[b] as usize;
            let end = h.bucket_offsets[b + 1] as usize;
            for idx in (start..end).rev() {
                if h.entries[idx].hash == hash {
                    return Some(idx);
                }
            }
            return None;
        }
        h.entries.iter().rposition(|e| e.hash == hash)
    }

    /// Resolve an entry's AES key and ranges, lazily decrypting only the header
    /// RSA block(s) at `entry.aes_offset` when needed.
    pub fn resolve_aes<'a>(&'a self, entry: &'a Entry) -> Result<Option<Cow<'a, bhd5::AesInfo>>> {
        if let Some(aes) = &entry.aes {
            return Ok(Some(Cow::Borrowed(aes)));
        }
        if entry.aes_offset == 0 {
            return Ok(None);
        }
        let offset = usize::try_from(entry.aes_offset)?;
        let source = self
            .aes_source
            .as_ref()
            .with_context(|| format!("no header backing store for AES offset {offset:#x}"))?;
        let mut head = [0u8; 20];
        source.read_plain_bytes(offset, &mut head)?;
        let key: [u8; 16] = head[..16].try_into().expect("16 bytes");
        let count_bytes: [u8; 4] = head[16..20].try_into().expect("4 bytes");
        let range_count = if self.header.big_endian {
            u32::from_be_bytes(count_bytes)
        } else {
            u32::from_le_bytes(count_bytes)
        } as usize;
        ensure!(range_count < 10_000, "bad AES range count");
        let byte_len = range_count * 16;
        let mut stack = [0u8; 64];
        let mut heap = Vec::new();
        let range_bytes: &mut [u8] = if byte_len <= stack.len() {
            &mut stack[..byte_len]
        } else {
            heap.resize(byte_len, 0);
            &mut heap
        };
        if byte_len > 0 {
            source.read_plain_bytes(offset + 20, range_bytes)?;
        }
        let parsed = bhd5::parse_aes_ranges(
            key,
            range_bytes,
            range_count,
            self.header.big_endian,
            self.header.format,
            entry.padded_size,
        )?;
        Ok(parsed.map(Cow::Owned))
    }

    /// Whether `entry` has any AES-encrypted ranges (resolves lazily if needed).
    pub fn is_encrypted(&self, entry: &Entry) -> bool {
        self.resolve_aes(entry)
            .ok()
            .flatten()
            .is_some_and(|aes| !aes.ranges.is_empty())
    }

    /// Batch-decrypt the RSA header blocks needed for the AES metadata of
    /// `entry_indices` in one parallel pass.
    pub(crate) fn prefetch_aes_blocks(&self, entry_indices: &[usize]) -> Result<()> {
        let Some(source) = &self.aes_source else {
            return Ok(());
        };
        let offsets: Vec<u64> = entry_indices
            .iter()
            .filter_map(|&idx| {
                let entry = self.header.entries.get(idx)?;
                (entry.aes.is_none() && entry.aes_offset != 0).then_some(entry.aes_offset)
            })
            .collect();
        source.prefetch(&offsets)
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
        let aes = self.resolve_aes(entry)?;
        let ranges: &[(i64, i64)] = aes.as_ref().map_or(&[], |a| &a.ranges);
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
        let cipher = aes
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
        if let Some(aes) = self.resolve_aes(entry)? {
            crypto::aes_decrypt(data, &aes.key, &aes.ranges)?;
        }
        if let Some(size) = entry.size
            && (size as usize) < data.len()
        {
            data.truncate(size as usize);
        }
        Ok(())
    }

    /// Stream one entry into `out` through `buffer` using the pre-opened BDT
    /// handle via positional `pread` (no per-entry `fstat` or `lseek`).
    pub(crate) fn copy_entry_fast(
        &self,
        entry: &Entry,
        out: &mut impl std::io::Write,
        buffer: &mut Vec<u8>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<u64> {
        const CHUNK: u64 = 1 << 20;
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
        let aes = self.resolve_aes(entry)?;
        let ranges: &[(i64, i64)] = aes.as_ref().map_or(&[], |a| &a.ranges);
        for &(start, end) in ranges {
            if start < 0 || end < 0 || start == end {
                continue;
            }
            ensure!(
                start < end && end as u64 <= entry.padded_size && (end - start) % 16 == 0,
                "AES range {start:#x}..{end:#x} is out of bounds or not block aligned"
            );
        }
        let cipher = aes
            .as_ref()
            .filter(|a| !a.ranges.is_empty())
            .map(|a| crypto::aes128_cipher(&a.key));
        let total = entry
            .size
            .map_or(entry.padded_size, |s| s.min(entry.padded_size));
        let limit = total.div_ceil(16).saturating_mul(16).min(entry.padded_size);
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
            read_exact_positional(&self.data_file, entry.offset + position, &mut buffer[..len])
                .with_context(|| {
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

    /// Read and decrypt one entry into `data` using the pre-opened BDT handle
    /// via positional `pread` (reusing `data`'s allocation).
    pub(crate) fn read_entry_fast_into(&self, entry: &Entry, data: &mut Vec<u8>) -> Result<()> {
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
        data.clear();
        data.resize(padded, 0);
        read_exact_positional(&self.data_file, entry.offset, data).with_context(|| {
            format!(
                "read {:#x} bytes at {:#x} from {}",
                entry.padded_size, entry.offset, self.name
            )
        })?;
        if let Some(aes) = self.resolve_aes(entry)? {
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
        let mut data = Vec::new();
        self.read_entry_fast_into(entry, &mut data)?;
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
    /// Top-level entries of `dir` (lowercase name -> `(path, is_dir)`), used by
    /// `locate` to skip recursive loose scans when no matching top folder exists.
    top_entries: OnceLock<FxHashMap<String, (PathBuf, bool)>>,
    loose: OnceLock<FxHashMap<String, PathBuf>>,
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
        Self {
            game,
            dir: dir.to_path_buf(),
            archives,
            top_entries: OnceLock::new(),
            loose: OnceLock::new(),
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
            // A link can lead back up, so follow each one's target only once.
            let mut linked: HashSet<_> = self.dir.canonicalize().into_iter().collect();
            while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if !entry.file_type().is_ok_and(|t| t.is_file()) && path.is_dir() {
                        let follow = !path.is_symlink()
                            || (path.canonicalize()).is_ok_and(|target| linked.insert(target));
                        if follow {
                            stack.push(path);
                        }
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

    fn top_entries(&self) -> &FxHashMap<String, (PathBuf, bool)> {
        self.top_entries.get_or_init(|| {
            let mut map = FxHashMap::default();
            let Ok(entries) = std::fs::read_dir(&self.dir) else {
                return map;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                let is_dir = !entry.file_type().is_ok_and(|t| t.is_file()) && path.is_dir();
                map.insert(name.to_lowercase(), (path, is_dir));
            }
            map
        })
    }

    fn locate_loose(&self, norm: &str) -> Option<PathBuf> {
        if let Some(loose) = self.loose.get() {
            return loose.get(norm).cloned();
        }
        let rel = norm.strip_prefix('/').unwrap_or(norm);
        if rel.is_empty() {
            return None;
        }
        let (first, rest) = match rel.split_once('/') {
            Some((head, tail)) => (head, Some(tail)),
            None => (rel, None),
        };
        let (top_path, is_dir) = self.top_entries().get(first)?;
        match (rest, *is_dir) {
            (None, false) => Some(top_path.clone()),
            (Some(tail), true) => resolve_ci(top_path, tail).filter(|p| p.is_file()),
            _ => None,
        }
    }

    pub fn locate(&self, path: &str) -> Option<Location> {
        let found = veyveytool_arena::scratch_small(|arena| {
            let norm = bhd5::normalize_in(path, arena);
            if let Some(real) = self.locate_loose(norm.as_str()) {
                return Ok(Location::Loose(real));
            }
            Err(bhd5::hash_normalized(norm.as_str(), self.game.format()))
        });
        let hash = match found {
            Ok(loc) => return Some(loc),
            Err(h) => h,
        };
        // Later archives override earlier ones.
        for (a, archive) in self.archives.iter().enumerate().rev() {
            if let Some(entry) = archive.find_entry(hash) {
                return Some(Location::Archive { archive: a, entry });
            }
        }
        None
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

        // Prefetch any lazy AES header blocks needed by this batch in parallel.
        let mut by_archive: Vec<Vec<usize>> = vec![Vec::new(); self.archives.len()];
        for (_, job) in &jobs {
            if let Job::Archive { archive, entry, .. } = *job {
                by_archive[archive].push(entry);
            }
        }
        let _ = by_archive
            .par_iter()
            .enumerate()
            .try_for_each(|(a, entries)| self.archives[a].prefetch_aes_blocks(entries));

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

    /// Whether this installation has loose files only (no BHD5/BDT archives).
    pub fn is_loose(&self) -> bool {
        self.archives.is_empty() && self.game.is_loose()
    }

    /// Loose files on disk as `(normalized_path, real_path)`, sorted.
    pub fn loose_entries(&self) -> Vec<(String, PathBuf)> {
        let mut out: Vec<_> = self
            .loose()
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        out.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        out
    }

    /// Known paths starting with `prefix` (loose files and dictionary names
    /// of present entries), sorted.
    pub fn list(&self, prefix: &str) -> Vec<String> {
        use rayon::prelude::*;

        let prefix = bhd5::normalize(prefix);
        let prefix = prefix.as_str();
        let all = prefix == "/";
        // Ensure every archive's dictionary table is loaded in parallel first,
        // then collect `&str` slices directly into their contiguous buffers so
        // sorting and deduplication run without allocating per-entry Strings.
        let mut refs: Vec<&str> = self
            .loose()
            .keys()
            .map(String::as_str)
            .filter(|p| all || p.starts_with(prefix))
            .collect();
        refs.par_extend(self.archives.par_iter().flat_map(|archive| {
            let table = archive.name_table();
            archive.header.entries.par_iter().filter_map(move |entry| {
                table
                    .get(entry.hash)
                    .filter(|n| all || n.starts_with(prefix))
            })
        }));
        refs.par_sort_unstable();
        refs.dedup();
        let mut out = Vec::with_capacity(refs.len());
        out.extend(refs.into_iter().map(str::to_owned));
        out
    }
}

mod glob;
pub use glob::glob_match;

#[cfg(test)]
mod tests;
