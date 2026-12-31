//! Full-metadata PARAM binary table reader and writer for lossless round-trip
//! editing. Binary layout follows SoulsFormats (GPL-3.0).
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use veyveytool_formats::dcx;
use veyveytool_formats::reader::{
    Reader, decode_utf16le, encode_shift_jis, find_utf16_nul, shift_jis,
};

/// Metadata describing a binary `.param` file header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamMeta {
    pub param_type: String,
    /// Padding byte inside fixed 32-byte `param_type` slots (`0x00` or `0x20`).
    #[serde(default)]
    pub param_type_pad: u8,
    pub unk06: u16,
    pub paramdef_data_version: u16,
    pub big_endian: bool,
    pub format2d: u8,
    pub format2e: u8,
    pub paramdef_format_version: u8,
    pub row_size: usize,
}

/// One row of a [`ParamTable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamRow {
    pub id: i32,
    pub name: Option<String>,
    pub data: Vec<u8>,
}

/// Complete parsed `.param` table preserving every header field and row payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamTable {
    pub meta: ParamMeta,
    pub rows: Vec<ParamRow>,
}

impl ParamTable {
    /// Parse a `.param` file (DCX-compressed or plain).
    pub fn parse(data: &[u8]) -> Result<Self> {
        let raw = dcx::decompress_cow(data)?;
        parse_raw(&raw)
    }

    /// Serialize this `.param` table back to uncompressed binary bytes.
    pub fn write(&self) -> Result<Vec<u8>> {
        write_raw(self)
    }
}

fn parse_raw(data: &[u8]) -> Result<ParamTable> {
    ensure!(data.len() >= 0x30, "PARAM too short ({} bytes)", data.len());
    let big_endian = data[0x2C] != 0;
    ensure!(!big_endian, "big-endian PARAMs are not supported");
    let f2d = data[0x2D];
    let f2e = data[0x2E];
    let unicode = f2e & 0x01 != 0;
    let long = f2d & 0x04 != 0;
    let int_data = f2d & 0x01 != 0 && f2d & 0x02 != 0;
    let offset_param_type = f2d & 0x80 != 0;
    let header_len = if long || int_data { 0x40 } else { 0x30 };
    ensure!(data.len() >= header_len, "truncated PARAM header");

    let r = Reader::new(data);
    let strings_offset = r.u32_at(0x00)? as usize;
    let unk06 = r.u16_at(0x06)?;
    let paramdef_data_version = r.u16_at(0x08)?;
    let count = r.u16_at(0x0A)? as usize;
    let paramdef_format_version = data[0x2F];

    let (param_type, param_type_pad) = if offset_param_type {
        let off = r.u64_at(0x10)? as usize;
        let raw = r.cstr_bytes_at(off)?;
        (shift_jis(raw), 0)
    } else {
        let slot = &data[0x0C..0x2C];
        let end = slot.iter().position(|&b| b == 0).unwrap_or(slot.len());
        let pad = slot
            .get(end + 1)
            .copied()
            .filter(|&b| b == b' ')
            .unwrap_or(0);
        let text = String::from_utf8_lossy(&slot[..end]).trim_end().to_owned();
        (text, pad)
    };

    let width = if long { 24 } else { 12 };
    let count = r.table(header_len, count, width)?;
    let table_end = header_len + count * width;

    let mut entries = Vec::with_capacity(count);
    for i in 0..count {
        let at = header_len + i * width;
        let (id, data_off, name_off) = if long {
            (
                r.i32_at(at)?,
                r.u64_at(at + 8)? as usize,
                r.u64_at(at + 16)? as usize,
            )
        } else {
            (
                r.i32_at(at)?,
                r.u32_at(at + 4)? as usize,
                r.u32_at(at + 8)? as usize,
            )
        };
        ensure!(
            data_off >= table_end && data_off <= data.len(),
            "PARAM row {id} offset {data_off:#x} out of bounds"
        );
        entries.push((id, data_off, name_off));
    }

    let row_size = compute_row_size(data, &entries, strings_offset, offset_param_type, &r)?;
    let mut rows = Vec::with_capacity(count);
    for (id, data_off, name_off) in entries {
        let end = data_off
            .checked_add(row_size)
            .filter(|&e| e <= data.len())
            .with_context(|| format!("PARAM row {id} data past EOF"))?;
        let name = if name_off == 0 {
            None
        } else if unicode {
            let bytes = data
                .get(name_off..)
                .with_context(|| format!("PARAM row {id} name offset {name_off:#x} OOB"))?;
            let nul = find_utf16_nul(bytes).unwrap_or(bytes.len() & !1);
            Some(decode_utf16le(&bytes[..nul]))
        } else {
            let raw = r.cstr_bytes_at(name_off)?;
            Some(shift_jis(raw))
        };
        rows.push(ParamRow {
            id,
            name,
            data: data[data_off..end].to_vec(),
        });
    }

    Ok(ParamTable {
        meta: ParamMeta {
            param_type,
            param_type_pad,
            unk06,
            paramdef_data_version,
            big_endian,
            format2d: f2d,
            format2e: f2e,
            paramdef_format_version,
            row_size,
        },
        rows,
    })
}

fn compute_row_size(
    data: &[u8],
    entries: &[(i32, usize, usize)],
    strings_offset: usize,
    offset_param_type: bool,
    r: &Reader<'_>,
) -> Result<usize> {
    match entries {
        [] => Ok(0),
        [(_, first, name_off)] => {
            let type_off = if offset_param_type {
                usize::try_from(r.u64_at(0x10)?).ok()
            } else {
                None
            };
            let end = (*name_off > *first)
                .then_some(*name_off)
                .into_iter()
                .chain((strings_offset > *first).then_some(strings_offset))
                .chain(type_off.filter(|&o| o > *first))
                .filter(|&o| o <= data.len())
                .min()
                .unwrap_or(data.len());
            Ok(end.saturating_sub(*first))
        }
        [(_, first, _), (_, second, _), ..] => {
            if *second > *first {
                Ok(second - first)
            } else {
                bail!("PARAM rows are not ordered by ascending offset")
            }
        }
    }
}

fn write_raw(table: &ParamTable) -> Result<Vec<u8>> {
    let m = &table.meta;
    ensure!(!m.big_endian, "big-endian PARAM writing is not supported");
    let count = table.rows.len();
    ensure!(count <= u16::MAX as usize, "PARAM has over 65535 rows");
    for row in &table.rows {
        ensure!(
            row.data.len() == m.row_size,
            "PARAM row {} has {} bytes (expected {})",
            row.id,
            row.data.len(),
            m.row_size
        );
    }

    let unicode = m.format2e & 0x01 != 0;
    let long = m.format2d & 0x04 != 0;
    let int_data = m.format2d & 0x01 != 0 && m.format2d & 0x02 != 0;
    let offset_param_type = m.format2d & 0x80 != 0;
    let header_len = if long || int_data { 0x40 } else { 0x30 };
    let row_hdr_width = if long { 24 } else { 12 };

    let mut data_offset = header_len + count * row_hdr_width;
    if long {
        let rem = data_offset % 16;
        if rem != 0 {
            data_offset += 16 - rem;
        }
    }

    let param_type_offset = if offset_param_type {
        Some(data_offset + count * m.row_size)
    } else {
        None
    };

    let mut param_type_bytes = Vec::new();
    if offset_param_type {
        param_type_bytes.extend_from_slice(m.param_type.as_bytes());
        param_type_bytes.push(0);
    }
    let strings_start = data_offset + count * m.row_size + param_type_bytes.len();

    let mut strings_buf = Vec::new();
    let mut name_offsets = Vec::with_capacity(count);
    for row in &table.rows {
        match &row.name {
            None => name_offsets.push(0u64),
            Some(name) => {
                name_offsets.push((strings_start + strings_buf.len()) as u64);
                if unicode {
                    for u in name.encode_utf16() {
                        strings_buf.extend_from_slice(&u.to_le_bytes());
                    }
                    strings_buf.extend_from_slice(&[0, 0]);
                } else {
                    strings_buf.extend_from_slice(&encode_shift_jis(name));
                    strings_buf.push(0);
                }
            }
        }
    }

    let mut out = Vec::with_capacity(strings_start + strings_buf.len());
    let strings_u32 = u32::try_from(strings_start).unwrap_or(0);
    out.extend_from_slice(&strings_u32.to_le_bytes());
    let short_data = if long || int_data {
        0u16
    } else {
        u16::try_from(data_offset).unwrap_or(0)
    };
    out.extend_from_slice(&short_data.to_le_bytes());
    out.extend_from_slice(&m.unk06.to_le_bytes());
    out.extend_from_slice(&m.paramdef_data_version.to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());

    if let Some(pt_off) = param_type_offset {
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(pt_off as u64).to_le_bytes());
        out.extend_from_slice(&[0; 20]);
    } else {
        let mut slot = [m.param_type_pad; 32];
        let bytes = m.param_type.as_bytes();
        let n = bytes.len().min(31);
        slot[..n].copy_from_slice(&bytes[..n]);
        slot[n] = 0;
        out.extend_from_slice(&slot);
    }

    out.push(0); // little-endian
    out.push(m.format2d);
    out.push(m.format2e);
    out.push(m.paramdef_format_version);

    if long {
        out.extend_from_slice(&(data_offset as u64).to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
    } else if int_data {
        out.extend_from_slice(&(data_offset as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
    }

    for (i, row) in table.rows.iter().enumerate() {
        let row_data_off = data_offset + i * m.row_size;
        out.extend_from_slice(&row.id.to_le_bytes());
        if long {
            out.extend_from_slice(&0i32.to_le_bytes());
            out.extend_from_slice(&(row_data_off as u64).to_le_bytes());
            out.extend_from_slice(&name_offsets[i].to_le_bytes());
        } else {
            out.extend_from_slice(&(row_data_off as u32).to_le_bytes());
            out.extend_from_slice(&(name_offsets[i] as u32).to_le_bytes());
        }
    }

    if out.len() < data_offset {
        out.resize(data_offset, 0);
    }
    for row in &table.rows {
        out.extend_from_slice(&row.data);
    }
    out.extend_from_slice(&param_type_bytes);
    out.extend_from_slice(&strings_buf);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_ds1_and_er_param_tables() {
        for (format2d, format2e) in [(0x00, 0x00), (0x07, 0x01), (0x87, 0x01)] {
            let table = ParamTable {
                meta: ParamMeta {
                    param_type: "TEST_PARAM_ST".into(),
                    param_type_pad: 0,
                    unk06: 0,
                    paramdef_data_version: 2,
                    big_endian: false,
                    format2d,
                    format2e,
                    paramdef_format_version: 1,
                    row_size: 8,
                },
                rows: vec![
                    ParamRow {
                        id: 10,
                        name: Some("First Row".into()),
                        data: vec![1, 2, 3, 4, 5, 6, 7, 8],
                    },
                    ParamRow {
                        id: 20,
                        name: None,
                        data: vec![9, 10, 11, 12, 13, 14, 15, 16],
                    },
                ],
            };
            let bytes = table.write().unwrap();
            let parsed = ParamTable::parse(&bytes).unwrap();
            assert_eq!(parsed, table, "format2d={format2d:#x}");
            assert_eq!(parsed.write().unwrap(), bytes);
        }
    }
}
