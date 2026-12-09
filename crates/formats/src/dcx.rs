//! DCX/DCP compressed containers. Deflate is decoded with flate2 and Oodle
//! Kraken (KRAK, Sekiro/Elden Ring) with the pure-Rust `oozextract` when the
//! `oodle` feature is on, so no proprietary DLL is needed on any platform.
use crate::reader::Reader;
use anyhow::{Context, Result, bail, ensure};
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

/// Largest decompressed DCX accepted (the biggest real game files are a few hundred MiB).
pub const MAX_DECOMPRESSED: usize = 2 << 30;

/// Capacity to reserve before decoding: the declared size, but never more than a
/// generous compression ratio allows, so a lying header cannot force a huge allocation.
fn reserve(payload: &[u8], expected: usize) -> usize {
    expected.min(payload.len().saturating_mul(64).max(1 << 16))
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
    let end = start.saturating_add(compressed).min(data.len());
    let payload = &data[start.min(data.len())..end];
    ensure!(
        uncompressed <= MAX_DECOMPRESSED,
        "DCX declares {uncompressed} uncompressed bytes (limit {MAX_DECOMPRESSED})"
    );
    match kind.as_str() {
        "DFLT" => inflate(payload, uncompressed),
        "EDGE" => bail!("DCX EDGE (PS3) compression is not supported"),
        "KRAK" => kraken(payload, uncompressed),
        "ZSTD" => zstd(payload, uncompressed),
        other => bail!("unknown DCX compression {other:?}"),
    }
}

fn inflate(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(reserve(payload, expected));
    let limit = expected as u64 + 1;
    // Usually zlib-wrapped (0x78 header); fall back to raw deflate.
    if payload.first() == Some(&0x78) {
        flate2::read::ZlibDecoder::new(payload)
            .take(limit)
            .read_to_end(&mut out)
            .context("inflate DCX payload")?;
    } else {
        flate2::read::DeflateDecoder::new(payload)
            .take(limit)
            .read_to_end(&mut out)
            .context("inflate DCX payload")?;
    }
    ensure!(
        out.len() <= expected,
        "DCX payload inflates past its declared {expected} bytes"
    );
    Ok(out)
}

#[cfg(feature = "zstd")]
fn zstd(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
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
    let mut out = Vec::with_capacity(reserve(payload, expected));
    ruzstd::decoding::StreamingDecoder::new(payload)
        .map_err(|e| anyhow::anyhow!("zstd: {e}"))?
        .take(expected as u64 + 1)
        .read_to_end(&mut out)
        .context("zstd DCX payload")?;
    ensure!(
        out.len() <= expected,
        "DCX payload decompresses past its declared {expected} bytes"
    );
    Ok(out)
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
fn zstd(_payload: &[u8], _expected: usize) -> Result<Vec<u8>> {
    bail!("DCX ZSTD support was compiled out; rebuild with the `zstd` feature")
}

#[cfg(feature = "oodle")]
fn kraken(payload: &[u8], expected: usize) -> Result<Vec<u8>> {
    // Oodle needs the whole output buffer up front. The declared size is capped by
    // MAX_DECOMPRESSED, and the zeroed buffer is only committed as it is written.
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
        let error = zstd(&[0x28, 0xB5, 0x2F, 0xFD, 0x00, 0xF8], 100).unwrap_err();
        assert!(error.to_string().contains("window"), "{error}");
    }
}
