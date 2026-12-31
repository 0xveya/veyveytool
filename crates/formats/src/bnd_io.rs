//! Full-metadata BND3/BND4/BXF3/BXF4 reader and writer for lossless repacking.
//! Binary layouts follow SoulsFormats (GPL-3.0).
use super::{
    BIG_ENDIAN, COMPRESSION, IDS, LONG_OFFSETS, NAMES1, NAMES2, read_file_flags, read_format,
    reverse_bits,
};
use crate::budget::Budget;
use crate::dcx;
use crate::reader::Reader;
use anyhow::{Result, bail, ensure};

/// Container kind of a FromSoftware binder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinderKind {
    Bnd3,
    Bnd4,
    Bxf3,
    Bxf4,
}

impl BinderKind {
    pub fn is_split(self) -> bool {
        matches!(self, Self::Bxf3 | Self::Bxf4)
    }

    pub fn is_v4(self) -> bool {
        matches!(self, Self::Bnd4 | Self::Bxf4)
    }
}

/// Exact binder header metadata preserved across unpack/repack cycles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinderMeta {
    pub kind: BinderKind,
    /// Version/timestamp tag (up to 8 ASCII bytes, e.g. `"07D7R6"`).
    pub version: String,
    /// Raw format byte as stored in the binder header.
    pub raw_format: u8,
    pub big_endian: bool,
    pub bit_big_endian: bool,
    /// UTF-16 names (`BND4`/`BXF4` only; `BND3`/`BXF3` are always Shift-JIS).
    pub unicode: bool,
    pub flag1: bool,
    pub flag2: bool,
    /// `BND4`/`BXF4` extended flag (`4` includes a path hash table).
    pub extended: u8,
    /// `BND3`/`BXF3` header byte at `0x0F`.
    pub unk0f: u8,
    /// `BND3`/`BXF3` header field at `0x18`.
    pub unk18: i32,
    /// Entry payload alignment in bytes (`16` for DS1/DS3/ER, `512` for DS2).
    pub data_alignment: usize,
}

impl BinderMeta {
    /// Decoded binder format flags.
    pub fn format(&self) -> u8 {
        read_format(self.raw_format, self.bit_big_endian)
    }

    /// Encode `format` flags back to the raw header byte for `bit_big_endian`.
    pub fn encode_format(format: u8, bit_big_endian: bool) -> u8 {
        if bit_big_endian || (format & 1 != 0 && format & 0b1000_0000 == 0) {
            format
        } else {
            reverse_bits(format)
        }
    }
}

/// One entry in a binder with its exact metadata and payload bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinderEntryFull {
    pub id: i32,
    pub name: String,
    /// Decoded file flags (`flags & 1 != 0` means the entry payload itself is DCX-compressed).
    pub flags: u8,
    /// Raw payload bytes as stored in the binder.
    pub data: Vec<u8>,
    /// Uncompressed length recorded in the header when `COMPRESSION` is set.
    pub uncompressed_size: Option<u64>,
}

/// Parsed binder with complete header metadata and entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binder {
    pub meta: BinderMeta,
    pub entries: Vec<BinderEntryFull>,
}

/// One entry in a binder with its exact metadata and borrowed payload bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinderEntrySlice<'a> {
    pub id: i32,
    pub name: String,
    /// Decoded file flags (`flags & 1 != 0` means the entry payload itself is DCX-compressed).
    pub flags: u8,
    /// Raw payload bytes borrowed directly from the binder buffer.
    pub data: &'a [u8],
    /// Uncompressed length recorded in the header when `COMPRESSION` is set.
    pub uncompressed_size: Option<u64>,
}

/// Parsed binder with complete header metadata and zero-copy borrowed entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BinderSlice<'a> {
    pub meta: BinderMeta,
    pub entries: Vec<BinderEntrySlice<'a>>,
}

impl BinderSlice<'_> {
    pub fn into_owned(self) -> Binder {
        Binder {
            meta: self.meta,
            entries: self
                .entries
                .into_iter()
                .map(|e| BinderEntryFull {
                    id: e.id,
                    name: e.name,
                    flags: e.flags,
                    data: e.data.to_vec(),
                    uncompressed_size: e.uncompressed_size,
                })
                .collect(),
        }
    }
}

/// Read an uncompressed single-file `BND3`/`BND4` binder without copying entry payloads.
pub fn read_slices(raw: &[u8]) -> Result<BinderSlice<'_>> {
    if raw.starts_with(b"BND3") {
        parse_v3(raw, raw, BinderKind::Bnd3)
    } else if raw.starts_with(b"BND4") {
        parse_v4(raw, raw, BinderKind::Bnd4)
    } else {
        bail!(
            "not a BND3/BND4 binder (magic {:?})",
            String::from_utf8_lossy(&raw[..4.min(raw.len())])
        )
    }
}

/// Read an uncompressed split `BHF3`/`BHF4` + `BDF3`/`BDF4` binder without copying entry payloads.
pub fn read_split_slices<'a>(header: &[u8], body: &'a [u8]) -> Result<BinderSlice<'a>> {
    if header.starts_with(b"BHF3") {
        parse_v3(header, body, BinderKind::Bxf3)
    } else if header.starts_with(b"BHF4") {
        parse_v4(header, body, BinderKind::Bxf4)
    } else {
        bail!(
            "not a BHF3/BHF4 header (magic {:?})",
            String::from_utf8_lossy(&header[..4.min(header.len())])
        )
    }
}

/// Read a single-file `BND3`/`BND4` binder (DCX-compressed or plain) with full metadata.
pub fn read_full(data: &[u8]) -> Result<Binder> {
    let raw = dcx::decompress_cow(data)?;
    read_slices(&raw).map(BinderSlice::into_owned)
}

/// Read a split `BHF3`+`BDF3` (`BXF3`) or `BHF4`+`BDF4` (`BXF4`) binder with full metadata.
pub fn read_split_full(header: &[u8], body: &[u8]) -> Result<Binder> {
    let header = dcx::decompress_cow(header)?;
    read_split_slices(&header, body).map(BinderSlice::into_owned)
}

fn read_version(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn parse_v3<'a>(header: &[u8], body: &'a [u8], kind: BinderKind) -> Result<BinderSlice<'a>> {
    let mut r = Reader::new(header);
    r.magic(if kind == BinderKind::Bnd3 {
        b"BND3"
    } else {
        b"BHF3"
    })?;
    let version = read_version(r.bytes(8)?);
    let raw_format = r.u8()?;
    let big_endian_byte = r.u8()? != 0;
    let bit_big_endian = r.u8()? != 0;
    let unk0f = r.u8()?;
    let format = read_format(raw_format, bit_big_endian);
    let big_endian = big_endian_byte || format & BIG_ENDIAN != 0;
    r.big_endian = big_endian;
    let count = r.i32()?;
    ensure!(
        (0..1_000_000).contains(&count),
        "bad BND3 file count {count}"
    );
    let _headers_end = r.i32()?;
    let unk18 = r.i32()?;
    r.skip(4)?;

    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let has_comp = format & COMPRESSION != 0;
    let budget = Budget::new(dcx::MAX_DECOMPRESSED);
    let mut entries = Vec::with_capacity(count as usize);

    let mut offsets = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3)?;
        let comp_size = r.i32()? as u64;
        let offset = if has_long {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if has_ids { r.i32()? } else { -1 };
        let name = if has_names {
            let at = r.u32()? as usize;
            r.sjis_at(at)?
        } else {
            String::new()
        };
        let uncompressed_size = if has_comp {
            Some(r.i32()? as u64)
        } else {
            None
        };
        let start = usize::try_from(offset)?;
        let end = start
            .checked_add(usize::try_from(comp_size)?)
            .filter(|&e| e <= body.len())
            .ok_or_else(|| anyhow::anyhow!("binder entry out of bounds"))?;
        budget.take(name.len() + (end - start))?;
        offsets.push((start, end - start));
        entries.push(BinderEntrySlice {
            id,
            name,
            flags,
            data: &body[start..end],
            uncompressed_size,
        });
    }
    let data_alignment = infer_alignment(&offsets, _headers_end.max(0) as usize, kind.is_split());

    Ok(BinderSlice {
        meta: BinderMeta {
            kind,
            version,
            raw_format,
            big_endian,
            bit_big_endian,
            unicode: false,
            flag1: false,
            flag2: false,
            extended: 0,
            unk0f,
            unk18,
            data_alignment,
        },
        entries,
    })
}

fn parse_v4<'a>(header: &[u8], body: &'a [u8], kind: BinderKind) -> Result<BinderSlice<'a>> {
    let mut r = Reader::new(header);
    r.magic(if kind == BinderKind::Bnd4 {
        b"BND4"
    } else {
        b"BHF4"
    })?;
    let flag1 = r.u8()? != 0;
    let flag2 = r.u8()? != 0;
    r.skip(3)?;
    let big_endian = r.u8()? != 0;
    let bit_big_endian = r.u8()? == 0;
    r.skip(1)?;
    r.big_endian = big_endian;
    let count = r.i32()?;
    ensure!(
        (0..1_000_000).contains(&count),
        "bad BND4 file count {count}"
    );
    let _header_size = r.i64()?;
    let version = read_version(r.bytes(8)?);
    let _file_header_size = r.i64()?;
    let _data_offset = r.i64()?;
    let unicode = r.u8()? != 0;
    let raw_format = r.u8()?;
    let extended = r.u8()?;
    r.skip(1 + 4 + 8)?;

    let format = read_format(raw_format, bit_big_endian);
    let has_comp = format & COMPRESSION != 0;
    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let extra_hash = format == NAMES1;
    let budget = Budget::new(dcx::MAX_DECOMPRESSED);
    let mut entries = Vec::with_capacity(count as usize);

    let mut offsets = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3 + 4)?;
        let comp_size = r.u64()?;
        let uncompressed_size = if has_comp { Some(r.u64()?) } else { None };
        let offset = if has_long {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if has_ids { r.i32()? } else { -1 };
        let name = if has_names {
            let at = r.u32()? as usize;
            if unicode {
                r.utf16_at(at)?
            } else {
                r.sjis_at(at)?
            }
        } else {
            String::new()
        };
        if extra_hash {
            r.skip(8)?;
        }
        let start = usize::try_from(offset)?;
        let end = start
            .checked_add(usize::try_from(comp_size)?)
            .filter(|&e| e <= body.len())
            .ok_or_else(|| anyhow::anyhow!("binder entry out of bounds"))?;
        budget.take(name.len() + (end - start))?;
        offsets.push((start, end - start));
        entries.push(BinderEntrySlice {
            id,
            name,
            flags,
            data: &body[start..end],
            uncompressed_size,
        });
    }
    let data_alignment = infer_alignment(&offsets, _data_offset.max(0) as usize, kind.is_split());

    Ok(BinderSlice {
        meta: BinderMeta {
            kind,
            version,
            raw_format,
            big_endian,
            bit_big_endian,
            unicode,
            flag1,
            flag2,
            extended,
            unk0f: 0,
            unk18: 0,
            data_alignment,
        },
        entries,
    })
}

fn infer_alignment(offsets: &[(usize, usize)], headers_end: usize, split: bool) -> usize {
    let mut non_empty = offsets.iter().copied().filter(|&(_, len)| len > 0);
    let Some((first_off, _)) = non_empty.next() else {
        return 16;
    };
    let all_512 =
        first_off.is_multiple_of(512) && non_empty.all(|(off, _)| off.is_multiple_of(512));
    if all_512 {
        if split && first_off >= 512 {
            return 512;
        }
        if !split
            && headers_end.next_multiple_of(16) != first_off
            && headers_end.next_multiple_of(512) == first_off
        {
            return 512;
        }
        if !split
            && offsets.windows(2).any(|w| {
                let prev_end = w[0].0 + w[0].1;
                w[1].1 > 0
                    && prev_end.next_multiple_of(16) != w[1].0
                    && prev_end.next_multiple_of(512) == w[1].0
            })
        {
            return 512;
        }
    }
    16
}

fn push_u32(out: &mut Vec<u8>, v: u32, be: bool) {
    out.extend_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
}

fn push_i32(out: &mut Vec<u8>, v: i32, be: bool) {
    out.extend_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
}

fn push_u64(out: &mut Vec<u8>, v: u64, be: bool) {
    out.extend_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
}

fn push_i64(out: &mut Vec<u8>, v: i64, be: bool) {
    out.extend_from_slice(&if be { v.to_be_bytes() } else { v.to_le_bytes() });
}

fn write_version(out: &mut Vec<u8>, version: &str) {
    let mut buf = [0u8; 8];
    let bytes = version.as_bytes();
    let n = bytes.len().min(8);
    buf[..n].copy_from_slice(&bytes[..n]);
    out.extend_from_slice(&buf);
}

fn encode_name(name: &str, unicode: bool, big_endian: bool) -> Vec<u8> {
    if unicode {
        let mut out = Vec::with_capacity((name.len() + 1) * 2);
        for u in name.encode_utf16() {
            out.extend_from_slice(&if big_endian {
                u.to_be_bytes()
            } else {
                u.to_le_bytes()
            });
        }
        out.extend_from_slice(&[0, 0]);
        out
    } else {
        let (encoded, _, _) = encoding_rs::SHIFT_JIS.encode(name);
        let mut out = Vec::with_capacity(encoded.len() + 1);
        out.extend_from_slice(&encoded);
        out.push(0);
        out
    }
}

fn pad_to(buf: &mut Vec<u8>, align: usize) {
    let rem = buf.len() % align;
    if rem != 0 {
        buf.resize(buf.len() + (align - rem), 0);
    }
}

fn encode_file_flags(flags: u8, bit_big_endian: bool) -> u8 {
    if bit_big_endian {
        flags
    } else {
        reverse_bits(flags)
    }
}

/// Write a single-file `BND3` or `BND4` binder (uncompressed).
pub fn write_full(binder: &Binder) -> Result<Vec<u8>> {
    match binder.meta.kind {
        BinderKind::Bnd3 => write_v3(binder, false).map(|(h, _)| h),
        BinderKind::Bnd4 => write_v4(binder, false).map(|(h, _)| h),
        BinderKind::Bxf3 | BinderKind::Bxf4 => {
            bail!("use write_split_full for split BXF3/BXF4 binders")
        }
    }
}

/// Write a split `BXF3` (`BHF3` + `BDF3`) or `BXF4` (`BHF4` + `BDF4`) binder.
/// Returns `(header_bytes, body_bytes)`.
pub fn write_split_full(binder: &Binder) -> Result<(Vec<u8>, Vec<u8>)> {
    match binder.meta.kind {
        BinderKind::Bxf3 => write_v3(binder, true),
        BinderKind::Bxf4 => write_v4(binder, true),
        BinderKind::Bnd3 | BinderKind::Bnd4 => {
            bail!("use write_full for single-file BND3/BND4 binders")
        }
    }
}

fn write_v3(binder: &Binder, split: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    let m = &binder.meta;
    let format = m.format();
    let be = m.big_endian;
    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let has_comp = format & COMPRESSION != 0;

    let entry_stride = 8
        + if has_long { 8 } else { 4 }
        + if has_ids { 4 } else { 0 }
        + if has_names { 4 } else { 0 }
        + if has_comp { 4 } else { 0 };
    let count = binder.entries.len();
    let names_start = 0x20 + count * entry_stride;

    let mut names_buf = Vec::new();
    let mut name_offsets = Vec::with_capacity(count);
    if has_names {
        for e in &binder.entries {
            name_offsets.push((names_start + names_buf.len()) as u32);
            names_buf.extend_from_slice(&encode_name(&e.name, false, be));
        }
    }
    let headers_end = names_start + names_buf.len();

    let align = m.data_alignment.max(16);
    let first_empty = binder.entries.first().is_some_and(|e| e.data.is_empty());
    let data_base = if split {
        16usize
    } else if first_empty {
        headers_end
    } else {
        headers_end.next_multiple_of(align)
    };
    let mut data_offsets = Vec::with_capacity(count);
    let mut cur = data_base;
    for (i, e) in binder.entries.iter().enumerate() {
        if !e.data.is_empty() && (i > 0 || (split && align > 16)) {
            let rem = cur % align;
            if rem != 0 {
                cur += align - rem;
            }
        }
        data_offsets.push(cur as u64);
        cur += e.data.len();
    }

    let mut out = Vec::with_capacity(if split { headers_end } else { cur });
    out.extend_from_slice(if split { b"BHF3" } else { b"BND3" });
    write_version(&mut out, &m.version);
    out.push(m.raw_format);
    out.push(u8::from(be && format & BIG_ENDIAN == 0));
    out.push(u8::from(m.bit_big_endian));
    out.push(m.unk0f);
    push_i32(&mut out, count as i32, be);
    push_i32(&mut out, if split { 0 } else { headers_end as i32 }, be);
    push_i32(&mut out, m.unk18, be);
    push_i32(&mut out, 0, be);

    for (i, e) in binder.entries.iter().enumerate() {
        out.push(encode_file_flags(e.flags, m.bit_big_endian));
        out.extend_from_slice(&[0; 3]);
        push_i32(&mut out, e.data.len() as i32, be);
        if has_long {
            push_u64(&mut out, data_offsets[i], be);
        } else {
            push_u32(&mut out, data_offsets[i] as u32, be);
        }
        if has_ids {
            push_i32(&mut out, e.id, be);
        }
        if has_names {
            push_u32(&mut out, name_offsets[i], be);
        }
        if has_comp {
            let uncomp = e.uncompressed_size.unwrap_or(e.data.len() as u64);
            push_i32(&mut out, uncomp as i32, be);
        }
    }
    out.extend_from_slice(&names_buf);

    if split {
        let mut body = Vec::with_capacity(cur);
        body.extend_from_slice(b"BDF3");
        write_version(&mut body, &m.version);
        body.extend_from_slice(&[0; 4]);
        for (i, e) in binder.entries.iter().enumerate() {
            let off = data_offsets[i] as usize;
            if body.len() < off {
                body.resize(off, 0);
            }
            body.extend_from_slice(&e.data);
        }
        Ok((out, body))
    } else {
        for (i, e) in binder.entries.iter().enumerate() {
            let off = data_offsets[i] as usize;
            if out.len() < off {
                out.resize(off, 0);
            }
            out.extend_from_slice(&e.data);
        }
        Ok((out, Vec::new()))
    }
}

fn bnd4_path_hash(path: &str) -> u32 {
    let trimmed = path.trim();
    let mut hash = 0u32;
    let needs_slash = !trimmed.starts_with('/') && !trimmed.starts_with('\\');
    if needs_slash {
        hash = hash.wrapping_mul(37).wrapping_add(u32::from(b'/'));
    }
    for ch in trimmed.chars() {
        let mapped = match ch {
            '\\' => '/',
            'A'..='Z' => ch.to_ascii_lowercase(),
            other => other,
        };
        let mut buf = [0u16; 2];
        for &mut u in mapped.encode_utf16(&mut buf) {
            hash = hash.wrapping_mul(37).wrapping_add(u32::from(u));
        }
    }
    hash
}

fn is_prime(n: u32) -> bool {
    if n < 2 {
        return false;
    }
    if n == 2 {
        return true;
    }
    if n.is_multiple_of(2) {
        return false;
    }
    let mut d = 3u32;
    while d.saturating_mul(d) <= n {
        if n.is_multiple_of(d) {
            return false;
        }
        d += 2;
    }
    true
}

fn build_hash_table(entries: &[BinderEntryFull], table_offset: usize, be: bool) -> Vec<u8> {
    let mut group_count = (entries.len() as u32 / 7).max(2);
    while !is_prime(group_count) {
        group_count += 1;
    }
    let mut buckets: Vec<Vec<(u32, i32)>> = vec![Vec::new(); group_count as usize];
    for (idx, e) in entries.iter().enumerate() {
        let h = bnd4_path_hash(&e.name);
        buckets[(h % group_count) as usize].push((h, idx as i32));
    }
    for bucket in &mut buckets {
        bucket.sort_unstable_by_key(|&(h, idx)| (h, idx));
    }
    let hashes_offset = table_offset + 0x10 + (group_count as usize) * 8;
    let mut out = Vec::with_capacity(0x10 + (group_count as usize + entries.len()) * 8);
    push_i64(&mut out, hashes_offset as i64, be);
    push_u32(&mut out, group_count, be);
    out.extend_from_slice(&[0x10, 0x08, 0x08, 0x00]);
    let mut running = 0u32;
    for bucket in &buckets {
        push_u32(&mut out, bucket.len() as u32, be);
        push_u32(&mut out, running, be);
        running += bucket.len() as u32;
    }
    for bucket in &buckets {
        for &(hash, idx) in bucket {
            push_u32(&mut out, hash, be);
            push_i32(&mut out, idx, be);
        }
    }
    out
}

fn write_v4(binder: &Binder, split: bool) -> Result<(Vec<u8>, Vec<u8>)> {
    let m = &binder.meta;
    let format = m.format();
    let be = m.big_endian;
    let has_comp = format & COMPRESSION != 0;
    let has_long = format & LONG_OFFSETS != 0;
    let has_ids = format & IDS != 0;
    let has_names = format & (NAMES1 | NAMES2) != 0;
    let extra_hash = format == NAMES1;

    let file_header_size = 16usize
        + if has_comp { 8 } else { 0 }
        + if has_long { 8 } else { 4 }
        + if has_ids { 4 } else { 0 }
        + if has_names { 4 } else { 0 }
        + if extra_hash { 8 } else { 0 };

    let count = binder.entries.len();
    let names_start = 0x40 + count * file_header_size;
    let mut names_buf = Vec::new();
    let mut name_offsets = Vec::with_capacity(count);
    if has_names {
        for e in &binder.entries {
            name_offsets.push((names_start + names_buf.len()) as u32);
            names_buf.extend_from_slice(&encode_name(&e.name, m.unicode, be));
        }
    }

    let mut hash_table = Vec::new();
    let mut hash_table_offset = 0usize;
    let after_names = names_start + names_buf.len();
    let mut headers_end = after_names;
    if m.extended == 4 {
        let pad = (8 - (after_names % 8)) % 8;
        hash_table_offset = after_names + pad;
        hash_table = build_hash_table(&binder.entries, hash_table_offset, be);
        headers_end = hash_table_offset + hash_table.len();
    }

    let align = m.data_alignment.max(16);
    let first_empty = binder.entries.first().is_some_and(|e| e.data.is_empty());
    let data_base = if split {
        0x30usize
    } else if first_empty {
        headers_end
    } else {
        headers_end.next_multiple_of(align)
    };
    let mut data_offsets = Vec::with_capacity(count);
    let mut cur = data_base;
    for (i, e) in binder.entries.iter().enumerate() {
        if !e.data.is_empty() && (i > 0 || (split && align > 16)) {
            let rem = cur % align;
            if rem != 0 {
                cur += align - rem;
            }
        }
        data_offsets.push(cur as u64);
        cur += e.data.len();
    }

    let mut out = Vec::with_capacity(if split { headers_end } else { cur });
    out.extend_from_slice(if split { b"BHF4" } else { b"BND4" });
    out.push(u8::from(m.flag1));
    out.push(u8::from(m.flag2));
    out.extend_from_slice(&[0; 3]);
    out.push(u8::from(be));
    out.push(u8::from(!m.bit_big_endian));
    out.push(0);
    push_i32(&mut out, count as i32, be);
    push_i64(&mut out, 0x40, be);
    write_version(&mut out, &m.version);
    push_i64(&mut out, file_header_size as i64, be);
    push_i64(&mut out, if split { 0 } else { headers_end as i64 }, be);
    out.push(u8::from(m.unicode));
    out.push(m.raw_format);
    out.push(m.extended);
    out.extend_from_slice(&[0; 5]);
    push_i64(&mut out, hash_table_offset as i64, be);

    for (i, e) in binder.entries.iter().enumerate() {
        out.push(encode_file_flags(e.flags, m.bit_big_endian));
        out.extend_from_slice(&[0; 3]);
        push_i32(&mut out, -1, be);
        push_u64(&mut out, e.data.len() as u64, be);
        if has_comp {
            let uncomp = e.uncompressed_size.unwrap_or(e.data.len() as u64);
            push_u64(&mut out, uncomp, be);
        }
        if has_long {
            push_u64(&mut out, data_offsets[i], be);
        } else {
            push_u32(&mut out, data_offsets[i] as u32, be);
        }
        if has_ids {
            push_i32(&mut out, e.id, be);
        }
        if has_names {
            push_u32(&mut out, name_offsets[i], be);
        }
        if extra_hash {
            push_i64(&mut out, 0, be);
        }
    }
    out.extend_from_slice(&names_buf);
    if m.extended == 4 {
        pad_to(&mut out, 8);
        out.extend_from_slice(&hash_table);
    }

    if split {
        let mut body = Vec::with_capacity(cur);
        body.extend_from_slice(b"BDF4");
        body.push(u8::from(m.flag1));
        body.push(u8::from(m.flag2));
        body.extend_from_slice(&[0; 3]);
        body.push(u8::from(be));
        body.push(u8::from(!m.bit_big_endian));
        body.push(0);
        push_i32(&mut body, 0, be);
        push_i64(&mut body, 0x30, be);
        write_version(&mut body, &m.version);
        push_i64(&mut body, 0, be);
        push_i64(&mut body, 0, be);
        for (i, e) in binder.entries.iter().enumerate() {
            let off = data_offsets[i] as usize;
            if body.len() < off {
                body.resize(off, 0);
            }
            body.extend_from_slice(&e.data);
        }
        Ok((out, body))
    } else {
        for (i, e) in binder.entries.iter().enumerate() {
            let off = data_offsets[i] as usize;
            if out.len() < off {
                out.resize(off, 0);
            }
            out.extend_from_slice(&e.data);
        }
        Ok((out, Vec::new()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_bnd3_bnd4_bxf3_bxf4() {
        let entries = vec![
            BinderEntryFull {
                id: 100,
                name: r"N:\FRPG\data\chr\c1000\c1000.flver".into(),
                flags: 0x02,
                data: b"flver-payload-01".to_vec(),
                uncompressed_size: Some(16),
            },
            BinderEntryFull {
                id: 200,
                name: r"N:\FRPG\data\chr\c1000\c1000.tpf".into(),
                flags: 0x02,
                data: b"tpf-payload-longer-data".to_vec(),
                uncompressed_size: Some(23),
            },
        ];

        // BND3 (DSR style: raw_format 0x74, bit_big_endian false)
        let bnd3 = Binder {
            meta: BinderMeta {
                kind: BinderKind::Bnd3,
                version: "07D7R6".into(),
                raw_format: 0x74,
                big_endian: false,
                bit_big_endian: false,
                unicode: false,
                flag1: false,
                flag2: false,
                extended: 0,
                unk0f: 0,
                unk18: 0,
                data_alignment: 16,
            },
            entries: entries.clone(),
        };
        let bytes3 = write_full(&bnd3).unwrap();
        let read3 = read_full(&bytes3).unwrap();
        assert_eq!(read3, bnd3);
        assert_eq!(write_full(&read3).unwrap(), bytes3);

        // BND4 with extended hash table (ER/DS3 style)
        let bnd4 = Binder {
            meta: BinderMeta {
                kind: BinderKind::Bnd4,
                version: "07D7R6".into(),
                raw_format: 0x74,
                big_endian: false,
                bit_big_endian: false,
                unicode: true,
                flag1: false,
                flag2: false,
                extended: 4,
                unk0f: 0,
                unk18: 0,
                data_alignment: 16,
            },
            entries: entries.clone(),
        };
        let bytes4 = write_full(&bnd4).unwrap();
        let read4 = read_full(&bytes4).unwrap();
        assert_eq!(read4, bnd4);
        assert_eq!(write_full(&read4).unwrap(), bytes4);

        // BXF3 and BXF4
        for kind in [BinderKind::Bxf3, BinderKind::Bxf4] {
            let bxf = Binder {
                meta: BinderMeta {
                    kind,
                    unicode: kind == BinderKind::Bxf4,
                    extended: if kind == BinderKind::Bxf4 { 4 } else { 0 },
                    ..bnd3.meta.clone()
                },
                entries: entries.clone(),
            };
            let (hdr, body) = write_split_full(&bxf).unwrap();
            let parsed = read_split_full(&hdr, &body).unwrap();
            assert_eq!(parsed, bxf);
            let (hdr2, body2) = write_split_full(&parsed).unwrap();
            assert_eq!((hdr2, body2), (hdr, body));
        }
    }
}
