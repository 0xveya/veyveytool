//! Elden Ring's effects that many enemies use, and their textures.
//!
//! The game keeps them in two binders of 416 MB unpacked, nearly all of it
//! mip levels that are never drawn and FXR files that are mostly zeros. So
//! they are repacked once into a file of a few MB: each effect compressed on
//! its own, each texture with only the level that is used. An enemy then
//! reads just its own effects from that file, and nothing stays in memory.
use crate::Source;
use crate::effects::{TEXTURE_SIDE, parse_fxr_id, parse_tpf_tex_id, unpacked};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use rayon::prelude::*;
use rustc_hash::{FxHashMap, FxHashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Mutex;
use veyveytool_formats::{bnd, budget::Budget, dcx, reader::Reader};

const BINDERS: [&str; 2] = [
    "/sfx/sfxbnd_commoneffects.ffxbnd.dcx",
    "/sfx/sfxbnd_commoneffects_dlc02.ffxbnd.dcx",
];

/// Changes whenever the file's layout or what is in it does.
const MAGIC: &[u8; 8] = b"VTFX0001";
/// Magic, key and number of entries.
const HEADER: usize = 8 + KEY + 4;
const KEY: usize = 16;
/// Kind, id, offset, packed size and size.
const ENTRY: usize = 5 * 4;
/// No effect or texture is close to this large.
const LARGEST: usize = 256 << 20;
/// Nor is everything in one binder.
const MOST: usize = 1 << 30;

const FXR: u32 = 0;
const TEXTURE: u32 = 1;

#[derive(Clone, Copy)]
struct Entry {
    at: u32,
    packed: u32,
    len: u32,
}

enum Data {
    File(Mutex<File>),
    /// Where there is no cache folder to write to.
    Memory(Vec<u8>),
}

pub(crate) struct CommonEffects {
    entries: FxHashMap<(u32, i32), Entry>,
    data: Data,
    notes: Vec<String>,
}

impl CommonEffects {
    /// Opens the repacked file in `folder`, making it first if there is none
    /// for `key` (see [`crate::catalog::cache_key`]).
    pub fn open(
        source: &dyn Source,
        key: Option<(String, String)>,
        folder: Option<std::path::PathBuf>,
    ) -> Self {
        let file = key.zip(folder).map(|((key, game), folder)| {
            // One file for each installation, replaced when the game changes.
            let name = format!("{:016x}.pack", fnv(game.as_bytes()));
            (key, folder.join(name))
        });
        if let Some((key, path)) = &file
            && let Ok(opened) = Self::from_file(path, key)
        {
            return opened;
        }
        let key = file.as_ref().map_or("", |(key, _)| key);
        let (pack, notes) = repack(source, key);
        if notes.is_empty()
            && let Some((key, path)) = &file
            && write(path, &pack).is_ok()
            && let Ok(opened) = Self::from_file(path, key)
        {
            return opened;
        }
        let entries = index(&pack, pack.len() as u64, key).unwrap_or_default();
        Self {
            entries,
            data: Data::Memory(pack),
            notes,
        }
    }

    fn from_file(path: &Path, key: &str) -> Result<Self> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        let mut head = vec![0; HEADER];
        file.read_exact(&mut head)?;
        let count = Reader::new(&head).u32_at(HEADER - 4)? as usize;
        ensure!((HEADER + count * ENTRY) as u64 <= len, "cut off");
        head.resize(HEADER + count * ENTRY, 0);
        file.read_exact(&mut head[HEADER..])?;
        Ok(Self {
            entries: index(&head, len, key)?,
            data: Data::File(Mutex::new(file)),
            notes: Vec::new(),
        })
    }

    /// What could not be read, for the diagnostics.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// The FXR file of effect `id`, if it is one of these.
    pub fn fxr(&self, id: i32) -> Option<Result<Vec<u8>>> {
        self.get(FXR, id)
    }

    /// The DDS of texture `id`, no larger than [`TEXTURE_SIDE`].
    pub fn texture(&self, id: i32) -> Option<Result<Vec<u8>>> {
        self.get(TEXTURE, id)
    }

    fn get(&self, kind: u32, id: i32) -> Option<Result<Vec<u8>>> {
        let entry = *self.entries.get(&(kind, id))?;
        Some(self.read(entry))
    }

    fn read(&self, entry: Entry) -> Result<Vec<u8>> {
        let len = entry.len as usize;
        ensure!(len <= LARGEST, "an effect of {len} bytes is too large");
        let mut out = Vec::with_capacity(len);
        let mut unpack = |packed: &[u8]| {
            DeflateDecoder::new(packed)
                .take(len as u64)
                .read_to_end(&mut out)
        };
        match &self.data {
            Data::Memory(data) => {
                let at = entry.at as usize;
                unpack(&data[at..at + entry.packed as usize])
            }
            Data::File(file) => {
                let mut packed = vec![0; entry.packed as usize];
                {
                    let mut file = file.lock().unwrap_or_else(|e| e.into_inner());
                    file.seek(SeekFrom::Start(entry.at.into()))?;
                    file.read_exact(&mut packed)?;
                }
                unpack(&packed)
            }
        }
        .context("unpack")?;
        ensure!(out.len() == len, "cut off");
        Ok(out)
    }
}

/// The entries of a pack that is `len` bytes long, of which `head` holds at
/// least the table.
fn index(head: &[u8], len: u64, key: &str) -> Result<FxHashMap<(u32, i32), Entry>> {
    let r = Reader::new(head);
    ensure!(r.slice(0, 8)? == MAGIC, "another version");
    ensure!(r.slice(8, KEY)? == padded(key), "of other game files");
    let count = r.table(HEADER, r.u32_at(HEADER - 4)? as usize, ENTRY)?;
    (0..count)
        .map(|i| {
            let at = HEADER + i * ENTRY;
            let entry = Entry {
                at: r.u32_at(at + 8)?,
                packed: r.u32_at(at + 12)?,
                len: r.u32_at(at + 16)?,
            };
            ensure!(
                u64::from(entry.at) + u64::from(entry.packed) <= len,
                "cut off"
            );
            Ok(((r.u32_at(at)?, r.i32_at(at + 4)?), entry))
        })
        .collect()
}

fn padded(key: &str) -> [u8; KEY] {
    let mut out = [0; KEY];
    let len = key.len().min(KEY);
    out[..len].copy_from_slice(&key.as_bytes()[..len]);
    out
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// One effect or texture: kind, id, size and the compressed bytes.
type Packed = (u32, i32, u32, Vec<u8>);

/// Everything enemies use from the game's binders, and what went wrong.
fn repack(source: &dyn Source, key: &str) -> (Vec<u8>, Vec<String>) {
    let mut notes = Vec::new();
    let mut seen = FxHashSet::default();
    let mut all: Vec<Packed> = Vec::new();
    // One after the other: unpacked they are 357 and 58 MB.
    for path in BINDERS {
        let Ok(raw) = source.read(path) else { continue };
        match repack_binder(&raw) {
            Ok(entries) => all.extend(
                entries
                    .into_iter()
                    .filter(|(kind, id, ..)| seen.insert((*kind, *id))),
            ),
            Err(e) => notes.push(format!("{path}: {e:#}")),
        }
    }

    (pack(&all, key), notes)
}

fn pack(all: &[Packed], key: &str) -> Vec<u8> {
    let table = HEADER + all.len() * ENTRY;
    let size = table + all.iter().map(|(.., data)| data.len()).sum::<usize>();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&padded(key));
    out.extend_from_slice(&(all.len() as u32).to_le_bytes());
    let mut at = table as u32;
    for (kind, id, len, data) in all {
        for field in [*kind, *id as u32, at, data.len() as u32, *len] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        at += data.len() as u32;
    }
    for (.., data) in all {
        out.extend_from_slice(data);
    }
    out
}

fn repack_binder(raw: &[u8]) -> Result<Vec<Packed>> {
    let binder = dcx::decompress(raw)?;
    // A damaged binder may refer to the same bytes over and over.
    let budget = Budget::new(MOST);
    let mut wanted = Vec::new();
    for entry in bnd::BinderView::parse(&binder)?.entries {
        let (kind, id) = match parse_fxr_id(entry.raw_name) {
            Some(id) => (FXR, id),
            None => match parse_tpf_tex_id(entry.raw_name) {
                Some(id) => (TEXTURE, id),
                None => continue,
            },
        };
        budget.take(entry.raw_data.len())?;
        wanted.push((kind, id, entry));
    }
    Ok(wanted
        .into_par_iter()
        .filter_map(|(kind, id, entry)| {
            veyveytool_arena::scratch_streaming(|arena| {
                let data = unpacked(&entry, arena).ok()?;
                if kind == FXR {
                    return packed(kind, id, &data);
                }
                let (_, dds) = veyveytool_textures::tpf_first(&data).ok()??;
                packed(
                    kind,
                    id,
                    &veyveytool_textures::only_level(&dds, TEXTURE_SIDE).ok()?,
                )
            })
        })
        .collect())
}

fn packed(kind: u32, id: i32, data: &[u8]) -> Option<Packed> {
    let mut out = DeflateEncoder::new(Vec::new(), Compression::fast());
    out.write_all(data).ok()?;
    let mut out = out.finish().ok()?;
    out.shrink_to_fit();
    Some((kind, id, data.len() as u32, out))
}

/// Writes a whole file or none.
fn write(path: &Path, data: &[u8]) -> Result<()> {
    let folder = path.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let part = path.with_extension(format!("{}.part", std::process::id()));
    let written = std::fs::write(&part, data).and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    Ok(written?)
}

#[cfg(test)]
mod tests {
    use super::{CommonEffects, Data, FXR, TEXTURE, index, pack, packed, write};
    use crate::Source;

    const KEY: &str = "00112233445566ff";

    fn sample() -> Vec<u8> {
        let entries = [
            packed(FXR, 5, &[7; 9000]).unwrap(),
            packed(TEXTURE, 5, b"texture").unwrap(),
            packed(FXR, -1, b"").unwrap(),
        ];
        pack(&entries, KEY)
    }

    fn check(effects: &CommonEffects) {
        assert_eq!(effects.fxr(5).unwrap().unwrap(), [7; 9000]);
        assert_eq!(effects.texture(5).unwrap().unwrap(), b"texture");
        assert_eq!(effects.fxr(-1).unwrap().unwrap(), b"");
        assert!(effects.fxr(6).is_none());
        assert!(effects.texture(-1).is_none());
    }

    #[test]
    fn reads_what_was_packed() {
        let data = sample();
        check(&CommonEffects {
            entries: index(&data, data.len() as u64, KEY).unwrap(),
            data: Data::Memory(data.clone()),
            notes: Vec::new(),
        });

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new/effects.pack");
        write(&path, &data).unwrap();
        check(&CommonEffects::from_file(&path, KEY).unwrap());
        assert!(CommonEffects::from_file(&path, "of another patch").is_err());
        for len in [0, 10, 40, data.len() - 1] {
            write(&path, &data[..len]).unwrap();
            assert!(CommonEffects::from_file(&path, KEY).is_err(), "{len} bytes");
        }
        assert_eq!(path.parent().unwrap().read_dir().unwrap().count(), 1);
    }

    struct Nothing;
    impl Source for Nothing {
        fn read(&self, path: &str) -> anyhow::Result<Vec<u8>> {
            match path.contains("dlc02") {
                true => Ok(b"damaged".to_vec()),
                false => anyhow::bail!("no such file"),
            }
        }
        fn list(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn exists(&self, _: &str) -> bool {
            false
        }
    }

    #[test]
    fn what_cannot_be_read_is_noted_and_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let key = (KEY.to_owned(), "game".to_owned());
        let effects = CommonEffects::open(&Nothing, Some(key), Some(dir.path().join("e")));
        assert_eq!(effects.notes().len(), 1);
        assert!(effects.fxr(5).is_none());
        assert!(!dir.path().join("e").exists());
    }
}
