//! Minimal PE32+ verification and MinGW TLS HIGHLOW relocation fixup for the
//! bundled Windows mod host DLL.
use anyhow::{Context, Result, bail, ensure};

fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(
        b.get(at..at + 2).context("PE truncated")?.try_into()?,
    ))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(
        b.get(at..at + 4).context("PE truncated")?.try_into()?,
    ))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(
        b.get(at..at + 8).context("PE truncated")?.try_into()?,
    ))
}

#[derive(Clone, Copy, Debug)]
struct Section {
    virtual_address: u32,
    virtual_size: u32,
    raw_offset: u32,
    raw_size: u32,
}

fn sections(pe: &[u8]) -> Result<Vec<Section>> {
    ensure!(pe.get(..2) == Some(b"MZ"), "not a PE file");
    let nt = u32_at(pe, 0x3c)? as usize;
    ensure!(pe.get(nt..nt + 4) == Some(b"PE\0\0"), "not a PE file");
    let count = u16_at(pe, nt + 6)? as usize;
    let optional_size = u16_at(pe, nt + 20)? as usize;
    let first = nt + 24 + optional_size;
    (0..count)
        .map(|i| {
            let at = first + i * 40;
            Ok(Section {
                virtual_size: u32_at(pe, at + 8)?,
                virtual_address: u32_at(pe, at + 12)?,
                raw_size: u32_at(pe, at + 16)?,
                raw_offset: u32_at(pe, at + 20)?,
            })
        })
        .collect()
}

fn rva_to_offset(sections: &[Section], rva: u32) -> Result<usize> {
    sections
        .iter()
        .find_map(|s| {
            let inside = rva.checked_sub(s.virtual_address)?;
            (inside < s.raw_size).then(|| s.raw_offset as usize + inside as usize)
        })
        .with_context(|| format!("RVA {rva:#x} is in no section of the file"))
}

pub fn export_rva(pe: &[u8], name: &str) -> Result<u32> {
    let sections = sections(pe)?;
    let nt = u32_at(pe, 0x3c)? as usize;
    let optional = nt + 24;
    ensure!(u16_at(pe, optional)? == 0x20b, "not a 64-bit PE file");
    let export_rva = u32_at(pe, optional + 112)?;
    ensure!(export_rva != 0, "the DLL exports nothing");
    let dir = rva_to_offset(&sections, export_rva)?;
    let functions = rva_to_offset(&sections, u32_at(pe, dir + 28)?)?;
    let names = rva_to_offset(&sections, u32_at(pe, dir + 32)?)?;
    let ordinals = rva_to_offset(&sections, u32_at(pe, dir + 36)?)?;
    for i in 0..u32_at(pe, dir + 24)? as usize {
        let at = rva_to_offset(&sections, u32_at(pe, names + i * 4)?)?;
        let exported = pe.get(at..).context("PE truncated")?;
        let end = exported
            .iter()
            .position(|&b| b == 0)
            .context("unterminated export name")?;
        if &exported[..end] == name.as_bytes() {
            let ordinal = u16_at(pe, ordinals + i * 2)? as usize;
            return u32_at(pe, functions + ordinal * 4);
        }
    }
    bail!("the DLL does not export {name}")
}

fn directory(pe: &[u8], index: usize) -> Result<(u32, usize)> {
    let at = u32_at(pe, 0x3c)? as usize + 24 + 112 + index * 8;
    Ok((u32_at(pe, at)?, u32_at(pe, at + 4)? as usize))
}

fn highlow_relocations(pe: &[u8]) -> Result<Vec<(usize, u32)>> {
    const RELOCATIONS: usize = 5;
    const HIGHLOW: u16 = 3;
    let (rva, size) = directory(pe, RELOCATIONS)?;
    if rva == 0 || size == 0 {
        return Ok(Vec::new());
    }
    let mut at = rva_to_offset(&sections(pe)?, rva)?;
    let end = at + size;
    ensure!(end <= pe.len(), "PE relocations truncated");
    let mut found = Vec::new();
    while at < end {
        let page = u32_at(pe, at)?;
        let len = u32_at(pe, at + 4)? as usize;
        ensure!(len >= 8 && len <= end - at, "Invalid PE relocation block");
        for entry in (at + 8..at + len).step_by(2) {
            let value = u16_at(pe, entry)?;
            if value >> 12 == HIGHLOW {
                found.push((entry, page + u32::from(value & 0xfff)));
            }
        }
        at += len;
    }
    Ok(found)
}

pub fn check_relocations(pe: &[u8]) -> Result<()> {
    ensure!(
        highlow_relocations(pe)?.is_empty(),
        "the linker relocated thread-local offsets (HIGHLOW), so games can't load the DLL"
    );
    Ok(())
}

pub fn drop_tls_relocations(pe: &mut [u8]) -> Result<usize> {
    const TLS: usize = 9;
    let wrong = highlow_relocations(pe)?;
    if wrong.is_empty() {
        return Ok(0);
    }
    let sections = sections(pe)?;
    let (rva, _) = directory(pe, TLS)?;
    ensure!(
        rva != 0,
        "32-bit relocations without thread-local variables"
    );
    let start = u64_at(pe, rva_to_offset(&sections, rva)?)?;
    let base = u64_at(pe, u32_at(pe, 0x3c)? as usize + 24 + 24)?;
    let start = start
        .checked_sub(base)
        .context("Invalid PE TLS directory")?;
    let section = sections
        .iter()
        .find(|s| {
            let size = s.virtual_size.max(s.raw_size);
            start
                .checked_sub(s.virtual_address.into())
                .is_some_and(|at| at < size.into())
        })
        .context("the thread-local variables are in no section")?;
    for (entry, rva) in &wrong {
        let offset = u32_at(pe, rva_to_offset(&sections, *rva)?)?;
        ensure!(
            offset < section.virtual_size.max(section.raw_size),
            "the 32-bit relocation at {rva:#x} isn't for a thread-local variable"
        );
        pe[*entry..entry + 2].fill(0);
    }
    Ok(wrong.len())
}
