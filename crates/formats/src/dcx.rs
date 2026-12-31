//! DCX/DCP compressed containers. Deflate is decoded with `flate2` (`zlib-rs`
//! SIMD backend with reusable decoder state), Zstandard with `ruzstd`, and
//! Oodle Kraken (KRAK, Sekiro/Elden Ring) with `veyveytool-kraken` when the
//! `oodle` feature is on.
use crate::reader::Reader;
use anyhow::{Context, Result, bail, ensure};
use std::borrow::Cow;
use std::cell::RefCell;
#[cfg(feature = "zstd")]
use std::io::Read;
use std::mem::MaybeUninit;
use std::ops::{Deref, DerefMut, Range};
use veyveytool_arena::{Arena, ArenaVec};
#[cfg(feature = "oodle")]
use veyveytool_kraken::{BLOCK, Block, Kraken};

/// Byte slice that is either borrowed from the input or backed by a scratch [`Arena`].
pub enum MaybeArena<'a> {
    Borrowed(&'a [u8]),
    Arena(ArenaVec<'a, u8>),
}

impl Deref for MaybeArena<'_> {
    type Target = [u8];
    #[inline(always)]
    fn deref(&self) -> &[u8] {
        match self {
            Self::Borrowed(s) => s,
            Self::Arena(v) => v.as_slice(),
        }
    }
}

impl AsRef<[u8]> for MaybeArena<'_> {
    #[inline(always)]
    fn as_ref(&self) -> &[u8] {
        self
    }
}

/// Known DCX compression algorithms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DcxKind {
    Dflt,
    Krak,
    Zstd,
    Edge,
}

impl DcxKind {
    pub fn as_tag(self) -> &'static [u8; 4] {
        match self {
            Self::Dflt => b"DFLT",
            Self::Krak => b"KRAK",
            Self::Zstd => b"ZSTD",
            Self::Edge => b"EDGE",
        }
    }

    pub fn from_tag(tag: &[u8; 4]) -> Option<Self> {
        match tag {
            b"DFLT" => Some(Self::Dflt),
            b"KRAK" => Some(Self::Krak),
            b"ZSTD" => Some(Self::Zstd),
            b"EDGE" => Some(Self::Edge),
            _ => None,
        }
    }
}

/// Exact DCX header metadata preserved so files can be recompressed with
/// their original variant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DcxHeader {
    pub kind: DcxKind,
    pub unk04: u32,
    pub unk10: u32,
    pub unk14: u32,
    pub dcp_params: [u8; 20],
    pub is_dcp: bool,
}

impl DcxHeader {
    /// `DCX_DFLT_10000_24_9` (DS1 / DSR / DS2).
    pub fn dflt_ds1() -> Self {
        let mut dcp_params = [0u8; 20];
        dcp_params[0] = 9;
        dcp_params[16..20].copy_from_slice(&0x0001_0100u32.to_be_bytes());
        Self {
            kind: DcxKind::Dflt,
            unk04: 0x10000,
            unk10: 0x24,
            unk14: 0x2C,
            dcp_params,
            is_dcp: false,
        }
    }

    /// `DCX_DFLT_10000_44_9` (DS3 / Sekiro).
    pub fn dflt_ds3() -> Self {
        Self {
            unk10: 0x44,
            ..Self::dflt_ds1()
        }
    }

    /// `DCX_KRAK` (Sekiro / Elden Ring Oodle Kraken).
    pub fn krak(level: u8) -> Self {
        let mut dcp_params = [0u8; 20];
        dcp_params[0] = level;
        dcp_params[16..20].copy_from_slice(&0x0001_0100u32.to_be_bytes());
        Self {
            kind: DcxKind::Krak,
            unk04: 0x11000,
            unk10: 0x44,
            unk14: 0x4C,
            dcp_params,
            is_dcp: false,
        }
    }

    /// `DCX_ZSTD` (Elden Ring DLC / Nightreign / AC6).
    pub fn zstd(level: u8) -> Self {
        let mut dcp_params = [0u8; 20];
        dcp_params[0] = level;
        dcp_params[16..20].copy_from_slice(&0x0101_0000u32.to_be_bytes());
        Self {
            kind: DcxKind::Zstd,
            unk04: 0x11000,
            unk10: 0x44,
            unk14: 0x4C,
            dcp_params,
            is_dcp: false,
        }
    }

    /// Compression level byte from the DCP parameter block (0 if unset).
    pub fn level(&self) -> u8 {
        self.dcp_params[0]
    }

    /// Canonical Yabber/WitchyBND-compatible preset name for this header.
    pub fn preset_name(&self) -> String {
        if self.is_dcp {
            return format!("DCP_{}", String::from_utf8_lossy(self.kind.as_tag()));
        }
        match self.kind {
            DcxKind::Dflt => {
                let extra = u32::from_be_bytes([
                    self.dcp_params[8],
                    self.dcp_params[9],
                    self.dcp_params[10],
                    self.dcp_params[11],
                ]);
                if self.unk04 == 0x11000 && self.unk10 == 0x44 && extra == 0x000F_0000 {
                    format!("DCX_DFLT_11000_44_{}_15", self.level())
                } else {
                    format!(
                        "DCX_DFLT_{:X}_{:X}_{}",
                        self.unk04,
                        self.unk10,
                        self.level()
                    )
                }
            }
            DcxKind::Krak => {
                if self.level() == 9 {
                    "DCX_KRAK_MAX".to_owned()
                } else {
                    "DCX_KRAK".to_owned()
                }
            }
            DcxKind::Zstd => "DCX_ZSTD".to_owned(),
            DcxKind::Edge => "DCX_EDGE".to_owned(),
        }
    }

    /// Parse a Yabber / WitchyBND compression name into a [`DcxHeader`].
    /// Returns `Ok(None)` for `"None"`.
    pub fn from_name(name: &str) -> Result<Option<Self>> {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return Ok(None);
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper == "DCP_DFLT" {
            let mut h = Self::dflt_ds1();
            h.is_dcp = true;
            return Ok(Some(h));
        }
        if upper.contains("KRAK") {
            let level = if upper.contains("MAX") { 9 } else { 6 };
            return Ok(Some(Self::krak(level)));
        }
        if upper.contains("ZSTD") {
            return Ok(Some(Self::zstd(21)));
        }
        if upper.contains("EDGE") {
            return Ok(Some(Self {
                kind: DcxKind::Edge,
                ..Self::dflt_ds1()
            }));
        }
        if upper == "DARKSOULS1"
            || upper == "DARKSOULS2"
            || upper == "DEMONSSOULS"
            || upper == "DCX_DFLT_10000_24_9"
        {
            return Ok(Some(Self::dflt_ds1()));
        }
        if upper == "DARKSOULS3"
            || upper == "BLOODBORNE"
            || upper == "SEKIRODFLT"
            || upper == "DCX_DFLT_10000_44_9"
        {
            return Ok(Some(Self::dflt_ds3()));
        }
        if upper == "SEKIRO" || upper == "ELDENRING" {
            return Ok(Some(Self::krak(6)));
        }
        if let Some(rest) = upper.strip_prefix("DCX_DFLT_") {
            let parts: Vec<&str> = rest.split('_').collect();
            if parts.len() >= 3
                && let (Ok(unk04), Ok(unk10), Ok(level)) = (
                    u32::from_str_radix(parts[0], 16),
                    u32::from_str_radix(parts[1], 16),
                    parts[2].parse::<u8>(),
                )
            {
                let mut h = Self::dflt_ds1();
                h.unk04 = unk04;
                h.unk10 = unk10;
                h.unk14 = if unk04 >= 0x11000 { 0x4C } else { 0x2C };
                h.dcp_params[0] = level;
                if parts.get(3).and_then(|s| s.parse::<u32>().ok()) == Some(15) {
                    h.dcp_params[8..12].copy_from_slice(&0x000F_0000u32.to_be_bytes());
                }
                return Ok(Some(h));
            }
        }
        if upper.contains("DFLT") {
            return Ok(Some(Self::dflt_ds3()));
        }
        bail!("unknown DCX compression preset {name:?}")
    }
}

/// Inspect the DCX/DCP header of `data`, or `Ok(None)` if uncompressed.
pub fn inspect(data: &[u8]) -> Result<Option<DcxHeader>> {
    if !is_compressed(data) {
        return Ok(None);
    }
    let tag = kind_bytes(data).context("truncated DCX header")?;
    let kind = DcxKind::from_tag(&tag)
        .with_context(|| format!("unknown DCX kind {:?}", String::from_utf8_lossy(&tag)))?;
    if data.starts_with(b"DCP\0") {
        let mut dcp_params = [0u8; 20];
        if let Some(slice) = data.get(12..32) {
            dcp_params.copy_from_slice(slice);
        }
        return Ok(Some(DcxHeader {
            kind,
            unk04: 0x10000,
            unk10: 0x24,
            unk14: 0x2C,
            dcp_params,
            is_dcp: true,
        }));
    }
    let r = Reader::big(data);
    let unk04 = r.u32_at(0x04)?;
    let unk10 = r.u32_at(0x10)?;
    let unk14 = r.u32_at(0x14)?;
    let mut dcp_params = [0u8; 20];
    let dcp = find_chunk(data, b"DCP\0", &[0x24]).context("DCX without a DCP chunk")?;
    if let Some(slice) = data.get(dcp + 12..dcp + 32) {
        dcp_params.copy_from_slice(slice);
    }
    Ok(Some(DcxHeader {
        kind,
        unk04,
        unk10,
        unk14,
        dcp_params,
        is_dcp: false,
    }))
}

/// Whether `data` starts with a DCX or DCP header.
#[inline(always)]
pub fn is_compressed(data: &[u8]) -> bool {
    data.len() >= 4 && (&data[..4] == b"DCX\0" || &data[..4] == b"DCP\0")
}

#[inline]
fn kind_bytes(data: &[u8]) -> Option<[u8; 4]> {
    let at = if data.starts_with(b"DCX\0") {
        0x28
    } else if data.starts_with(b"DCP\0") {
        4
    } else {
        return None;
    };
    data.get(at..at + 4)?.try_into().ok()
}

/// The compression name ("DFLT", "KRAK", ...), if `data` is a DCX/DCP file.
pub fn kind(data: &[u8]) -> Option<String> {
    kind_bytes(data).map(|k| String::from_utf8_lossy(&k).into_owned())
}

/// Largest decompressed DCX accepted (the biggest real game files are a few hundred MiB).
pub const MAX_DECOMPRESSED: usize = 2 << 30;

/// Capacity to reserve before decoding: the declared size, but never more than a
/// generous compression ratio allows, so a lying header cannot force a huge allocation.
#[inline]
fn reserve(payload: &[u8], expected: usize) -> usize {
    expected.min(payload.len().saturating_mul(64).max(1 << 16))
}

struct Header<'a> {
    kind: [u8; 4],
    payload: &'a [u8],
    uncompressed: usize,
}

fn parse_header(data: &[u8]) -> Result<Header<'_>> {
    let reader = Reader::big(data);
    let kind = kind_bytes(data).unwrap_or([0; 4]);
    // Every variant stores its sizes in a DCS chunk and its payload after a
    // DCA chunk whose length field counts the chunk header itself.
    let dcs = find_chunk(data, b"DCS\0", &[0x14]).context("DCX without a DCS chunk")?;
    let uncompressed = reader.u32_at(dcs + 4)? as usize;
    let compressed = reader.u32_at(dcs + 8)? as usize;
    let dca =
        find_chunk(data, b"DCA\0", &[0x44, 0x40, 0x3C, 0x2C]).context("DCX without a DCA chunk")?;
    let start = dca + reader.u32_at(dca + 4)? as usize;
    let end = start.saturating_add(compressed).min(data.len());
    let payload = &data[start.min(data.len())..end];
    ensure!(
        uncompressed <= MAX_DECOMPRESSED,
        "DCX declares {uncompressed} uncompressed bytes (limit {MAX_DECOMPRESSED})"
    );
    Ok(Header {
        kind,
        payload,
        uncompressed,
    })
}

/// Decompress a DCX/DCP file; other data is returned unchanged.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    if !is_compressed(data) {
        return Ok(data.to_vec());
    }
    let mut out = Vec::new();
    decompress_into(data, &mut out)?;
    Ok(out)
}

/// Decompress a DCX/DCP file, borrowing `data` without copying when it is not compressed.
#[inline]
pub fn decompress_cow(data: &[u8]) -> Result<Cow<'_, [u8]>> {
    if !is_compressed(data) {
        return Ok(Cow::Borrowed(data));
    }
    Ok(Cow::Owned(decompress(data)?))
}

/// Decompress a DCX/DCP file into an existing `Vec<u8>` (reusing its allocation).
pub fn decompress_into(data: &[u8], out: &mut Vec<u8>) -> Result<()> {
    out.clear();
    if !is_compressed(data) {
        out.extend_from_slice(data);
        return Ok(());
    }
    unpack(data, out)
}

/// Decompress a DCX/DCP file directly into a scratch [`Arena`] (or borrow `data` zero-copy
/// when uncompressed), avoiding global heap allocations for transient containers.
pub fn decompress_in<'a>(data: &'a [u8], arena: &'a Arena) -> Result<MaybeArena<'a>> {
    if !is_compressed(data) {
        return Ok(MaybeArena::Borrowed(data));
    }
    let mut out = ArenaVec::new_in(arena);
    unpack(data, &mut out)?;
    Ok(MaybeArena::Arena(out))
}

/// A compressed file of which only what is asked for is unpacked.
pub(crate) struct Part<'a> {
    out: &'a mut [MaybeUninit<u8>],
    from: From<'a>,
}

enum From<'a> {
    /// Unpacked in order: how much of the output was written.
    Inflate {
        rest: &'a [u8],
        state: Box<flate2::Decompress>,
        written: usize,
    },
    /// Any block at any time: the ones that weren't unpacked yet.
    #[cfg(feature = "oodle")]
    Blocks(Vec<Option<Block<'a>>>),
}

impl<'a> Part<'a> {
    /// `None` if the file can only be unpacked as a whole.
    pub(crate) fn new(data: &'a [u8], arena: &'a Arena) -> Option<Self> {
        let header = parse_header(data).ok()?;
        let (payload, len) = (header.payload, header.uncompressed);
        // It would have to grow, because the declared size may be a lie.
        if reserve(payload, len) < len {
            return None;
        }
        let from = match &header.kind {
            b"DFLT" => From::Inflate {
                rest: payload,
                state: Box::new(flate2::Decompress::new(payload.first() == Some(&0x78))),
                written: 0,
            },
            #[cfg(feature = "oodle")]
            b"KRAK" => {
                let blocks = blocks(payload, len).ok()?;
                if !are_independent(&blocks) {
                    return None;
                }
                From::Blocks(blocks.into_iter().map(Some).collect())
            }
            _ => return None,
        };
        let out = arena.alloc_slice_uninit(len);
        Some(Self { out, from })
    }

    /// The size of the whole file.
    pub(crate) fn len(&self) -> usize {
        self.out.len()
    }

    /// Unpacks at least this range and gives it.
    pub(crate) fn read(&mut self, range: Range<usize>) -> Result<&[u8]> {
        ensure!(
            range.start <= range.end && range.end <= self.out.len(),
            "{range:?} of {} bytes",
            self.out.len()
        );
        match &mut self.from {
            From::Inflate {
                rest,
                state,
                written,
            } => {
                while *written < range.end {
                    let (read_before, written_before) = (state.total_in(), state.total_out());
                    state
                        .decompress_uninit(
                            rest,
                            &mut self.out[*written..range.end],
                            flate2::FlushDecompress::None,
                        )
                        .context("inflate DCX payload")?;
                    let read = (state.total_in() - read_before) as usize;
                    let wrote = (state.total_out() - written_before) as usize;
                    ensure!(read + wrote > 0, "DCX payload ends too soon");
                    *rest = &rest[read..];
                    *written += wrote;
                }
            }
            #[cfg(feature = "oodle")]
            From::Blocks(blocks) if !range.is_empty() => {
                use rayon::prelude::*;
                let wanted = range.start / BLOCK..range.end.div_ceil(BLOCK);
                let end = (wanted.end * BLOCK).min(self.out.len());
                self.out[wanted.start * BLOCK..end]
                    .par_chunks_mut(BLOCK)
                    .zip(&mut blocks[wanted])
                    .try_for_each(|(out, block)| {
                        if let Some(packed) = *block {
                            kraken_block(packed, out)?;
                            *block = None;
                        }
                        anyhow::Ok(())
                    })?;
            }
            #[cfg(feature = "oodle")]
            From::Blocks(_) => {}
        }
        // SAFETY: all of the range was written, now or before.
        Ok(unsafe { &*(std::ptr::from_ref(&self.out[range]) as *const [u8]) })
    }

    /// Like [`read`](Self::read), for as long as the arena lasts.
    pub(crate) fn into_slice(mut self, range: Range<usize>) -> Result<&'a [u8]> {
        self.read(range.clone())?;
        // SAFETY: `read` wrote all of it.
        Ok(unsafe { &*(std::ptr::from_ref(&self.out[range]) as *const [u8]) })
    }
}

/// The bytes a file is unpacked to, on the heap or in an arena.
trait Output: DerefMut<Target = [u8]> {
    fn reserve(&mut self, more: usize);
    #[cfg(any(feature = "oodle", feature = "zstd"))]
    fn resize(&mut self, len: usize);
    #[cfg(feature = "zstd")]
    fn truncate(&mut self, len: usize);
    fn spare(&mut self) -> &mut [MaybeUninit<u8>];
    /// # Safety
    /// The first `written` bytes of [`spare`](Self::spare) must be initialized.
    unsafe fn advance(&mut self, written: usize);
}

macro_rules! impl_output {
    ($($t:ty),*) => {$(
        impl Output for $t {
            fn reserve(&mut self, more: usize) {
                self.reserve(more);
            }
            #[cfg(any(feature = "oodle", feature = "zstd"))]
            fn resize(&mut self, len: usize) {
                self.resize(len, 0);
            }
            #[cfg(feature = "zstd")]
            fn truncate(&mut self, len: usize) {
                self.truncate(len);
            }
            fn spare(&mut self) -> &mut [MaybeUninit<u8>] {
                self.spare_capacity_mut()
            }
            unsafe fn advance(&mut self, written: usize) {
                // SAFETY: the caller initialized these bytes of the capacity.
                unsafe { self.set_len(self.len() + written) };
            }
        }
    )*};
}

impl_output!(Vec<u8>, ArenaVec<'_, u8>);

fn unpack(data: &[u8], out: &mut impl Output) -> Result<()> {
    let hdr = parse_header(data)?;
    let expected = hdr.uncompressed;
    match &hdr.kind {
        b"DFLT" => inflate(hdr.payload, expected, out),
        b"EDGE" => bail!("DCX EDGE (PS3) compression is not supported"),
        b"KRAK" => kraken(hdr.payload, expected, out),
        b"ZSTD" => zstd(hdr.payload, expected, out),
        other => bail!(
            "unknown DCX compression {:?}",
            String::from_utf8_lossy(other)
        ),
    }?;
    ensure!(
        out.len() == expected,
        "DCX payload holds {} of its declared {expected} bytes",
        out.len()
    );
    Ok(())
}

thread_local! {
    static INFLATER: RefCell<flate2::Decompress> = RefCell::new(flate2::Decompress::new(true));
}

fn inflate(payload: &[u8], expected: usize, out: &mut impl Output) -> Result<()> {
    let zlib_header = payload.first() == Some(&0x78);
    out.reserve(reserve(payload, expected));
    INFLATER.with(|cell| {
        let mut dec = cell.borrow_mut();
        dec.reset(zlib_header);
        let mut input = payload;
        loop {
            if out.len() > expected {
                bail!("DCX payload inflates past its declared {expected} bytes");
            }
            if out.spare().is_empty() {
                let grow = (expected.saturating_sub(out.len()) + 1).clamp(4096, 1 << 20);
                out.reserve(grow);
            }
            let before_in = dec.total_in();
            let before_out = dec.total_out();
            let status = dec
                .decompress_uninit(input, out.spare(), flate2::FlushDecompress::None)
                .context("inflate DCX payload")?;
            let read = (dec.total_in() - before_in) as usize;
            let written = (dec.total_out() - before_out) as usize;
            input = &input[read..];
            // SAFETY: `flate2::Decompress::decompress_uninit` initialized `written` bytes.
            unsafe { out.advance(written) };
            if out.len() > expected {
                bail!("DCX payload inflates past its declared {expected} bytes");
            }
            match status {
                flate2::Status::StreamEnd => break,
                flate2::Status::Ok | flate2::Status::BufError => {
                    ensure!(read + written > 0, "DCX payload ends too soon");
                    if out.spare().is_empty() {
                        out.reserve(4096);
                    }
                }
            }
        }
        Ok(())
    })
}

#[cfg(feature = "zstd")]
fn check_zstd_header(payload: &[u8], expected: usize) -> Result<()> {
    // The streaming decoder keeps a whole window in memory, so a frame that
    // advertises a window far beyond the declared output is refused up front.
    let (window, content) = zstd_frame(payload).context("zstd frame header")?;
    let allowed = (expected as u64).saturating_mul(2).max(1 << 20);
    ensure!(
        window <= allowed,
        "zstd window of {window} bytes for {expected} declared bytes"
    );
    ensure!(
        content.is_none_or(|c| c <= expected as u64),
        "zstd frame holds {} bytes, DCX declares {expected}",
        content.unwrap_or_default()
    );
    Ok(())
}

#[cfg(feature = "zstd")]
fn zstd(payload: &[u8], expected: usize, out: &mut impl Output) -> Result<()> {
    check_zstd_header(payload, expected)?;
    out.reserve(reserve(payload, expected));
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(payload)
        .map_err(|e| anyhow::anyhow!("zstd: {e}"))?;
    let mut filled = 0;
    loop {
        if filled == out.len() {
            // One byte more than declared shows that there is too much.
            out.resize((filled + (64 << 10)).min(expected.saturating_add(1)));
        }
        let read = (decoder.read(&mut out[filled..])).context("zstd DCX payload")?;
        if read == 0 {
            break;
        }
        filled += read;
        ensure!(
            filled <= expected,
            "DCX payload decompresses past its declared {expected} bytes"
        );
    }
    out.truncate(filled);
    Ok(())
}

/// Window size and content size from a zstd frame header (RFC 8878 §3.1.1.1).
#[cfg(feature = "zstd")]
fn zstd_frame(payload: &[u8]) -> Result<(u64, Option<u64>)> {
    ensure!(
        payload.get(..4) == Some(&[0x28, 0xB5, 0x2F, 0xFD][..]),
        "not a zstd frame"
    );
    let descriptor = *payload.get(4).context("truncated")?;
    let single_segment = descriptor & 0x20 != 0;
    let dictionary_bytes = [0, 1, 2, 4][usize::from(descriptor & 3)];
    let content_flag = descriptor >> 6;
    let content_bytes = match content_flag {
        0 if single_segment => 1,
        0 => 0,
        1 => 2,
        2 => 4,
        _ => 8,
    };
    let mut at = 5;
    let window = if single_segment {
        None
    } else {
        let b = *payload.get(at).context("truncated")?;
        at += 1;
        let base = 1u64 << (10 + (b >> 3));
        Some(base + base / 8 * u64::from(b & 7))
    };
    at += dictionary_bytes;
    let content = if content_bytes == 0 {
        None
    } else {
        let bytes = payload.get(at..at + content_bytes).context("truncated")?;
        let mut value = [0u8; 8];
        value[..content_bytes].copy_from_slice(bytes);
        let value = u64::from_le_bytes(value);
        Some(if content_bytes == 2 {
            value + 256
        } else {
            value
        })
    };
    let window = window
        .or(content)
        .context("frame has neither window nor size")?;
    Ok((window, content))
}

#[cfg(not(feature = "zstd"))]
fn zstd(_payload: &[u8], _expected: usize, _out: &mut impl Output) -> Result<()> {
    bail!("DCX ZSTD support was compiled out; rebuild with the `zstd` feature")
}

#[cfg(feature = "oodle")]
thread_local! {
    static KRAKEN: RefCell<Kraken> = RefCell::default();
}

/// Splits Kraken data for `expected` bytes into its blocks.
#[cfg(feature = "oodle")]
fn blocks(mut payload: &[u8], expected: usize) -> Result<Vec<Block<'_>>> {
    let mut blocks = Vec::new();
    let mut left = expected;
    while left > 0 {
        let size = left.min(BLOCK);
        let block;
        (block, payload) = Block::split(payload, size)?;
        blocks.push(block);
        left -= size;
    }
    Ok(blocks)
}

/// Whether none of them needs an earlier one. The games' files are all like
/// that.
#[cfg(feature = "oodle")]
fn are_independent(blocks: &[Block]) -> bool {
    blocks.iter().all(|block| block.is_first)
}

/// Unpacks an independent block and fills `out` with it.
#[cfg(feature = "oodle")]
fn kraken_block(block: Block, out: &mut [MaybeUninit<u8>]) -> Result<()> {
    out.fill(MaybeUninit::new(0));
    // SAFETY: every byte was just written.
    let out = unsafe { &mut *(std::ptr::from_mut(out) as *mut [u8]) };
    KRAKEN.with_borrow_mut(|kraken| kraken.block(block, out, 0))?;
    Ok(())
}

#[cfg(feature = "oodle")]
fn kraken(payload: &[u8], expected: usize, out: &mut impl Output) -> Result<()> {
    use rayon::prelude::*;
    // A header that lies about the size has too few blocks for it.
    let blocks = blocks(payload, expected)?;
    if !are_independent(&blocks) {
        out.resize(expected);
        return Ok(KRAKEN.with_borrow_mut(|kraken| kraken.unpack(payload, out))?);
    }
    out.reserve(expected);
    let spare = &mut out.spare()[..expected];
    match *blocks {
        [block] => kraken_block(block, spare)?,
        _ => (spare.par_chunks_mut(BLOCK).zip(blocks))
            .try_for_each(|(out, block)| kraken_block(block, out))?,
    }
    // SAFETY: all `expected` bytes were written.
    unsafe { out.advance(expected) };
    Ok(())
}

#[cfg(not(feature = "oodle"))]
fn kraken(_payload: &[u8], _expected: usize, _out: &mut impl Output) -> Result<()> {
    bail!("DCX KRAK (Oodle) support was compiled out; rebuild with the `oodle` feature")
}

#[inline]
fn find_chunk(data: &[u8], needle: &[u8; 4], common_offsets: &[usize]) -> Option<usize> {
    for &off in common_offsets {
        if data.get(off..off + 4) == Some(&needle[..]) {
            return Some(off);
        }
    }
    let window = &data[..0x100.min(data.len())];
    memchr::memmem::find(window, needle)
}

/// Compress `data` as DCX_DFLT_10000_24_9 (DS1/DS2 style), for tests and tools.
pub fn compress_dflt(data: &[u8]) -> Vec<u8> {
    compress_dflt_with(data, &DcxHeader::dflt_ds1())
}

/// Compress `data` using the exact [`DcxHeader`] variant.
///
/// For `DFLT`, encodes with zlib at the header's level. For `ZSTD` (when the
/// `zstd` feature is enabled), encodes with pure-Rust Zstandard. `KRAK` isn't
/// made smaller, see [`compress_like`].
pub fn compress(data: &[u8], header: &DcxHeader) -> Result<Vec<u8>> {
    match header.kind {
        DcxKind::Dflt => Ok(compress_dflt_with(data, header)),
        DcxKind::Zstd => compress_zstd_with(data, header),
        #[cfg(feature = "oodle")]
        DcxKind::Krak => {
            let payload = veyveytool_kraken::store(data);
            Ok(write_dcx_frame(header, data.len(), &payload))
        }
        #[cfg(not(feature = "oodle"))]
        DcxKind::Krak => bail!("DCX KRAK (Oodle) support was compiled out"),
        DcxKind::Edge => bail!("DCX EDGE (PS3) compression is not supported"),
    }
}

/// Compress `data`, a changed `before`, like `original`, the file `before` was
/// in. Kraken files keep the blocks that didn't change: Elden Ring crashes when
/// they come as `DFLT`, or when a big one gets much bigger.
pub fn compress_like(original: &[u8], before: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let Some(header) = inspect(original)? else {
        return Ok(data.to_vec());
    };
    #[cfg(feature = "oodle")]
    if header.kind == DcxKind::Krak {
        let packed = parse_header(original)?.payload;
        let payload = veyveytool_kraken::patch(packed, before, data)?;
        return Ok(write_dcx_frame(&header, data.len(), &payload));
    }
    #[cfg(not(feature = "oodle"))]
    let _ = before;
    Ok(compress_for_game(data, &header)?.0)
}

/// Compress `data` for a game using `header`, falling back from a disabled
/// `ZSTD` to `DCX_DFLT_10000_44_9`. Returns `(bytes, used_fallback)`.
pub fn compress_for_game(data: &[u8], header: &DcxHeader) -> Result<(Vec<u8>, bool)> {
    match header.kind {
        DcxKind::Dflt => Ok((compress_dflt_with(data, header), false)),
        DcxKind::Zstd => match compress_zstd_with(data, header) {
            Ok(bytes) => Ok((bytes, false)),
            Err(_) => Ok((compress_dflt_with(data, &DcxHeader::dflt_ds3()), true)),
        },
        DcxKind::Krak => Ok((compress(data, header)?, false)),
        DcxKind::Edge => bail!("DCX EDGE (PS3) compression is not supported"),
    }
}

fn write_dcx_frame(header: &DcxHeader, uncompressed_len: usize, payload: &[u8]) -> Vec<u8> {
    let be = |v: u32| v.to_be_bytes();
    if header.is_dcp {
        let mut out = Vec::with_capacity(0x30 + payload.len());
        out.extend_from_slice(b"DCP\0");
        out.extend_from_slice(header.kind.as_tag());
        out.extend_from_slice(&be(0x20));
        out.extend_from_slice(&header.dcp_params);
        out.extend_from_slice(b"DCS\0");
        out.extend_from_slice(&be(uncompressed_len as u32));
        out.extend_from_slice(&be(payload.len() as u32));
        out.extend_from_slice(b"DCA\0");
        out.extend_from_slice(&be(8));
        out.extend_from_slice(payload);
        return out;
    }
    let mut out = Vec::with_capacity(0x4C + payload.len());
    out.extend_from_slice(b"DCX\0");
    out.extend_from_slice(&be(header.unk04));
    out.extend_from_slice(&be(0x18));
    out.extend_from_slice(&be(0x24));
    out.extend_from_slice(&be(header.unk10));
    out.extend_from_slice(&be(header.unk14));
    out.extend_from_slice(b"DCS\0");
    out.extend_from_slice(&be(uncompressed_len as u32));
    out.extend_from_slice(&be(payload.len() as u32));
    out.extend_from_slice(b"DCP\0");
    out.extend_from_slice(header.kind.as_tag());
    out.extend_from_slice(&be(0x20));
    out.extend_from_slice(&header.dcp_params);
    out.extend_from_slice(b"DCA\0");
    out.extend_from_slice(&be(8));
    out.extend_from_slice(payload);
    out
}

fn compress_dflt_with(data: &[u8], header: &DcxHeader) -> Vec<u8> {
    use std::io::Write;
    // Cap deflate search effort at level 6 (matching SoulsFormats / Yabber /
    // WitchyBND `CompressionLevel.Optimal`) while preserving the exact
    // `header.dcp_params` byte in the DCX frame.
    let level = match header.level() {
        0 => flate2::Compression::default(),
        n => flate2::Compression::new(u32::from(n.min(6))),
    };
    let mut encoder =
        flate2::write::ZlibEncoder::new(Vec::with_capacity(data.len() / 2 + 64), level);
    encoder.write_all(data).expect("in-memory write");
    let payload = encoder.finish().expect("in-memory write");
    write_dcx_frame(header, data.len(), &payload)
}

#[cfg(feature = "zstd")]
fn compress_zstd_with(data: &[u8], header: &DcxHeader) -> Result<Vec<u8>> {
    let payload =
        ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest);
    Ok(write_dcx_frame(header, data.len(), &payload))
}

#[cfg(not(feature = "zstd"))]
fn compress_zstd_with(_data: &[u8], _header: &DcxHeader) -> Result<Vec<u8>> {
    bail!("DCX ZSTD support was compiled out; rebuild with the `zstd` feature")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_dflt() {
        let data = b"hello hello hello hello dcx".repeat(40);
        let packed = compress_dflt(&data);
        assert_eq!(kind(&packed).as_deref(), Some("DFLT"));
        assert_eq!(decompress(&packed).unwrap(), data);
        veyveytool_arena::scratch_small(|a| {
            let dec = decompress_in(&packed, a).unwrap();
            assert_eq!(&*dec, data.as_slice());
        });
    }

    #[test]
    fn half_a_file_is_an_error() {
        let data = b"hello hello hello hello dcx".repeat(40);
        let packed = compress_dflt(&data);
        // Without the checksum at the end, which only closes the stream.
        let unfinished = packed[..packed.len() - 4].to_vec();
        let truncated = packed[..packed.len() - 20].to_vec();
        // Whole, but not as long as it says.
        let mut short = packed.clone();
        short[0x1C..0x20].copy_from_slice(&(data.len() as u32 + 1).to_be_bytes());
        for broken in [unfinished, truncated, short] {
            assert!(decompress(&broken).is_err());
            veyveytool_arena::scratch_small(|a| assert!(decompress_in(&broken, a).is_err()));
        }
    }

    #[test]
    fn passes_through_plain_data() {
        assert_eq!(decompress(b"BND3").unwrap(), b"BND3");
        assert!(matches!(decompress_cow(b"BND3").unwrap(), Cow::Borrowed(_)));
        assert_eq!(inspect(b"BND3").unwrap(), None);
    }

    #[test]
    fn inspect_and_compress_preserve_dcx_headers_and_presets() {
        let data = b"hello fromsoftware dcx header round trip ".repeat(32);
        for name in [
            "DCX_DFLT_10000_24_9",
            "DCX_DFLT_10000_44_9",
            "DCX_DFLT_11000_44_8",
            "DCX_DFLT_11000_44_9_15",
        ] {
            let hdr = DcxHeader::from_name(name).unwrap().unwrap();
            assert_eq!(hdr.preset_name(), name);
            let packed = compress(&data, &hdr).unwrap();
            assert_eq!(inspect(&packed).unwrap().as_ref(), Some(&hdr));
            assert_eq!(decompress(&packed).unwrap(), data);
        }
        let krak = DcxHeader::from_name("SekiroKRAK").unwrap().unwrap();
        assert_eq!(krak.kind, DcxKind::Krak);
        #[cfg(feature = "oodle")]
        {
            let (packed, used_fallback) = compress_for_game(&data, &krak).unwrap();
            assert!(!used_fallback);
            assert_eq!(decompress(&packed).unwrap(), data);
            let changed = data.repeat(2);
            let packed = compress_like(&packed, &data, &changed).unwrap();
            assert_eq!(inspect(&packed).unwrap(), Some(krak));
            assert_eq!(decompress(&packed).unwrap(), changed);
        }
        assert_eq!(DcxHeader::from_name("None").unwrap(), None);
    }

    #[cfg(feature = "zstd")]
    #[test]
    fn round_trips_zstd_dcx() {
        let data = b"elden ring regulation zstd payload ".repeat(100);
        let hdr = DcxHeader::zstd(21);
        let packed = compress(&data, &hdr).unwrap();
        assert_eq!(inspect(&packed).unwrap().as_ref(), Some(&hdr));
        assert_eq!(decompress(&packed).unwrap(), data);
    }
}

#[cfg(all(test, feature = "oodle"))]
mod kraken_tests {
    use super::*;

    fn dcx(payload: &[u8], uncompressed: usize) -> Vec<u8> {
        let mut data = compress_dflt(b"");
        data.truncate(0x4C);
        data[0x1C..0x20].copy_from_slice(&(uncompressed as u32).to_be_bytes());
        data[0x20..0x24].copy_from_slice(&(payload.len() as u32).to_be_bytes());
        data[0x28..0x2C].copy_from_slice(b"KRAK");
        data.extend_from_slice(payload);
        data
    }

    /// A block that is one byte over and over.
    fn filled(byte: u8) -> [u8; 6] {
        [0x8C, 0x06, 0x07, 0xFF, 0xFF, byte]
    }

    #[test]
    fn what_shrinks_a_lot_is_read_whole() {
        let blocks: Vec<u8> = (0..20).collect();
        let payload: Vec<u8> = blocks.iter().flat_map(|byte| filled(*byte)).collect();
        let size = blocks.len() * BLOCK - 1000;
        let read = decompress(&dcx(&payload, size)).unwrap();
        assert_eq!(read.len(), size);
        assert!(
            (read.chunks(BLOCK).zip(&blocks))
                .all(|(chunk, byte)| chunk.iter().all(|read| read == byte))
        );
    }

    #[test]
    fn a_part_is_read_without_the_rest() {
        let mut payload: Vec<u8> = (0..20).flat_map(filled).collect();
        // The last block isn't one.
        payload[19 * 6 + 5..].fill(0);
        payload[19 * 6 + 2] = 0;
        payload[19 * 6 + 3] = 0;
        payload[19 * 6 + 4] = 0;
        let size = 20 * BLOCK;
        let data = dcx(&payload, size);
        assert!(decompress(&data).is_err());
        veyveytool_arena::scratch_small(|arena| {
            // Few bytes for that much, so it isn't believed.
            assert!(Part::new(&data, arena).is_none());
        });

        let mut stored = Vec::new();
        for byte in 0..3 {
            stored.extend([0xCC, 0x06]);
            stored.extend(vec![byte; BLOCK]);
        }
        let data = dcx(&stored, 3 * BLOCK);
        veyveytool_arena::scratch_streaming(|arena| {
            let mut part = Part::new(&data, arena).unwrap();
            assert_eq!(part.len(), 3 * BLOCK);
            assert_eq!(part.read(BLOCK - 1..BLOCK + 1).unwrap(), [0, 1]);
            assert_eq!(part.read(5..5).unwrap(), []);
            assert!(part.read(0..3 * BLOCK + 1).is_err());
            assert_eq!(part.into_slice(3 * BLOCK - 2..3 * BLOCK).unwrap(), [2, 2]);
        });
        assert_eq!(decompress(&data).unwrap()[2 * BLOCK..], vec![2; BLOCK]);
    }

    #[test]
    fn a_size_that_is_a_lie_takes_little_memory() {
        let mut out = Vec::new();
        assert!(decompress_into(&dcx(&filled(7), MAX_DECOMPRESSED), &mut out).is_err());
        assert!(out.capacity() <= 8 * BLOCK);
    }

    #[test]
    fn damaged_blocks_are_errors() {
        let mut state = 1u32;
        let mut refused = 0;
        for _ in 0..3000 {
            let mut payload = vec![0x8C, 0x06, 0, 0, 99];
            payload.extend((0..100).map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 24) as u8
            }));
            refused += usize::from(decompress(&dcx(&payload, 5000)).is_err());
        }
        assert!(refused > 2900, "{refused}");
        // The next file is read as if nothing had happened.
        assert_eq!(decompress(&dcx(&filled(7), 5000)).unwrap(), [7; 5000]);
    }
}

#[cfg(all(test, feature = "zstd"))]
mod zstd_tests {
    use super::*;

    #[test]
    fn frame_header_window_and_size() {
        // Window descriptor 0x00 -> 1 KiB, no content size.
        assert_eq!(
            zstd_frame(&[0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x00]).unwrap(),
            (1024, None)
        );
        // Single segment with a 1-byte content size: the window is the content size.
        assert_eq!(
            zstd_frame(&[0x28, 0xB5, 0x2F, 0xFD, 0x20, 200]).unwrap(),
            (200, Some(200))
        );
    }

    #[test]
    fn oversized_window_is_refused_before_decoding() {
        // Window exponent 31: a 2 TiB window for a 100-byte file.
        let mut out = Vec::new();
        let error = zstd(&[0x28, 0xB5, 0x2F, 0xFD, 0x00, 0xF8], 100, &mut out).unwrap_err();
        assert!(error.to_string().contains("window"), "{error}");
    }

    #[test]
    fn unpacks_to_the_heap_and_to_an_arena() {
        let raw = |text: &[u8], declared: u8| {
            let block = (text.len() as u8) << 3 | 1;
            let mut frame = vec![0x28, 0xB5, 0x2F, 0xFD, 0x20, declared, block, 0, 0];
            frame.extend_from_slice(text);
            frame
        };
        let mut heap = Vec::new();
        zstd(&raw(b"hello", 5), 5, &mut heap).unwrap();
        assert_eq!(heap, b"hello");
        veyveytool_arena::scratch_small(|arena| {
            let mut out = arena.vec();
            zstd(&raw(b"hello", 5), 5, &mut out).unwrap();
            assert_eq!(out.as_slice(), b"hello");
        });
        // More than the DCX declares.
        assert!(zstd(&raw(b"hello", 3), 4, &mut Vec::new()).is_err());
    }
}
