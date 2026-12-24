//! Reading the parts that every version of a map file (MSB) has in common.
use anyhow::{Context, Result, ensure};
use veyveytool_formats::reader::find_utf16_nul;

#[inline(always)]
pub(crate) fn u32_at(data: &[u8], at: usize) -> Result<u32> {
    let end = at.checked_add(4).context("MSB offset overflow")?;
    let bytes = data.get(at..end).context("truncated MSB")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[inline(always)]
pub(crate) fn offset(data: &[u8], at: usize, wide: bool) -> Result<usize> {
    let value = if wide {
        let end = at.checked_add(8).context("MSB offset overflow")?;
        let bytes = data.get(at..end).context("truncated MSB")?;
        u64::from_le_bytes(bytes.try_into()?)
    } else {
        u64::from(u32_at(data, at)?)
    };
    let value = usize::try_from(value)?;
    ensure!(value <= data.len(), "MSB offset outside file");
    Ok(value)
}

/// Validates null-terminated MSB string and returns raw bytes (excluding terminator) without allocating.
#[inline]
pub(crate) fn raw_text(data: &[u8], at: usize, wide: bool) -> Result<&[u8]> {
    let tail = data.get(at..).context("MSB string outside file")?;
    if wide {
        let byte_len = find_utf16_nul(tail).context("unterminated MSB string")?;
        Ok(&tail[..byte_len])
    } else {
        let end = memchr::memchr(0, tail).context("unterminated MSB string")?;
        Ok(&tail[..end])
    }
}

#[inline]
pub(crate) fn raw_eq_ascii(raw: &[u8], wide: bool, expected: &[u8]) -> bool {
    if wide {
        raw.len() == expected.len() * 2
            && raw
                .as_chunks::<2>()
                .0
                .iter()
                .zip(expected)
                .all(|(c, &e)| c[1] == 0 && c[0] == e)
    } else {
        raw == expected
    }
}
