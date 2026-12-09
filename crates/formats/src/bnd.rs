//! BND3 (DeS/DS1/DS2) and BND4 (DS2+/DS3/SDT/ER) binders.
use crate::{dcx, reader::Reader};
use anyhow::{Context, Result, bail, ensure};

#[derive(Clone, Debug)]
pub struct BinderFile {
    pub id: i32,
    /// Full name as stored (often a Windows build path such as `N:\FRPG\...`).
    pub name: String,
    pub data: Vec<u8>,
}

impl BinderFile {
    /// The last path component of the stored name.
    pub fn file_name(&self) -> &str {
        self.name.rsplit(['\\', '/']).next().unwrap_or(&self.name)
    }
}

const BIG_ENDIAN: u8 = 0b0000_0001;
const IDS: u8 = 0b0000_0010;
const NAMES1: u8 = 0b0000_0100;
const NAMES2: u8 = 0b0000_1000;
const LONG_OFFSETS: u8 = 0b0001_0000;
const COMPRESSION: u8 = 0b0010_0000;

fn reverse_bits(byte: u8) -> u8 {
    byte.reverse_bits()
}

fn read_format(raw: u8, bit_big_endian: bool) -> u8 {
    let reverse = bit_big_endian || (raw & 1 != 0 && raw & 0b1000_0000 == 0);
    if reverse { raw } else { reverse_bits(raw) }
}

fn read_file_flags(raw: u8, bit_big_endian: bool) -> u8 {
    if bit_big_endian {
        raw
    } else {
        reverse_bits(raw)
    }
}

/// Read every file of a binder (DCX-compressed or not).
pub fn read(data: &[u8]) -> Result<Vec<BinderFile>> {
    let data = dcx::decompress(data)?;
    if data.starts_with(b"BND3") {
        read_bnd3(&data)
    } else if data.starts_with(b"BND4") {
        read_bnd4(&data)
    } else {
        bail!(
            "not a binder (magic {:?})",
            String::from_utf8_lossy(&data[..4.min(data.len())])
        )
    }
}

fn file_bytes(data: &[u8], offset: u64, size: u64, flags: u8) -> Result<Vec<u8>> {
    let start = usize::try_from(offset)?;
    let end = start
        .checked_add(usize::try_from(size)?)
        .filter(|end| *end <= data.len())
        .with_context(|| format!("binder file at {offset:#x}+{size:#x} is out of bounds"))?;
    let bytes = &data[start..end];
    if flags & 1 != 0 || dcx::is_compressed(bytes) {
        dcx::decompress(bytes)
    } else {
        Ok(bytes.to_vec())
    }
}

/// Read a split binder: a BHF3 header (e.g. a `.chrtpfbhd` inside a DS1
/// chrbnd) whose files live in a separate BDT (`.chrtpfbdt`).
pub fn read_split(header: &[u8], body: &[u8]) -> Result<Vec<BinderFile>> {
    let header = dcx::decompress(header)?;
    if header.starts_with(b"BHF4") {
        // DS3+ split archives (map textures): the BND4 layout, data in the BDT.
        return read_bnd4_from(&header, body, b"BHF4");
    }
    ensure!(header.starts_with(b"BHF3"), "not a BHF3/BHF4 header");
    read_bnd3_from(&header, body, b"BHF3")
}

fn read_bnd3(data: &[u8]) -> Result<Vec<BinderFile>> {
    read_bnd3_from(data, data, b"BND3")
}

fn read_bnd3_from(data: &[u8], body: &[u8], magic: &[u8]) -> Result<Vec<BinderFile>> {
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
    // Each BND3 entry header is at least 16 bytes.
    let mut files = Vec::with_capacity((count as usize).min(r.len().saturating_sub(r.pos()) / 16));
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3)?;
        let compressed_size = r.i32()? as u64;
        let offset = if format & LONG_OFFSETS != 0 {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if format & IDS != 0 { r.i32()? } else { -1 };
        let name = if format & (NAMES1 | NAMES2) != 0 {
            let at = r.u32()? as usize;
            r.sjis_at(at)?
        } else {
            String::new()
        };
        if format & COMPRESSION != 0 {
            r.i32()?;
        }
        files.push(BinderFile {
            id,
            name,
            data: file_bytes(body, offset, compressed_size, flags)?,
        });
    }
    Ok(files)
}

fn read_bnd4(data: &[u8]) -> Result<Vec<BinderFile>> {
    read_bnd4_from(data, data, b"BND4")
}

fn read_bnd4_from(data: &[u8], body: &[u8], magic: &[u8]) -> Result<Vec<BinderFile>> {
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
    // Each BND4 entry header is at least 20 bytes.
    let mut files = Vec::with_capacity((count as usize).min(r.len().saturating_sub(r.pos()) / 20));
    for _ in 0..count {
        let flags = read_file_flags(r.u8()?, bit_big_endian);
        r.skip(3 + 4)?;
        let compressed_size = r.u64()?;
        if format & COMPRESSION != 0 {
            r.u64()?;
        }
        let offset = if format & LONG_OFFSETS != 0 {
            r.u64()?
        } else {
            u64::from(r.u32()?)
        };
        let id = if format & IDS != 0 { r.i32()? } else { -1 };
        let name = if format & (NAMES1 | NAMES2) != 0 {
            let at = r.u32()? as usize;
            if unicode {
                r.utf16_at(at)?
            } else {
                r.sjis_at(at)?
            }
        } else {
            String::new()
        };
        if format == NAMES1 {
            r.skip(8)?;
        }
        files.push(BinderFile {
            id,
            name,
            data: file_bytes(body, offset, compressed_size, flags)?,
        });
    }
    Ok(files)
}
