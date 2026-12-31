//! BND3 (DeS/DS1/DS2) and BND4 (DS2+/DS3/SDT/ER) binders, plus zero-copy lazy
//! [`BinderView`] header scanning so callers can inspect/filter entries before
//! copying or decompressing payloads.
use crate::budget::Budget;
use crate::dcx;
use crate::reader::{
    Reader, decode_utf16be, decode_utf16le, shift_jis, utf16le_ends_with_ascii_ci,
    utf16le_file_name_eq_ascii_ci,
};
use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::ops::Range;
use veyveytool_arena::{Arena, ArenaVec};

#[path = "bnd_io.rs"]
mod io;
pub use io::{
    Binder, BinderEntryFull, BinderEntrySlice, BinderKind, BinderMeta, BinderSlice, read_full,
    read_slices, read_split_full, read_split_slices, write_full, write_split_full,
};

#[derive(Clone, Debug)]
pub struct BinderFile {
    pub id: i32,
    /// Full name as stored (often a Windows build path such as `N:\FRPG\...`).
    pub name: String,
    pub data: Vec<u8>,
}

impl BinderFile {
    /// The last path component of the stored name.
    #[inline]
    pub fn file_name(&self) -> &str {
        self.name.rsplit(['\\', '/']).next().unwrap_or(&self.name)
    }
}

/// Unparsed entry name borrowed directly from the binder buffer.
#[derive(Clone, Copy, Debug)]
pub enum RawName<'a> {
    Empty,
    Sjis(&'a [u8]),
    Utf16Le(&'a [u8]),
    Utf16Be(&'a [u8]),
}

impl<'a> RawName<'a> {
    /// Decodes the full name into a `String`.
    #[inline]
    pub fn decode(self) -> String {
        match self {
            Self::Empty => String::new(),
            Self::Sjis(b) => shift_jis(b),
            Self::Utf16Le(b) => decode_utf16le(b),
            Self::Utf16Be(b) => decode_utf16be(b),
        }
    }

    /// Zero-alloc case-insensitive ASCII suffix check (e.g., `b".flver"`, `b".tae"`, `b".param"`).
    #[inline]
    pub fn ends_with_ascii_ci(self, suffix: &[u8]) -> bool {
        match self {
            Self::Empty => suffix.is_empty(),
            Self::Sjis(b) => {
                b.len() >= suffix.len() && b[b.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
            }
            Self::Utf16Le(b) => utf16le_ends_with_ascii_ci(b, suffix),
            Self::Utf16Be(b) => {
                let need = suffix.len() * 2;
                b.len() >= need
                    && b[b.len() - need..]
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .zip(suffix)
                        .all(|(c, &s)| c[0] == 0 && c[1].eq_ignore_ascii_case(&s))
            }
        }
    }

    /// Zero-alloc case-insensitive ASCII check on the last path component (after `\` or `/`).
    #[inline]
    pub fn file_name_eq_ascii_ci(self, target: &[u8]) -> bool {
        match self {
            Self::Empty => target.is_empty(),
            Self::Sjis(b) => {
                let start = b
                    .iter()
                    .rposition(|&c| c == b'\\' || c == b'/')
                    .map_or(0, |i| i + 1);
                b[start..].eq_ignore_ascii_case(target)
            }
            Self::Utf16Le(b) => utf16le_file_name_eq_ascii_ci(b, target),
            Self::Utf16Be(b) => {
                let start = b
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|&(_, c)| c[0] == 0 && (c[1] == b'\\' || c[1] == b'/'))
                    .map_or(0, |(idx, _)| (idx + 1) * 2);
                let tail = &b[start..];
                tail.len() == target.len() * 2
                    && tail
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .zip(target)
                        .all(|(c, &t)| c[0] == 0 && c[1].eq_ignore_ascii_case(&t))
            }
        }
    }
}

/// Zero-copy view of one entry inside a binder. No bytes are copied or decompressed
/// until [`Self::data_cow`], [`Self::data_in`], or [`Self::data_vec`] is called.
#[derive(Clone, Copy, Debug)]
pub struct BinderEntry<'a> {
    pub id: i32,
    pub raw_name: RawName<'a>,
    pub raw_data: &'a [u8],
    pub flags: u8,
}

impl<'a> BinderEntry<'a> {
    #[inline]
    pub fn name(&self) -> String {
        self.raw_name.decode()
    }

    #[inline]
    pub fn ends_with_ascii_ci(&self, suffix: &[u8]) -> bool {
        self.raw_name.ends_with_ascii_ci(suffix)
    }

    #[inline]
    pub fn file_name_eq_ascii_ci(&self, target: &[u8]) -> bool {
        self.raw_name.file_name_eq_ascii_ci(target)
    }

    #[inline]
    pub fn is_compressed(&self) -> bool {
        self.flags & 1 != 0 || dcx::is_compressed(self.raw_data)
    }

    /// Returns the entry's bytes without copying if uncompressed, or decompressed into an owned `Vec<u8>`.
    #[inline]
    pub fn data_cow(&self) -> Result<Cow<'a, [u8]>> {
        if self.is_compressed() {
            Ok(Cow::Owned(dcx::decompress(self.raw_data)?))
        } else {
            Ok(Cow::Borrowed(self.raw_data))
        }
    }

    /// Returns an owned `Vec<u8>` of the entry's bytes (decompressing if needed).
    #[inline]
    pub fn data_vec(&self) -> Result<Vec<u8>> {
        if self.is_compressed() {
            dcx::decompress(self.raw_data)
        } else {
            Ok(self.raw_data.to_vec())
        }
    }

    /// Materializes this entry into an owned [`BinderFile`].
    #[inline]
    pub fn to_binder_file(&self) -> Result<BinderFile> {
        Ok(BinderFile {
            id: self.id,
            name: self.name(),
            data: self.data_vec()?,
        })
    }
}

trait EntrySink<'a> {
    fn reserve_entries(&mut self, cap: usize);
    /// `at` is where its data is in the binder.
    fn push_entry(&mut self, entry: BinderEntry<'a>, at: Range<usize>);
}

impl<'a> EntrySink<'a> for Vec<BinderEntry<'a>> {
    #[inline]
    fn reserve_entries(&mut self, cap: usize) {
        self.reserve(cap);
    }
    #[inline]
    fn push_entry(&mut self, entry: BinderEntry<'a>, _: Range<usize>) {
        self.push(entry);
    }
}

impl<'a> EntrySink<'a> for ArenaVec<'a, BinderEntry<'a>> {
    #[inline]
    fn reserve_entries(&mut self, cap: usize) {
        self.reserve(cap);
    }
    #[inline]
    fn push_entry(&mut self, entry: BinderEntry<'a>, _: Range<usize>) {
        self.push(entry);
    }
}

/// Keeps where the first wanted entry's data is, and nothing else.
struct First<F> {
    wanted: F,
    found: Option<Range<usize>>,
}

impl<'a, F: Fn(RawName<'a>) -> bool> EntrySink<'a> for First<F> {
    fn reserve_entries(&mut self, _: usize) {}
    fn push_entry(&mut self, entry: BinderEntry<'a>, at: Range<usize>) {
        if self.found.is_none() && (self.wanted)(entry.raw_name) {
            self.found = Some(at);
        }
    }
}

/// The files of a binder: in memory, or only how long they are together.
#[derive(Clone, Copy)]
enum Body<'a> {
    Bytes(&'a [u8]),
    Len(usize),
}

impl<'a> Body<'a> {
    /// A file's data and where that is.
    #[inline]
    fn slice(self, offset: u64, size: u64) -> Result<(&'a [u8], Range<usize>)> {
        let len = match self {
            Self::Bytes(bytes) => bytes.len(),
            Self::Len(len) => len,
        };
        let start = usize::try_from(offset)?;
        let end = start
            .checked_add(usize::try_from(size)?)
            .filter(|end| *end <= len)
            .with_context(|| format!("binder file at {offset:#x}+{size:#x} is out of bounds"))?;
        let bytes = match self {
            Self::Bytes(bytes) => &bytes[start..end],
            Self::Len(_) => &[],
        };
        Ok((bytes, start..end))
    }
}

/// Zero-copy index of a decompressed BND3/BND4/BHF3/BHF4 binder.
pub struct BinderView<'a> {
    pub entries: Vec<BinderEntry<'a>>,
}

impl<'a> BinderView<'a> {
    /// Parses a BND3/BND4 header table without copying or decompressing any file payloads.
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let mut entries = Vec::new();
        parse_view_into(data, Body::Bytes(data), &mut entries)?;
        Ok(Self { entries })
    }

    /// Parses a split BHF3/BHF4 header table referencing `body` without copying payloads.
    pub fn parse_split(header: &'a [u8], body: &'a [u8]) -> Result<Self> {
        let mut entries = Vec::new();
        parse_split_view_into(header, Body::Bytes(body), &mut entries)?;
        Ok(Self { entries })
    }

    /// Parses a BND3/BND4 header table into a scratch [`ArenaVec`] (zero global heap allocs!).
    pub fn parse_in(data: &'a [u8], arena: &'a Arena) -> Result<ArenaVec<'a, BinderEntry<'a>>> {
        let mut entries = ArenaVec::new_in(arena);
        parse_view_into(data, Body::Bytes(data), &mut entries)?;
        Ok(entries)
    }

    /// Parses a split BHF3/BHF4 header table into a scratch [`ArenaVec`].
    pub fn parse_split_in(
        header: &'a [u8],
        body: &'a [u8],
        arena: &'a Arena,
    ) -> Result<ArenaVec<'a, BinderEntry<'a>>> {
        let mut entries = ArenaVec::new_in(arena);
        parse_split_view_into(header, Body::Bytes(body), &mut entries)?;
        Ok(entries)
    }
}

/// What all names of a binder may take, since entries can share one.
const MAX_NAMES: usize = 64 << 20;

const BIG_ENDIAN: u8 = 0b0000_0001;
const IDS: u8 = 0b0000_0010;
const NAMES1: u8 = 0b0000_0100;
const NAMES2: u8 = 0b0000_1000;
const LONG_OFFSETS: u8 = 0b0001_0000;
const COMPRESSION: u8 = 0b0010_0000;

#[inline(always)]
fn reverse_bits(byte: u8) -> u8 {
    byte.reverse_bits()
}

#[inline(always)]
fn read_format(raw: u8, bit_big_endian: bool) -> u8 {
    let reverse = bit_big_endian || (raw & 1 != 0 && raw & 0b1000_0000 == 0);
    if reverse { raw } else { reverse_bits(raw) }
}

#[inline(always)]
fn read_file_flags(raw: u8, bit_big_endian: bool) -> u8 {
    if bit_big_endian {
        raw
    } else {
        reverse_bits(raw)
    }
}

/// Read every file of a binder (DCX-compressed or not).
pub fn read(data: &[u8]) -> Result<Vec<BinderFile>> {
    let decomp = dcx::decompress_cow(data)?;
    let view = BinderView::parse(&decomp)?;
    let mut files = Vec::with_capacity(view.entries.len());
    let budget = Budget::new(dcx::MAX_DECOMPRESSED);
    for e in view.entries {
        let file = e.to_binder_file()?;
        budget.take(file.name.len() + file.data.len())?;
        files.push(file);
    }
    Ok(files)
}

/// Read a split binder: a BHF3/BHF4 header (e.g. a `.chrtpfbhd` inside a DS1
/// chrbnd) whose files live in a separate BDT (`.chrtpfbdt`).
pub fn read_split(header: &[u8], body: &[u8]) -> Result<Vec<BinderFile>> {
    let header = dcx::decompress_cow(header)?;
    let view = BinderView::parse_split(&header, body)?;
    let mut files = Vec::with_capacity(view.entries.len());
    let budget = Budget::new(dcx::MAX_DECOMPRESSED);
    for e in view.entries {
        let file = e.to_binder_file()?;
        budget.take(file.name.len() + file.data.len())?;
        files.push(file);
    }
    Ok(files)
}

/// Run `f` with a zero-copy [`BinderEntry`] slice over a (possibly DCX-compressed) binder,
/// decompressing the outer container directly into a streaming scratch [`Arena`] so transient
/// binders incur zero global heap allocations.
pub fn with_entries<R>(data: &[u8], f: impl FnOnce(&[BinderEntry<'_>]) -> Result<R>) -> Result<R> {
    veyveytool_arena::scratch_streaming(|arena| {
        let decomp = dcx::decompress_in(data, arena)?;
        let entries = BinderView::parse_in(&decomp, arena)?;
        f(&entries)
    })
}

/// Runs `f` with the first file whose name is `wanted`, unpacked, if there is
/// one. Of a compressed binder only the parts up to there are unpacked. A file
/// that isn't a binder counts as the wanted one.
pub fn with_first<R>(
    data: &[u8],
    wanted: impl Fn(RawName<'_>) -> bool,
    f: impl FnOnce(&[u8]) -> R,
) -> Result<Option<R>> {
    veyveytool_arena::scratch_streaming(|arena| {
        if let Some(file) = first_in_part(data, &wanted, arena) {
            return Ok(Some(f(&dcx::decompress_in(file, arena)?)));
        }
        let binder = dcx::decompress_in(data, arena)?;
        if !is_binder(&binder) {
            return Ok(Some(f(&binder)));
        }
        let entries = BinderView::parse_in(&binder, arena)?;
        let Some(entry) = entries.iter().find(|e| wanted(e.raw_name)) else {
            return Ok(None);
        };
        Ok(Some(f(&dcx::decompress_in(entry.raw_data, arena)?)))
    })
}

fn is_binder(data: &[u8]) -> bool {
    data.starts_with(b"BND3") || data.starts_with(b"BND4")
}

/// `None` if that needs the whole binder.
fn first_in_part<'a>(
    data: &'a [u8],
    wanted: impl Fn(RawName<'_>) -> bool,
    arena: &'a Arena,
) -> Option<&'a [u8]> {
    /// More than enough for the header of nearly every binder.
    const HEADER: usize = 64 << 10;
    let mut part = dcx::Part::new(data, arena)?;
    let len = part.len();
    let header = part.read(0..len.min(HEADER)).ok()?;
    if !is_binder(header) {
        return part.into_slice(0..len).ok();
    }
    let mut first = First {
        wanted,
        found: None,
    };
    parse_view_into(header, Body::Len(len), &mut first).ok()?;
    let at = first.found?;
    part.into_slice(at).ok()
}

/// Same as [`with_entries`] for a split BHF3/BHF4 + BDT binder.
pub fn with_split_entries<R>(
    header: &[u8],
    body: &[u8],
    f: impl FnOnce(&[BinderEntry<'_>]) -> Result<R>,
) -> Result<R> {
    veyveytool_arena::scratch_streaming(|arena| {
        let decomp = dcx::decompress_in(header, arena)?;
        let entries = BinderView::parse_split_in(&decomp, body, arena)?;
        f(&entries)
    })
}

fn parse_view_into<'a>(data: &'a [u8], body: Body<'a>, out: &mut impl EntrySink<'a>) -> Result<()> {
    if data.starts_with(b"BND3") {
        parse_bnd3_into(data, body, b"BND3", out)
    } else if data.starts_with(b"BND4") {
        parse_bnd4_into(data, body, b"BND4", out)
    } else {
        bail!(
            "not a binder (magic {:?})",
            String::from_utf8_lossy(&data[..4.min(data.len())])
        )
    }
}

fn parse_split_view_into<'a>(
    header: &'a [u8],
    body: Body<'a>,
    out: &mut impl EntrySink<'a>,
) -> Result<()> {
    if header.starts_with(b"BHF4") {
        parse_bnd4_into(header, body, b"BHF4", out)
    } else {
        ensure!(header.starts_with(b"BHF3"), "not a BHF3/BHF4 header");
        parse_bnd3_into(header, body, b"BHF3", out)
    }
}

fn parse_bnd3_into<'a>(
    data: &'a [u8],
    body: Body<'a>,
    magic: &[u8],
    out: &mut impl EntrySink<'a>,
) -> Result<()> {
    let mut r = Reader::new(data);
    r.magic(magic)?;
    r.skip(8)?; // version
    let bit_big_endian = r.u8_at(0xE)? != 0;
    let format = read_format(r.u8()?, bit_big_endian);
    let big_endian = r.u8()? != 0;
    r.skip(2)?;
    r.big_endian = big_endian || format & BIG_ENDIAN != 0;
    let count = r.i32()?;
    ensure!(
        (0..1_000_000).contains(&count),
        "bad BND3 file count {count}"
    );
    r.skip(12)?; // headers end, unk18, zero
    let cap = (count as usize).min(r.len().saturating_sub(r.pos()) / 16);
    out.reserve_entries(cap);
    let names = Budget::new(MAX_NAMES);
    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let has_comp = format & COMPRESSION != 0;
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3)?;
        let compressed_size = r.i32()? as u64;
        let offset = if has_long {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if has_ids { r.i32()? } else { -1 };
        let raw_name = if has_names {
            let at = r.u32()? as usize;
            let bytes = r.cstr_bytes_at(at)?;
            names.take(bytes.len())?;
            RawName::Sjis(bytes)
        } else {
            RawName::Empty
        };
        if has_comp {
            r.i32()?;
        }
        let (raw_data, at) = body.slice(offset, compressed_size)?;
        let entry = BinderEntry {
            id,
            raw_name,
            raw_data,
            flags,
        };
        out.push_entry(entry, at);
    }
    Ok(())
}

fn parse_bnd4_into<'a>(
    data: &'a [u8],
    body: Body<'a>,
    magic: &[u8],
    out: &mut impl EntrySink<'a>,
) -> Result<()> {
    let mut r = Reader::new(data);
    r.magic(magic)?;
    r.skip(5)?;
    let big_endian = r.u8()? != 0;
    let bit_big_endian = r.u8()? == 0;
    r.skip(1)?;
    r.big_endian = big_endian;
    let count = r.i32()?;
    ensure!(
        (0..1_000_000).contains(&count),
        "bad BND4 file count {count}"
    );
    r.skip(8 + 8)?; // header size, version
    let _file_header_size = r.i64()?;
    r.skip(8)?;
    let unicode = r.u8()? != 0;
    let format = read_format(r.u8()?, bit_big_endian);
    r.skip(2 + 4 + 8)?;
    let cap = (count as usize).min(r.len().saturating_sub(r.pos()) / 20);
    out.reserve_entries(cap);
    let has_comp = format & COMPRESSION != 0;
    let names = Budget::new(MAX_NAMES);
    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let extra_hash = format == NAMES1;
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3 + 4)?;
        let compressed_size = r.u64()?;
        if has_comp {
            r.u64()?;
        }
        let offset = if has_long {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if has_ids { r.i32()? } else { -1 };
        let raw_name = if has_names {
            let at = r.u32()? as usize;
            let bytes = if unicode {
                r.utf16_bytes_at(at)?
            } else {
                r.cstr_bytes_at(at)?
            };
            names.take(bytes.len())?;
            match (unicode, big_endian) {
                (false, _) => RawName::Sjis(bytes),
                (true, true) => RawName::Utf16Be(bytes),
                (true, false) => RawName::Utf16Le(bytes),
            }
        } else {
            RawName::Empty
        };
        if extra_hash {
            r.skip(8)?;
        }
        let (raw_data, at) = body.slice(offset, compressed_size)?;
        let entry = BinderEntry {
            id,
            raw_name,
            raw_data,
            flags,
        };
        out.push_entry(entry, at);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Empty files that all have the same name.
    fn same_names(count: usize, length: usize) -> Vec<u8> {
        let name = 0x20 + count * 16;
        let mut data = vec![0; 0x20];
        data[..4].copy_from_slice(b"BND3");
        data[0x0C] = NAMES1;
        data[0x0E] = 1;
        data[0x10..0x14].copy_from_slice(&(count as u32).to_le_bytes());
        for _ in 0..count {
            for field in [0, 0, name as u32, name as u32] {
                data.extend(field.to_le_bytes());
            }
        }
        data.resize(name + length, b'a');
        data.push(0);
        data
    }

    /// A binder with these files.
    fn binder(files: &[(&str, &[u8])]) -> Vec<u8> {
        let names: usize = files.iter().map(|(name, _)| name.len() + 1).sum();
        let mut name_at = 0x20 + files.len() * 16;
        let mut at = name_at + names;
        let mut data = same_names(0, 0)[..0x20].to_vec();
        data[0x10..0x14].copy_from_slice(&(files.len() as u32).to_le_bytes());
        for (name, file) in files {
            for field in [0, file.len(), at, name_at] {
                data.extend((field as u32).to_le_bytes());
            }
            name_at += name.len() + 1;
            at += file.len();
        }
        for (name, _) in files {
            data.extend(name.as_bytes());
            data.push(0);
        }
        data.extend(files.iter().flat_map(|(_, file)| *file));
        data
    }

    #[test]
    fn the_first_wanted_file_needs_only_part_of_the_binder() {
        let bytes = |count: u32| -> Vec<u8> {
            (0..count)
                .map(|i| (i.wrapping_mul(0x9E37_79B9) >> 24) as u8)
                .collect()
        };
        let (model, other) = (bytes(100_000), bytes(300_000));
        let inner = dcx::compress_dflt(b"packed twice");
        let files = binder(&[
            ("a.tpf", &other),
            ("b.flver", &model),
            ("c.flver", b"not the first"),
            ("d.flver.dcx", &inner),
        ]);
        let model_of = |data: &[u8], end: &[u8]| {
            with_first(data, |name| name.ends_with_ascii_ci(end), <[u8]>::to_vec).unwrap()
        };
        let packed = dcx::compress_dflt(&files);
        for data in [&files, &packed] {
            assert_eq!(model_of(data, b".FLVER").unwrap(), model);
            assert_eq!(model_of(data, b".flver.dcx").unwrap(), b"packed twice");
            assert!(model_of(data, b".hkx").is_none());
        }
        // Nothing past the file is read, so damage there doesn't matter.
        let mut damaged = packed.clone();
        let end = damaged.len() - 40;
        damaged[end..].fill(0xFF);
        assert!(read(&damaged).is_err());
        assert_eq!(model_of(&damaged, b"b.flver").unwrap(), model);
        // A file on its own.
        assert_eq!(
            model_of(&dcx::compress_dflt(&model), b".flver").unwrap(),
            model
        );
        assert_eq!(model_of(&model, b".flver").unwrap(), model);
    }

    #[test]
    fn files_with_the_same_name_do_not_multiply_it() {
        let files = read(&same_names(3, 1000)).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[2].name.len(), 1000);
        assert!(read(&same_names(20_000, 100_000)).is_err());
    }
}
