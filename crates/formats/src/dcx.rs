//! DCX/DCP compressed containers. Deflate is decoded with flate2 and Oodle
//! Kraken (KRAK, Sekiro/Elden Ring) with the pure-Rust `oozextract` when the
//! `oodle` feature is on, so no proprietary DLL is needed on any platform.
use crate::reader::Reader;
use anyhow::{Context, Result, bail};
use std::io::Read;

/// Whether `data` starts with a DCX or DCP header.
pub fn is_compressed(data: &[u8]) -> bool {
    data.starts_with(b"DCX\0") || data.starts_with(b"DCP\0")
}

/// The compression name ("DFLT", "KRAK", ...), if `data` is a DCX/DCP file.
pub fn kind(data: &[u8]) -> Option<String> {
    let at = if data.starts_with(b"DCX\0") {
        0x28
    } else if data.starts_with(b"DCP\0") {
        4
    } else {
        return None;
    };
    data.get(at..at + 4)
        .map(|k| String::from_utf8_lossy(k).into_owned())
}

/// Decompress a DCX/DCP file; other data is returned unchanged.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>> {
    if !is_compressed(data) {
        return Ok(data.to_vec());
    }
    let reader = Reader::big(data);
    let kind = kind(data).unwrap_or_default();
    // Every variant stores its sizes in a DCS chunk and its payload after a
    // DCA chunk whose length field counts the chunk header itself.
    let dcs = find(data, b"DCS\0").context("DCX without a DCS chunk")?;
    let uncompressed = reader.u32_at(dcs + 4)? as usize;
    let compressed = reader.u32_at(dcs + 8)? as usize;
    let dca = find(data, b"DCA\0").context("DCX without a DCA chunk")?;
    let start = dca + reader.u32_at(dca + 4)? as usize;
    let end = (start + compressed).min(data.len());
    let payload = &data[start.min(data.len())..end];
    match kind.as_str() {
        "DFLT" => inflate(payload, uncompressed),
        "EDGE" => bail!("DCX EDGE (PS3) compression is not supported"),
        "KRAK" => kraken(payload, uncompressed),
        "ZSTD" => zstd(payload, uncompressed),
        other => bail!("unknown DCX compression {other:?}"),
    }
}

fn inflate(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    // Usually zlib-wrapped (0x78 header); fall back to raw deflate.
    if payload.first() == Some(&0x78) {
        flate2::read::ZlibDecoder::new(payload)
            .read_to_end(&mut out)
            .context("inflate DCX payload")?;
    } else {
        flate2::read::DeflateDecoder::new(payload)
            .read_to_end(&mut out)
            .context("inflate DCX payload")?;
    }
    Ok(out)
}

#[cfg(feature = "zstd")]
fn zstd(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(expected);
    ruzstd::decoding::StreamingDecoder::new(payload)
        .map_err(|e| anyhow::anyhow!("zstd: {e}"))?
        .read_to_end(&mut out)
        .context("zstd DCX payload")?;
    Ok(out)
}

#[cfg(not(feature = "zstd"))]
fn zstd(_payload: &[u8], _expected: usize) -> Result<Vec<u8>> {
    bail!("DCX ZSTD support was compiled out; rebuild with the `zstd` feature")
}

#[cfg(feature = "oodle")]
fn kraken(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; expected];
    let written = oozextract::Extractor::new()
        .read_from_slice(payload, &mut out)
        .map_err(|e| anyhow::anyhow!("Kraken decompression failed: {e:?}"))?;
    out.truncate(written);
    Ok(out)
}

#[cfg(not(feature = "oodle"))]
fn kraken(_payload: &[u8], _expected: usize) -> Result<Vec<u8>> {
    bail!("DCX KRAK (Oodle) support was compiled out; rebuild with the `oodle` feature")
}

fn find(data: &[u8], needle: &[u8]) -> Option<usize> {
    data.get(..0x100.min(data.len()))?
        .windows(needle.len())
        .position(|w| w == needle)
}

/// Compress `data` as DCX_DFLT_10000_24_9 (DS1/DS2 style), for tests and tools.
pub fn compress_dflt(data: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(data).expect("in-memory write");
    let packed = encoder.finish().expect("in-memory write");
    let mut out = Vec::new();
    let be = |v: u32| v.to_be_bytes();
    out.extend_from_slice(b"DCX\0");
    out.extend_from_slice(&be(0x10000));
    out.extend_from_slice(&be(0x18));
    out.extend_from_slice(&be(0x24));
    out.extend_from_slice(&be(0x24));
    out.extend_from_slice(&be(0x2c));
    out.extend_from_slice(b"DCS\0");
    out.extend_from_slice(&be(data.len() as u32));
    out.extend_from_slice(&be(packed.len() as u32));
    out.extend_from_slice(b"DCP\0DFLT");
    out.extend_from_slice(&be(0x20));
    out.extend_from_slice(&[9, 0, 0, 0]);
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&be(0x00010100));
    out.extend_from_slice(b"DCA\0");
    out.extend_from_slice(&be(8));
    out.extend_from_slice(&packed);
    out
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
    }

    #[test]
    fn passes_through_plain_data() {
        assert_eq!(decompress(b"BND3").unwrap(), b"BND3");
    }
}
