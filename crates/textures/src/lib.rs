//! TPF texture packs (PC) and their DDS textures, decoded to RGBA at a capped
//! size by picking a small enough mip level. TPF layout follows SoulsFormats
//! (GPL-3.0). BC1 to BC5 have their own decoders in `bc`, BC7 in `bc7`. BC6H uses
//! `bcdec_rs`, because `texture2ddecoder` loses the colours of blocks with
//! 16-bit endpoints.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result, anyhow, bail, ensure};
use rayon::prelude::*;
use veyveytool_formats::reader::{Reader, decode_utf16le, utf16le_contains_ascii};
use veyveytool_formats::{budget::Budget, dcx::MAX_DECOMPRESSED};

#[derive(Clone, Debug)]
pub struct Texture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    /// RGBA8, row-major.
    pub rgba: Vec<u8>,
}

impl Texture {
    /// Nearest-neighbour sample with wrapping UVs.
    #[inline]
    pub fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        let w = self.width;
        let h = self.height;
        let x = (((u - u.floor()) * w as f32) as u32).min(w.saturating_sub(1));
        let y = (((v - v.floor()) * h as f32) as u32).min(h.saturating_sub(1));
        let i = ((y * w + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
}

/// `(name, dds bytes)` of every texture in a TPF.
pub fn tpf(data: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    read_tpf(data, usize::MAX)
}

/// `(name, dds bytes)` of the first supported texture in a TPF.
pub fn tpf_first(data: &[u8]) -> Result<Option<(String, Vec<u8>)>> {
    Ok(read_tpf(data, 1)?.pop())
}

/// `(name, dds bytes)` of every texture in a TPF that isn't compressed, without
/// copying them.
pub fn tpf_slices(data: &[u8]) -> Result<Vec<(String, &[u8])>> {
    tpf_entries(data, usize::MAX)
}

/// The first `limit` supported textures of a TPF, without copying the rest.
fn read_tpf(data: &[u8], limit: usize) -> Result<Vec<(String, Vec<u8>)>> {
    let data = veyveytool_formats::dcx::decompress_cow(data)?;
    let entries = tpf_entries(&data, limit)?;
    Ok(entries.into_iter().map(|(n, d)| (n, d.to_vec())).collect())
}

fn tpf_entries(data: &[u8], limit: usize) -> Result<Vec<(String, &[u8])>> {
    let r = Reader::new(data);
    ensure!(data.starts_with(b"TPF\0"), "not a TPF");
    let count = r.table(0x10, r.u32_at(8)? as usize, 20)?;
    let platform = r.u8_at(0x0C)?;
    ensure!(platform == 0, "only PC texture packs are supported");
    let encoding = r.u8_at(0x0E)?;
    let mut at = 0x10;
    let mut out = Vec::with_capacity(count.min(limit));
    let budget = Budget::new(MAX_DECOMPRESSED);
    for _ in 0..count {
        if out.len() == limit {
            break;
        }
        let offset = r.u32_at(at)? as usize;
        let size = r.u32_at(at + 4)? as usize;
        let flags1 = r.u8_at(at + 11)?;
        let name_at = r.u32_at(at + 12)? as usize;
        let float_struct = r.u32_at(at + 16)? == 1;
        at += 20;
        if float_struct {
            let len = r.u32_at(at + 4)? as usize;
            at += 8 + len;
        }
        if flags1 >= 2 {
            continue; // DCP_EDGE compressed (console only)
        }
        let name = if encoding == 1 {
            r.utf16_at(name_at).unwrap_or_default()
        } else {
            r.sjis_at(name_at).unwrap_or_default()
        };
        budget.take(name.len() + size)?;
        out.push((name, r.slice(offset, size)?));
    }
    Ok(out)
}

#[cfg(target_arch = "x86_64")]
mod bc;
mod bc7;
mod encode;
pub use encode::{encode_for_tpf, encode_like};
mod tpf_io;
pub use tpf_io::{
    DdsInfo, FloatStruct, Tpf, TpfSlice, TpfTexture, TpfTextureSlice, dds_info, read_tpf_full,
    read_tpf_slices, write_tpf,
};

enum Format {
    Bc(u8),
    Rgba8,
    Bgra8,
}

/// As large as Direct3D 11 allows, which also keeps sizes far below `usize`.
const MAX_SIDE: u32 = 16384;

/// Where a DDS keeps one of its mip levels.
struct Level {
    format: Format,
    width: u32,
    height: u32,
    /// Bytes before the first level.
    header: usize,
    data: std::ops::Range<usize>,
}

/// The first mip level no larger than `max` px.
fn level_within(dds: &[u8], max: u32) -> Result<Level> {
    let r = Reader::new(dds);
    ensure!(dds.starts_with(b"DDS "), "not a DDS");
    let height = r.u32_at(12)?;
    let width = r.u32_at(16)?;
    ensure!(
        width <= MAX_SIDE && height <= MAX_SIDE,
        "a DDS of {width}x{height} is too large"
    );
    let mips = r.u32_at(28)?.max(1);
    let pf_flags = r.u32_at(80)?;
    let fourcc = r.slice(84, 4)?;
    let mut data_at = 128;
    let format = match fourcc {
        b"DXT1" => Format::Bc(1),
        b"DXT2" | b"DXT3" => Format::Bc(2),
        b"DXT4" | b"DXT5" => Format::Bc(3),
        b"ATI1" | b"BC4U" => Format::Bc(4),
        b"ATI2" | b"BC5U" => Format::Bc(5),
        b"DX10" => {
            data_at = 148;
            match r.u32_at(128)? {
                70..=72 => Format::Bc(1),
                73..=75 => Format::Bc(2),
                76..=78 => Format::Bc(3),
                79..=81 => Format::Bc(4),
                82..=84 => Format::Bc(5),
                94..=96 => Format::Bc(6),
                97..=99 => Format::Bc(7),
                27..=29 => Format::Rgba8,
                87 | 88 | 90 | 91 => Format::Bgra8,
                other => bail!("unsupported DXGI format {other}"),
            }
        }
        _ if pf_flags & 0x40 != 0 && r.u32_at(88)? == 32 => {
            if r.u32_at(92)? == 0xFF {
                Format::Rgba8
            } else {
                Format::Bgra8
            }
        }
        other => bail!(
            "unsupported DDS format {:?}",
            String::from_utf8_lossy(other)
        ),
    };
    let level_size = |w: u32, h: u32| -> usize {
        let (w, h) = (w as usize, h as usize);
        match format {
            Format::Bc(1) | Format::Bc(4) => w.div_ceil(4) * h.div_ceil(4) * 8,
            Format::Bc(_) => w.div_ceil(4) * h.div_ceil(4) * 16,
            _ => w * h * 4,
        }
    };
    let (mut w, mut h) = (width.max(1), height.max(1));
    let max = max.max(1);
    let mut offset = data_at;
    let mut level = 0;
    while level + 1 < mips && (w > max || h > max) {
        offset += level_size(w, h);
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        level += 1;
    }
    let size = level_size(w, h);
    let data = offset..offset + size;
    ensure!(data.end <= dds.len(), "DDS data truncated");
    Ok(Level {
        format,
        width: w,
        height: h,
        header: data_at,
        data,
    })
}

/// A DDS of only the first mip level no larger than `max` px.
/// [`decode_dds`] with the same `max` gives the same picture for it.
pub fn only_level(dds: &[u8], max: u32) -> Result<Vec<u8>> {
    let level = level_within(dds, max)?;
    let mut out = Vec::with_capacity(level.header + level.data.len());
    out.extend_from_slice(&dds[..level.header]);
    out[12..16].copy_from_slice(&level.height.to_le_bytes());
    out[16..20].copy_from_slice(&level.width.to_le_bytes());
    out[28..32].copy_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&dds[level.data]);
    Ok(out)
}

/// Decode a DDS to RGBA, using the first mip level no larger than `max` px.
pub fn decode_dds(name: &str, dds: &[u8], max: u32) -> Result<Texture> {
    let level = level_within(dds, max)?;
    let src = &dds[level.data];
    let (pw, ph) = (level.width as usize, level.height as usize);
    let rgba = match level.format {
        Format::Bc(n) => decode_blocks(n, src, pw, ph).with_context(|| format!("decode {name}"))?,
        Format::Rgba8 => src.to_vec(),
        Format::Bgra8 => {
            let mut rgba = src.to_vec();
            swap_red_and_blue(&mut rgba);
            rgba
        }
    };
    Ok(Texture {
        name: name.to_owned(),
        width: level.width,
        height: level.height,
        rgba,
    })
}

/// Decodes a block-compressed level to RGBA.
fn decode_blocks(bc: u8, src: &[u8], w: usize, h: usize) -> Result<Vec<u8>> {
    /// Rows of pixels a thread decodes at a time. Smaller pictures aren't worth
    /// waking one.
    const STRIP: usize = 128;
    let mut rgba = vec![0; w * h * 4];
    if w * h <= 512 * STRIP {
        decode_strip(bc, src, w, h, &mut rgba)?;
        return Ok(rgba);
    }
    let block = if matches!(bc, 1 | 4) { 8 } else { 16 };
    rgba.par_chunks_mut(STRIP * w * 4)
        .zip(src.par_chunks(STRIP / 4 * w.div_ceil(4) * block))
        .try_for_each(|(rgba, src)| decode_strip(bc, src, w, rgba.len() / (w * 4), rgba))?;
    Ok(rgba)
}

fn decode_strip(bc: u8, src: &[u8], w: usize, h: usize, rgba: &mut [u8]) -> Result<()> {
    #[cfg(target_arch = "x86_64")]
    if (1..=5).contains(&bc) && is_x86_feature_detected!("ssse3") {
        // SAFETY: SSSE3 was just detected.
        unsafe {
            match bc {
                1 => bc::decode_bc1(src, w, h, rgba),
                2 => bc::decode_bc2(src, w, h, rgba),
                3 => bc::decode_bc3(src, w, h, rgba),
                4 => bc::decode_bc4(src, w, h, rgba),
                _ => bc::decode_bc5(src, w, h, rgba),
            }
        }
        return Ok(());
    }
    if bc == 6 {
        decode_bc6h(src, w, h, rgba);
        return Ok(());
    }
    if bc == 7 {
        bc7::decode(src, w, rgba);
        return Ok(());
    }
    let mut pixels = vec![0u32; w * h];
    match bc {
        1 => texture2ddecoder::decode_bc1a(src, w, h, &mut pixels),
        2 => texture2ddecoder::decode_bc2(src, w, h, &mut pixels),
        3 => texture2ddecoder::decode_bc3(src, w, h, &mut pixels),
        4 => texture2ddecoder::decode_bc4(src, w, h, &mut pixels),
        _ => texture2ddecoder::decode_bc5(src, w, h, &mut pixels),
    }
    .map_err(|e| anyhow!("{e}"))?;
    for (out, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&pixels) {
        *out = pixel.to_le_bytes();
    }
    swap_red_and_blue(rgba);
    Ok(())
}

/// Colours brighter than white become white.
fn decode_bc6h(src: &[u8], w: usize, h: usize, rgba: &mut [u8]) {
    rgba.fill(255);
    let mut block = [0.0f32; 4 * 4 * 3];
    for (i, compressed) in src.as_chunks::<16>().0.iter().enumerate() {
        let (left, top) = (i % w.div_ceil(4) * 4, i / w.div_ceil(4) * 4);
        bcdec_rs::bc6h_float(compressed, &mut block, 4 * 3, false);
        for (row, colours) in block.as_chunks::<{ 4 * 3 }>().0.iter().enumerate() {
            for (column, colour) in colours.as_chunks::<3>().0.iter().enumerate() {
                let (x, y) = (left + column, top + row);
                if x < w && y < h {
                    let at = (y * w + x) * 4;
                    rgba[at..at + 3].copy_from_slice(&colour.map(|c| (c * 255.0) as u8));
                }
            }
        }
    }
}

/// Turns BGRA into RGBA and back.
fn swap_red_and_blue(pixels: &mut [u8]) {
    /// Compiled once per instruction set; the wider ones take 0.4x the time.
    #[inline(always)]
    fn swap(pixels: &mut [u8]) {
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let bgra = u32::from_le_bytes(*pixel);
            let swapped = (bgra & 0xFF00_FF00) | (bgra.rotate_left(16) & 0x00FF_00FF);
            *pixel = swapped.to_le_bytes();
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        #[target_feature(enable = "avx512bw,avx512vl")]
        fn swap_avx512(pixels: &mut [u8]) {
            swap(pixels);
        }
        #[target_feature(enable = "avx2")]
        fn swap_avx2(pixels: &mut [u8]) {
            swap(pixels);
        }
        if is_x86_feature_detected!("avx512bw") && is_x86_feature_detected!("avx512vl") {
            // SAFETY: both features were just detected.
            return unsafe { swap_avx512(pixels) };
        }
        if is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 was just detected.
            return unsafe { swap_avx2(pixels) };
        }
    }
    swap(pixels);
}

/// Every sampler of a MATBIN: `(kind, texture path)`.
pub fn matbin_samplers(data: &[u8]) -> Vec<(String, String)> {
    let r = Reader::new(data);
    let mut out = Vec::new();
    if !data.starts_with(b"MAB\0") {
        return out;
    }
    let (Ok(params), Ok(samplers)) = (r.u32_at(0x1C), r.u32_at(0x20)) else {
        return out;
    };
    let mut at = 0x38 + params as usize * 0x28;
    for _ in 0..(samplers as usize).min(64) {
        let (Ok(k), Ok(p)) = (r.u64_at(at), r.u64_at(at + 8)) else {
            break;
        };
        out.push((
            r.utf16_at(k as usize).unwrap_or_default(),
            r.utf16_at(p as usize).unwrap_or_default(),
        ));
        at += 0x30;
    }
    out
}

/// The albedo texture of an Elden Ring MATBIN (`MAB\0`): the base name of
/// its first `...AlbedoMap` sampler with a path. Layout follows SoulsFormats.
pub fn matbin_albedo(data: &[u8]) -> Option<String> {
    let r = Reader::new(data);
    if !data.starts_with(b"MAB\0") {
        return None;
    }
    let params = r.u32_at(0x1C).ok()? as usize;
    let samplers = r.u32_at(0x20).ok()? as usize;
    let mut at = 0x38 + params * 0x28;
    for _ in 0..samplers.min(64) {
        let k_off = r.u64_at(at).ok()? as usize;
        let p_off = r.u64_at(at + 8).ok()? as usize;
        at += 0x30;
        let Ok(raw_kind) = r.utf16_bytes_at(k_off) else {
            continue;
        };
        if !utf16le_contains_ascii(raw_kind, b"AlbedoMap") {
            continue;
        }
        let Ok(raw_path) = r.utf16_bytes_at(p_off) else {
            continue;
        };
        if raw_path.is_empty() {
            continue;
        }
        let path = decode_utf16le(raw_path);
        let base = path.rsplit(['\\', '/']).next().unwrap_or(&path);
        let base = base
            .rsplit_once('.')
            .map(|(b, _)| b)
            .unwrap_or(base)
            .to_lowercase();
        return Some(base);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dds_fourcc(fourcc: &[u8; 4], w: u32, h: u32, payload: &[u8]) -> Vec<u8> {
        let mut dds = vec![0u8; 128 + payload.len()];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[12..16].copy_from_slice(&h.to_le_bytes());
        dds[16..20].copy_from_slice(&w.to_le_bytes());
        dds[28..32].copy_from_slice(&1u32.to_le_bytes());
        dds[84..88].copy_from_slice(fourcc);
        dds[128..].copy_from_slice(payload);
        dds
    }

    fn make_dds_dx10(dxgi: u32, w: u32, h: u32, payload: &[u8]) -> Vec<u8> {
        let mut dds = vec![0u8; 148 + payload.len()];
        dds[0..4].copy_from_slice(b"DDS ");
        dds[12..16].copy_from_slice(&h.to_le_bytes());
        dds[16..20].copy_from_slice(&w.to_le_bytes());
        dds[28..32].copy_from_slice(&1u32.to_le_bytes());
        dds[84..88].copy_from_slice(b"DX10");
        dds[128..132].copy_from_slice(&dxgi.to_le_bytes());
        dds[148..].copy_from_slice(payload);
        dds
    }

    fn ref_swizzle(pixels: &[u32], count: usize) -> Vec<u8> {
        let mut out = vec![0u8; count * 4];
        for (i, p) in pixels.iter().take(count).enumerate() {
            let [b, g, r, a] = p.to_le_bytes();
            out[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, a]);
        }
        out
    }

    fn synthetic_blocks(count: usize, block_size: usize) -> Vec<u8> {
        // Deterministic pseudo-random blocks covering both q0>q1 / q0<=q1 and a0>a1 / a0<=a1.
        let mut out = vec![0u8; count * block_size];
        let mut state = 0x1234_5678u32;
        for (i, byte) in out.iter_mut().enumerate() {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            *byte = (state >> 24) as u8;
            // Force a mix of equal/less/greater endpoints on block boundaries.
            if (i / block_size).is_multiple_of(3) {
                if i.is_multiple_of(block_size) {
                    *byte = 0x10;
                } else if i % block_size == 1 {
                    *byte = 0xF0;
                }
            }
        }
        out
    }

    #[test]
    fn bc1_through_bc5_are_bit_exact_with_texture2ddecoder() {
        for &(w, h) in &[(16u32, 12u32), (7, 5), (3, 3), (20, 8)] {
            let blocks = (w.div_ceil(4) * h.div_ceil(4)) as usize;
            let (pw, ph) = (w as usize, h as usize);
            let padded = (w.div_ceil(4) * 4 * h.div_ceil(4) * 4) as usize;

            // BC1 (with 1-bit punch-through alpha, matching BC1_UNORM / DXT1a)
            let data8 = synthetic_blocks(blocks, 8);
            let mut ref_px = vec![0u32; padded];
            texture2ddecoder::decode_bc1a(&data8, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc1", &make_dds_fourcc(b"DXT1", w, h, &data8), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC1 {w}x{h}");

            // BC2
            let data16 = synthetic_blocks(blocks, 16);
            ref_px.fill(0);
            texture2ddecoder::decode_bc2(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc2", &make_dds_fourcc(b"DXT3", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC2 {w}x{h}");

            // BC3
            ref_px.fill(0);
            texture2ddecoder::decode_bc3(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc3", &make_dds_fourcc(b"DXT5", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC3 {w}x{h}");

            // BC4
            ref_px.fill(0);
            texture2ddecoder::decode_bc4(&data8, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc4", &make_dds_fourcc(b"ATI1", w, h, &data8), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC4 {w}x{h}");

            // BC5
            ref_px.fill(0);
            texture2ddecoder::decode_bc5(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc5", &make_dds_fourcc(b"ATI2", w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC5 {w}x{h}");

            // BC7
            ref_px.fill(0);
            texture2ddecoder::decode_bc7(&data16, pw, ph, &mut ref_px).unwrap();
            let tex = decode_dds("bc7", &make_dds_dx10(98, w, h, &data16), 1024).unwrap();
            assert_eq!(tex.rgba, ref_swizzle(&ref_px, pw * ph), "BC7 {w}x{h}");
        }
    }

    #[test]
    fn every_bc7_mode_is_bit_exact_with_texture2ddecoder() {
        for mode in 0..=8 {
            let (w, h) = (4 * 32, 4 * 64);
            let mut data = synthetic_blocks(32 * 64, 16);
            for block in data.as_chunks_mut::<16>().0 {
                // As many zeros as the mode's number, then a one.
                block[0] = ((u32::from(block[0]) << 1 | 1) << mode) as u8;
            }
            let mut expected = vec![0u32; w * h];
            texture2ddecoder::decode_bc7(&data, w, h, &mut expected).unwrap();
            let mut rgba = vec![0; w * h * 4];
            bc7::decode(&data, w, &mut rgba);
            assert!(rgba == ref_swizzle(&expected, w * h), "mode {mode}");
        }
    }

    #[test]
    fn big_pictures_are_decoded_in_strips() {
        // Neither side is a multiple of what is decoded at a time.
        let (w, h) = (513, 391);
        let blocks = (w as usize).div_ceil(4) * (h as usize).div_ceil(4);
        for (bc, dxgi, size) in [(1, 71, 8), (3, 77, 16), (7, 98, 16)] {
            let data = synthetic_blocks(blocks, size);
            let tex = decode_dds("t", &make_dds_dx10(dxgi, w, h, &data), 1024).unwrap();
            let mut whole = vec![0; tex.rgba.len()];
            decode_strip(bc, &data, w as usize, h as usize, &mut whole).unwrap();
            assert!(tex.rgba == whole, "BC{bc}");
        }
    }

    #[test]
    fn sizes_the_file_does_not_hold_are_errors() {
        for (w, h) in [
            (u32::MAX, 1),
            (0x8000_0001, 2),
            (16385, 16385),
            (16384, 16384),
        ] {
            for fourcc in [b"DXT1", b"DXT5"] {
                assert!(decode_dds("t", &make_dds_fourcc(fourcc, w, h, &[0; 64]), 4096).is_err());
            }
            let rgba = make_dds_dx10(28, w, h, &[0; 64]);
            assert!(decode_dds("t", &rgba, 4096).is_err());
        }
    }

    #[test]
    fn only_one_level_decodes_to_the_same_picture() {
        // 16x8, 8x4 and 4x2 of BC1.
        let data: Vec<u8> = (0..8 * 8 + 2 * 8 + 8).map(|i| (i * 37) as u8).collect();
        let mut dds = make_dds_fourcc(b"DXT1", 16, 8, &data);
        dds[28..32].copy_from_slice(&3u32.to_le_bytes());
        for (max, size) in [(64, 64), (16, 64), (8, 16), (4, 8), (1, 8)] {
            let small = only_level(&dds, max).unwrap();
            assert_eq!(small.len(), 128 + size, "at {max}");
            let (a, b) = (
                decode_dds("t", &dds, max).unwrap(),
                decode_dds("t", &small, max).unwrap(),
            );
            assert_eq!((a.width, a.height), (b.width, b.height));
            assert_eq!(a.rgba, b.rgba);
        }
        assert!(only_level(&dds[..dds.len() - 1], 4).is_err());
    }

    #[test]
    fn bgra8_is_swizzled_to_rgba() {
        let (w, h) = (19u32, 3u32);
        let mut src = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..(w * h) {
            src.extend_from_slice(&[
                (i * 3) as u8,
                (i * 7 + 1) as u8,
                (i * 11 + 2) as u8,
                (i * 13 + 3) as u8,
            ]);
        }
        let rgba_tex = decode_dds("rgba", &make_dds_dx10(28, w, h, &src), 1024).unwrap();
        assert_eq!(rgba_tex.rgba, src);

        let bgra_tex = decode_dds("bgra", &make_dds_dx10(87, w, h, &src), 1024).unwrap();
        let expected: Vec<u8> = src
            .chunks_exact(4)
            .flat_map(|c| [c[2], c[1], c[0], c[3]])
            .collect();
        assert_eq!(bgra_tex.rgba, expected);
    }

    #[test]
    fn texture_sample_wraps_without_division() {
        let tex = Texture {
            name: "t".into(),
            width: 2,
            height: 2,
            rgba: vec![
                10, 0, 0, 255, 20, 0, 0, 255, // row 0
                30, 0, 0, 255, 40, 0, 0, 255, // row 1
            ],
        };
        assert_eq!(tex.sample(0.1, 0.1), [10, 0, 0, 255]);
        assert_eq!(tex.sample(0.75, 0.1), [20, 0, 0, 255]);
        assert_eq!(tex.sample(1.1, 1.75), [30, 0, 0, 255]);
        assert_eq!(tex.sample(-0.25, -0.25), [40, 0, 0, 255]);
        assert_eq!(tex.sample(0.9999999, 0.9999999), [40, 0, 0, 255]);
    }

    #[test]
    fn matbin_albedo_finds_first_albedo_without_decoding_others() {
        let mut data = vec![0u8; 0x38 + 3 * 0x30];
        data[0..4].copy_from_slice(b"MAB\0");
        data[0x1C..0x20].copy_from_slice(&0u32.to_le_bytes()); // 0 params
        data[0x20..0x24].copy_from_slice(&3u32.to_le_bytes()); // 3 samplers

        let mut push_utf16 = |s: &str| -> u64 {
            let off = data.len() as u64;
            for u in s.encode_utf16() {
                data.extend_from_slice(&u.to_le_bytes());
            }
            data.extend_from_slice(&[0, 0]);
            off
        };

        let k0 = push_utf16("g_NormalMap");
        let p0 = push_utf16("N:\\tex\\c2240_n.tif");
        let k1 = push_utf16("g_DiffuseAlbedoMap");
        let p1 = push_utf16("N:\\tex\\C2240_A.tif");
        let k2 = push_utf16("g_AlbedoMap_1");
        let p2 = push_utf16("N:\\tex\\detail_a.tif");

        for (i, (k, p)) in [(k0, p0), (k1, p1), (k2, p2)].into_iter().enumerate() {
            let at = 0x38 + i * 0x30;
            data[at..at + 8].copy_from_slice(&k.to_le_bytes());
            data[at + 8..at + 16].copy_from_slice(&p.to_le_bytes());
        }

        assert_eq!(matbin_albedo(&data).as_deref(), Some("c2240_a"));
    }

    #[test]
    fn tpf_and_tpf_first_read_uncompressed_and_dcx() {
        let mut buf = vec![0u8; 0x10 + 2 * 20];
        buf[0..4].copy_from_slice(b"TPF\0");
        buf[8..12].copy_from_slice(&2u32.to_le_bytes()); // 2 entries
        buf[0x0C] = 0; // PC
        buf[0x0E] = 0; // Shift-JIS / ASCII

        let n0 = buf.len() as u32;
        buf.extend_from_slice(b"first_tex\0");
        let n1 = buf.len() as u32;
        buf.extend_from_slice(b"second_tex\0");
        let d0 = buf.len() as u32;
        buf.extend_from_slice(b"DDS payload0");
        let d1 = buf.len() as u32;
        buf.extend_from_slice(b"DDS payload1!");

        let write_entry = |b: &mut [u8], idx: usize, off: u32, sz: u32, name: u32| {
            let at = 0x10 + idx * 20;
            b[at..at + 4].copy_from_slice(&off.to_le_bytes());
            b[at + 4..at + 8].copy_from_slice(&sz.to_le_bytes());
            b[at + 12..at + 16].copy_from_slice(&name.to_le_bytes());
        };
        write_entry(&mut buf, 0, d0, 12, n0);
        write_entry(&mut buf, 1, d1, 13, n1);

        let all = tpf(&buf).unwrap();
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].0, "first_tex");
        assert_eq!(all[0].1, b"DDS payload0");
        assert_eq!(all[1].0, "second_tex");
        assert_eq!(all[1].1, b"DDS payload1!");

        let first = tpf_first(&buf).unwrap().unwrap();
        assert_eq!(first.0, "first_tex");
        assert_eq!(first.1, b"DDS payload0");

        let packed = veyveytool_formats::dcx::compress_dflt(&buf);
        let first_dcx = tpf_first(&packed).unwrap().unwrap();
        assert_eq!(first_dcx, first);
    }

    #[test]
    fn bc1_punch_through_alpha_decodes_index_3_as_transparent() {
        // q0 <= q1 selects 1-bit punch-through alpha mode in BC1/DXT1:
        // indices 0, 1, 2 are opaque (a=255) and index 3 is transparent black (0,0,0,0).
        let mut block = [0u8; 8];
        // q0 = 0x001F (blue), q1 = 0xF800 (red) -> q0 <= q1
        block[0..2].copy_from_slice(&0x001Fu16.to_le_bytes());
        block[2..4].copy_from_slice(&0xF800u16.to_le_bytes());
        // Row 0: pixels 0,1,2,3 -> indices 0, 1, 2, 3 = 0b11_10_01_00 = 0xE4
        block[4] = 0xE4;
        block[5] = 0xFF; // all transparent
        block[6] = 0x00; // all c0 (opaque)
        block[7] = 0xE4;
        let tex = decode_dds("dxt1a", &make_dds_fourcc(b"DXT1", 4, 4, &block), 64).unwrap();
        assert_eq!(tex.rgba[3], 255, "index 0 must be opaque");
        assert_eq!(tex.rgba[7], 255, "index 1 must be opaque");
        assert_eq!(tex.rgba[11], 255, "index 2 must be opaque");
        assert_eq!(
            &tex.rgba[12..16],
            &[0, 0, 0, 0],
            "index 3 must be transparent black"
        );
        // Row 1 (bytes 16..32) must be fully transparent.
        assert!(tex.rgba[16..32].iter().all(|&b| b == 0));
    }

    #[test]
    fn bc6h_blocks_with_16_bit_endpoints_keep_their_colour() {
        // Red is 1.0 in half floats (0x3C00 * 64 / 31) and the second endpoint
        // differs by nothing; every pixel but the first takes that one.
        let red = 31711u128;
        let block = 0b01111 | (red & 0x3FF) << 5 | (red >> 10) << 39 | (u128::MAX << 65);
        let dds = make_dds_dx10(95, 4, 4, &block.to_le_bytes());
        let tex = decode_dds("bc6h", &dds, 64).unwrap();
        assert_eq!(tex.rgba, [255, 0, 0, 255].repeat(16));
    }

    #[test]
    fn bc6h_levels_can_end_inside_a_block() {
        let blocks = synthetic_blocks(4, 16);
        let whole = decode_dds("t", &make_dds_dx10(95, 8, 8, &blocks), 64).unwrap();
        let cut = decode_dds("t", &make_dds_dx10(95, 5, 7, &blocks), 64).unwrap();
        for y in 0..7 {
            assert_eq!(cut.rgba[y * 5 * 4..][..20], whole.rgba[y * 8 * 4..][..20]);
        }
    }

    #[test]
    fn textures_with_the_same_name_do_not_multiply_it() {
        let same_names = |count: usize, length: usize| {
            let name = 0x10 + count * 20;
            let mut data = vec![0; name];
            data[..4].copy_from_slice(b"TPF\0");
            data[8..12].copy_from_slice(&(count as u32).to_le_bytes());
            for i in 0..count {
                let at = 0x10 + i * 20 + 12;
                data[at..at + 4].copy_from_slice(&(name as u32).to_le_bytes());
            }
            data.resize(name + length, b'a');
            data.push(0);
            data
        };
        assert_eq!(tpf(&same_names(3, 1000)).unwrap()[2].0.len(), 1000);
        assert!(tpf(&same_names(40_000, 100_000)).is_err());
    }
}
