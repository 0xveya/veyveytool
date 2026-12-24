//! Just enough PE parsing: exported symbol RVAs and section headers.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Section {
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

pub const SECTION_EXECUTE: u32 = 0x2000_0000;

/// Section headers of a PE file or mapped image (the headers are the same).
pub fn sections(pe: &[u8]) -> Result<Vec<Section>> {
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
                characteristics: u32_at(pe, at + 36)?,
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

/// The RVA of an exported symbol in a 64-bit PE file on disk.
pub fn export_rva(pe: &[u8], name: &str) -> Result<u32> {
    let sections = sections(pe)?;
    let nt = u32_at(pe, 0x3c)? as usize;
    let optional = nt + 24;
    ensure!(u16_at(pe, optional)? == 0x20b, "not a 64-bit PE file");
    // PE32+ data directory 0 (exports) sits at optional header + 112.
    let export_rva = u32_at(pe, optional + 112)?;
    ensure!(export_rva != 0, "the DLL exports nothing");
    let dir = rva_to_offset(&sections, export_rva)?;
    let functions = rva_to_offset(&sections, u32_at(pe, dir + 28)?)?;
    let names = rva_to_offset(&sections, u32_at(pe, dir + 32)?)?;
    let ordinals = rva_to_offset(&sections, u32_at(pe, dir + 36)?)?;
    for i in 0..u32_at(pe, dir + 24)? as usize {
        let at = rva_to_offset(&sections, u32_at(pe, names + i * 4)?)?;
        let exported = pe.get(at..).context("PE truncated")?;
        let end = (exported.iter())
            .position(|&b| b == 0)
            .context("unterminated export name")?;
        if &exported[..end] == name.as_bytes() {
            let ordinal = u16_at(pe, ordinals + i * 2)? as usize;
            return u32_at(pe, functions + ordinal * 4);
        }
    }
    bail!("the DLL does not export {name}")
}
