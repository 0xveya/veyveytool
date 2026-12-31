//! Safe pure-Rust `.zip` extraction into veyveytool's own data directory.
//!
//! Supports Stored (method 0) and Deflate (method 8) entries using `flate2`,
//! rejects path traversal (`..`, absolute paths, Windows drive letters,
//! symlinks), and enforces file-count and total-byte limits.

use crate::{
    clashes::{ASSET_DIRS, is_game_asset_rel},
    suggest::has_folder_of_other_games,
};
use anyhow::{Context, Result, bail, ensure};
use flate2::read::DeflateDecoder;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
};
use veyveytool_launch::LaunchGame;

const EOCD_SIG: u32 = 0x0605_4b50;
const CD_SIG: u32 = 0x0201_4b50;
const LFH_SIG: u32 = 0x0403_4b50;

/// Safety limits enforced while unpacking a mod `.zip` archive.
#[derive(Clone, Copy, Debug)]
pub struct UnpackLimits {
    pub max_files: usize,
    pub max_total_bytes: u64,
}

impl Default for UnpackLimits {
    fn default() -> Self {
        Self {
            max_files: 20_000,
            max_total_bytes: 4 * 1024 * 1024 * 1024, // 4 GiB
        }
    }
}

/// The folder in `base` that `zip_path`, as it is now, is unpacked into.
pub fn unpacked_folder(zip_path: &Path, base: &Path) -> Result<PathBuf> {
    let info = fs::metadata(zip_path).with_context(|| format!("Open {}", zip_path.display()))?;
    let changed = info
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_secs());
    let key = format!("{}|{}|{changed}", zip_path.display(), info.len());
    let id = key.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    let slug: String = archive_name(zip_path)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .take(40)
        .collect();
    Ok(base.join(format!("{}-{:08x}", slug.trim_matches('-'), id as u32)))
}

/// Unpack `zip_path` into a folder of its own in `base` and return that folder.
/// The same archive is unpacked only once. A folder that is there is complete:
/// it only gets its name when everything is in it.
pub fn unpack_zip(zip_path: &Path, base: &Path, limits: UnpackLimits) -> Result<PathBuf> {
    let dest = unpacked_folder(zip_path, base)?;
    if dest.is_dir() {
        return Ok(dest);
    }
    fs::create_dir_all(base).with_context(|| format!("Create {}", base.display()))?;
    let part = dest.with_extension("part");
    if part.exists() {
        fs::remove_dir_all(&part)?;
    }
    let done = unpack_zip_to(zip_path, &part, limits)
        .and_then(|()| fs::rename(&part, &dest).context("Could not finish unpacking"));
    if let Err(err) = done {
        let _ = fs::remove_dir_all(&part);
        return Err(err);
    }
    Ok(dest)
}

/// The mod's name from its archive: `Cool Mod-1234-1-0-1700000000.zip`, as Nexus
/// names downloads, is `Cool Mod`.
pub fn archive_name(zip_path: &Path) -> String {
    let stem = zip_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parts: Vec<&str> = stem.split('-').collect();
    let number = |part: &&str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    let name = match parts.iter().skip(1).position(number) {
        Some(at) if parts[at + 1].len() >= 2 && parts.len() > at + 2 => parts[..=at].join("-"),
        _ => stem.clone(),
    };
    let name = name.trim();
    if name.is_empty() {
        "mod".into()
    } else {
        name.into()
    }
}

/// Most bytes the list of files in an archive may take.
const MAX_DIRECTORY: u64 = 32 * 1024 * 1024;

/// The list of files at the end of an archive, and how many are in it.
fn read_directory(file: &mut File, limits: UnpackLimits) -> Result<(Vec<u8>, usize)> {
    let file_len = file.metadata()?.len();
    ensure!(file_len >= 22, "Archive is too small to be a valid zip");

    // Search tail (up to 64 KiB + 22 bytes) for End of Central Directory record.
    let search_len = file_len.min(65_557) as usize;
    file.seek(SeekFrom::Start(file_len - search_len as u64))?;
    let mut tail = vec![0u8; search_len];
    file.read_exact(&mut tail)?;

    let eocd_pos = (0..=tail.len() - 22)
        .rev()
        .find(|&i| read_u32(&tail, i) == EOCD_SIG)
        .context("Not a valid zip archive (missing central directory)")?;

    let entry_count = read_u16(&tail, eocd_pos + 10) as usize;
    let cd_size = read_u32(&tail, eocd_pos + 12) as u64;
    let cd_offset = read_u32(&tail, eocd_pos + 16) as u64;
    ensure!(
        entry_count != 0xFFFF && cd_size != 0xFFFF_FFFF && cd_offset != 0xFFFF_FFFF,
        "This kind of zip (ZIP64) can't be opened, unpack it first"
    );
    ensure!(
        entry_count <= limits.max_files,
        "Archive has too many files ({entry_count}, limit {})",
        limits.max_files
    );
    ensure!(
        cd_size <= MAX_DIRECTORY && cd_offset.saturating_add(cd_size) <= file_len,
        "Corrupt zip central directory"
    );

    file.seek(SeekFrom::Start(cd_offset))?;
    let mut cd = vec![0u8; cd_size as usize];
    file.read_exact(&mut cd)?;
    Ok((cd, entry_count))
}

/// Whether the files in an archive are laid out like a mod for `game`. Only
/// reads its list of files.
pub fn holds_mod(zip_path: &Path, game: LaunchGame) -> bool {
    let list = File::open(zip_path)
        .context("Open")
        .and_then(|mut file| read_directory(&mut file, UnpackLimits::default()));
    let Ok((cd, count)) = list else {
        return false;
    };
    let mut found = false;
    let mut at = 0;
    for _ in 0..count {
        if at + 46 > cd.len() {
            break;
        }
        let name_len = read_u16(&cd, at + 28) as usize;
        let rest = read_u16(&cd, at + 30) as usize + read_u16(&cd, at + 32) as usize;
        let Some(name) = cd.get(at + 46..at + 46 + name_len) else {
            break;
        };
        at += 46 + name_len + rest;
        let name = String::from_utf8_lossy(name)
            .replace('\\', "/")
            .to_ascii_lowercase();
        let parts: Vec<&str> = name.split('/').collect();
        let folders = &parts[..parts.len() - 1];
        if folders
            .iter()
            .any(|part| has_folder_of_other_games(game, part))
        {
            return false;
        }
        // Below the folder of the game's files, or a file that needs none.
        let start = folders.iter().position(|part| ASSET_DIRS.contains(part));
        let inside = parts[start.unwrap_or(folders.len())..].join("/");
        found |= is_game_asset_rel(&inside);
    }
    found
}

/// Unpack `zip_path` into `dest`, rejecting unsafe paths and oversized archives.
pub fn unpack_zip_to(zip_path: &Path, dest: &Path, limits: UnpackLimits) -> Result<()> {
    let mut file = File::open(zip_path).with_context(|| format!("Open {}", zip_path.display()))?;
    let file_len = file.metadata()?.len();
    let (cd, entry_count) = read_directory(&mut file, limits)?;

    fs::create_dir_all(dest).with_context(|| format!("Create {}", dest.display()))?;

    let mut cursor = 0usize;
    let mut total_written = 0u64;
    let mut files_written = 0usize;

    for _ in 0..entry_count {
        ensure!(cursor + 46 <= cd.len(), "Truncated zip central directory");
        ensure!(
            read_u32(&cd, cursor) == CD_SIG,
            "Invalid central directory entry"
        );

        let flags = read_u16(&cd, cursor + 8);
        let method = read_u16(&cd, cursor + 10);
        let crc = read_u32(&cd, cursor + 16);
        let comp_size = read_u32(&cd, cursor + 20) as u64;
        let uncomp_size = read_u32(&cd, cursor + 24) as u64;
        let name_len = read_u16(&cd, cursor + 28) as usize;
        let extra_len = read_u16(&cd, cursor + 30) as usize;
        let comment_len = read_u16(&cd, cursor + 32) as usize;
        let ext_attr = read_u32(&cd, cursor + 38);
        let lfh_offset = read_u32(&cd, cursor + 42) as u64;

        ensure!(
            cursor + 46 + name_len + extra_len + comment_len <= cd.len(),
            "Truncated zip entry metadata"
        );
        let raw_name = &cd[cursor + 46..cursor + 46 + name_len];
        let name = String::from_utf8_lossy(raw_name);
        cursor += 46 + name_len + extra_len + comment_len;

        ensure!(
            flags & 1 == 0,
            "Password-protected zip archives cannot be unpacked"
        );

        // Reject Unix symlinks (mode 0120000 in upper 16 bits of external attributes).
        let unix_mode = (ext_attr >> 16) & 0o170000;
        ensure!(
            unix_mode != 0o120000,
            "Archive contains a symbolic link ({name})"
        );

        let rel = sanitize_zip_path(&name)?;
        if name.ends_with('/') || name.ends_with('\\') {
            if !rel.as_os_str().is_empty() {
                fs::create_dir_all(dest.join(&rel))?;
            }
            continue;
        }
        ensure!(!rel.as_os_str().is_empty(), "Empty filename in archive");

        files_written += 1;
        ensure!(
            files_written <= limits.max_files,
            "Archive exceeds file limit ({})",
            limits.max_files
        );
        ensure!(
            total_written.saturating_add(uncomp_size) <= limits.max_total_bytes,
            "Archive exceeds size limit ({} MiB)",
            limits.max_total_bytes / (1024 * 1024)
        );

        // Read local file header to locate compressed payload.
        file.seek(SeekFrom::Start(lfh_offset))?;
        let mut lfh = [0u8; 30];
        file.read_exact(&mut lfh)?;
        ensure!(
            read_u32(&lfh, 0) == LFH_SIG,
            "Invalid zip local file header"
        );
        let lfh_name_len = read_u16(&lfh, 26) as u64;
        let lfh_extra_len = read_u16(&lfh, 28) as u64;
        let data_offset = lfh_offset
            .saturating_add(30)
            .saturating_add(lfh_name_len)
            .saturating_add(lfh_extra_len);
        ensure!(
            data_offset.saturating_add(comp_size) <= file_len,
            "Truncated zip entry data"
        );

        let out_path = dest.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        file.seek(SeekFrom::Start(data_offset))?;
        // One byte more than stated is enough to notice a wrong size.
        let expected = uncomp_size + 1;
        let mut out = Checked::new(File::create(&out_path)?);
        let written = match method {
            0 => {
                let mut reader = (&file).take(comp_size.min(expected));
                io::copy(&mut reader, &mut out)?
            }
            8 => {
                let limited_comp = (&file).take(comp_size);
                let mut decoder = DeflateDecoder::new(limited_comp).take(expected);
                io::copy(&mut decoder, &mut out)?
            }
            other => bail!(
                "This zip is packed in a way that can't be opened (method {other}), unpack it first"
            ),
        };
        ensure!(
            written == uncomp_size && out.crc.sum() == crc,
            "Damaged archive ({name})"
        );
        total_written += written;
    }

    Ok(())
}

/// Writes to a file and sums up what went through.
struct Checked {
    file: File,
    crc: flate2::Crc,
}

impl Checked {
    fn new(file: File) -> Self {
        Self {
            file,
            crc: flate2::Crc::new(),
        }
    }
}

impl io::Write for Checked {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.file.write(bytes)?;
        self.crc.update(&bytes[..written]);
        Ok(written)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Normalize a zip entry path and reject anything that could escape `dest`.
fn sanitize_zip_path(name: &str) -> Result<PathBuf> {
    let normalized = name.replace('\\', "/");
    ensure!(
        !normalized.starts_with('/') && !normalized.contains('\0'),
        "Unsafe absolute path in archive: {name}"
    );
    // A drive (`C:/foo`), or on Windows a hidden stream of a file (`foo:bar`).
    ensure!(!normalized.contains(':'), "Unsafe path in archive: {name}");
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!("Unsafe path leaving archive folder: {name}");
            }
        }
    }
    Ok(out)
}

fn read_u16(buf: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([buf[at], buf[at + 1]])
}

fn read_u32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::DeflateEncoder};
    use std::io::Write;

    /// Build a minimal valid ZIP file in memory for testing.
    fn make_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, data, deflate) in entries {
            let offset = out.len() as u32;
            let (method, payload): (u16, Vec<u8>) = if deflate {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(data).unwrap();
                (8, enc.finish().unwrap())
            } else {
                (0, data.to_vec())
            };
            // Local file header
            out.extend_from_slice(&LFH_SIG.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes()); // version
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // time/date
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (only read from the directory)
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // extra
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&payload);

            // Central directory entry
            cd.extend_from_slice(&CD_SIG.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&method.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            let mut crc = flate2::Crc::new();
            crc.update(data);
            cd.extend_from_slice(&crc.sum().to_le_bytes());
            cd.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&cd);
        // EOCD
        out.extend_from_slice(&EOCD_SIG.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn unpacks_stored_and_deflated_entries() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("cool.zip");
        let bytes = make_zip(&[
            ("CoolMod/parts/am_m_1100.partsbnd.dcx", b"hello parts", true),
            ("CoolMod/regulation.bin", b"reg-bytes", false),
        ]);
        fs::write(&zip, bytes).unwrap();
        let dest = tmp.path().join("out");
        unpack_zip_to(&zip, &dest, UnpackLimits::default()).unwrap();
        assert_eq!(
            fs::read(dest.join("CoolMod/parts/am_m_1100.partsbnd.dcx")).unwrap(),
            b"hello parts"
        );
        assert_eq!(
            fs::read(dest.join("CoolMod/regulation.bin")).unwrap(),
            b"reg-bytes"
        );
    }

    #[test]
    fn rejects_path_traversal_and_oversized_archives() {
        let tmp = tempfile::tempdir().unwrap();
        let bad = tmp.path().join("evil.zip");
        for name in [
            "../escape.txt",
            "a/../../escape.txt",
            "/escape.txt",
            "..\\escape.txt",
            "C:\\escape.txt",
            "C:escape.txt",
            "file.dcx:stream",
            "\\\\server\\share\\escape.txt",
        ] {
            fs::write(&bad, make_zip(&[(name, b"nope", false)])).unwrap();
            let base = tmp.path().join("in");
            assert!(
                unpack_zip(&bad, &base, UnpackLimits::default()).is_err(),
                "{name}"
            );
            assert!(!tmp.path().join("escape.txt").exists());
            assert_eq!(fs::read_dir(&base).unwrap().count(), 0, "{name}");
        }

        let big = tmp.path().join("big.zip");
        fs::write(&big, make_zip(&[("a.bin", &[0u8; 128], true)])).unwrap();
        let tiny_limit = UnpackLimits {
            max_files: 10,
            max_total_bytes: 64,
        };
        assert!(unpack_zip_to(&big, &tmp.path().join("out2"), tiny_limit).is_err());
    }

    #[test]
    fn unpacks_an_archive_once_and_notices_damage() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("Cool Mod-1234-1-0-1700000000.zip");
        let mut bytes = make_zip(&[("parts/a.partsbnd.dcx", b"some bytes", false)]);
        fs::write(&zip, &bytes).unwrap();
        let base = tmp.path().join("in");
        let first = unpack_zip(&zip, &base, UnpackLimits::default()).unwrap();
        assert!(first.join("parts/a.partsbnd.dcx").is_file());
        assert_eq!(
            unpack_zip(&zip, &base, UnpackLimits::default()).unwrap(),
            first
        );

        let at = bytes.windows(4).position(|w| w == b"some").unwrap();
        bytes[at] = b'S';
        let damaged = tmp.path().join("damaged.zip");
        fs::write(&damaged, &bytes).unwrap();
        let error = unpack_zip(&damaged, &base, UnpackLimits::default()).unwrap_err();
        assert!(error.to_string().contains("Damaged"), "{error}");
        assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
    }

    #[test]
    fn reads_the_mods_name_from_its_archive() {
        for (file, name) in [
            ("Cool Mod-1234-1-0-1700000000.zip", "Cool Mod"),
            ("half-life-pack.zip", "half-life-pack"),
            ("Mod v1.2.zip", "Mod v1.2"),
            ("boss-2.zip", "boss-2"),
        ] {
            assert_eq!(archive_name(Path::new(file)), name);
        }
    }
}
