//! TPF texture packs (PC) and their DDS textures, decoded to RGBA at a capped
//! size by picking a small enough mip level. TPF layout follows SoulsFormats
//! (GPL-3.0); block decoding uses `texture2ddecoder`.
#![allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
use anyhow::{Context, Result, bail, ensure};
use veyveytool_formats::reader::Reader;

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
        let x = ((u - u.floor()) * self.width as f32) as u32 % self.width.max(1);
        let y = ((v - v.floor()) * self.height as f32) as u32 % self.height.max(1);
        let i = ((y * self.width + x) * 4) as usize;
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
    let data = if data.starts_with(b"DCX") {
        veyveytool_formats::dcx::decompress(data)?
    } else {
        data.to_vec()
    };
    let r = Reader::new(&data);
    ensure!(data.starts_with(b"TPF\0"), "not a TPF");
    let count = r.u32_at(8)? as usize;
    let platform = r.u8_at(0x0C)?;
    ensure!(platform == 0, "only PC texture packs are supported");
    let encoding = r.u8_at(0x0E)?;
    let mut at = 0x10;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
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
        let name = if encoding == 1 {
            r.utf16_at(name_at).unwrap_or_default()
        } else {
            r.sjis_at(name_at).unwrap_or_default()
        };
        if flags1 >= 2 {
            continue; // DCP_EDGE compressed (console only)
        }
        out.push((name, r.slice(offset, size)?.to_vec()));
    }
    Ok(out)
}

enum Format {
    Bc(u8),
    Rgba8,
    Bgra8,
}

/// Decode a DDS to RGBA, using the first mip level no larger than `max` px.
pub fn decode_dds(name: &str, dds: &[u8], max: u32) -> Result<Texture> {
    let r = Reader::new(dds);
    ensure!(dds.starts_with(b"DDS "), "not a DDS");
    let height = r.u32_at(12)?;
    let width = r.u32_at(16)?;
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
        match format {
            Format::Bc(1) | Format::Bc(4) => (w.div_ceil(4) * h.div_ceil(4) * 8) as usize,
            Format::Bc(_) => (w.div_ceil(4) * h.div_ceil(4) * 16) as usize,
            _ => (w * h * 4) as usize,
        }
    };
    let (mut w, mut h) = (width.max(1), height.max(1));
    let mut offset = data_at;
    let mut level = 0;
    while level + 1 < mips && (w > max || h > max) {
        offset += level_size(w, h);
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        level += 1;
    }
    let size = level_size(w, h);
    let src = dds
        .get(offset..offset + size)
        .context("DDS data truncated")?;
    let mut pixels = vec![0u32; (w.div_ceil(4) * 4 * h.div_ceil(4) * 4) as usize];
    let (pw, ph) = (w as usize, h as usize);
    let mut rgba = vec![0u8; pw * ph * 4];
    match format {
        Format::Bc(n) => {
            let result = match n {
                1 => texture2ddecoder::decode_bc1(src, pw, ph, &mut pixels),
                2 => texture2ddecoder::decode_bc2(src, pw, ph, &mut pixels),
                3 => texture2ddecoder::decode_bc3(src, pw, ph, &mut pixels),
                4 => texture2ddecoder::decode_bc4(src, pw, ph, &mut pixels),
                5 => texture2ddecoder::decode_bc5(src, pw, ph, &mut pixels),
                6 => texture2ddecoder::decode_bc6_unsigned(src, pw, ph, &mut pixels),
                _ => texture2ddecoder::decode_bc7(src, pw, ph, &mut pixels),
            };
            result.map_err(|e| anyhow::anyhow!("decode {name}: {e}"))?;
            for (i, p) in pixels.iter().take(pw * ph).enumerate() {
                let [b, g, r, a] = p.to_le_bytes();
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, a]);
            }
        }
        Format::Rgba8 => rgba.copy_from_slice(&src[..pw * ph * 4]),
        Format::Bgra8 => {
            for (i, px) in src.chunks_exact(4).take(pw * ph).enumerate() {
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
    }
    Ok(Texture {
        name: name.to_owned(),
        width: w,
        height: h,
        rgba,
    })
}

/// The albedo texture of an Elden Ring MATBIN (`MAB\0`): the base name of
/// its first `...AlbedoMap` sampler with a path. Layout follows SoulsFormats.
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

pub fn matbin_albedo(data: &[u8]) -> Option<String> {
    let r = Reader::new(data);
    if !data.starts_with(b"MAB\0") {
        return None;
    }
    let params = r.u32_at(0x1C).ok()? as usize;
    let samplers = r.u32_at(0x20).ok()? as usize;
    let mut at = 0x38 + params * 0x28;
    let mut found = None;
    for _ in 0..samplers.min(64) {
        let kind = r.utf16_at(r.u64_at(at).ok()? as usize).unwrap_or_default();
        let path = r
            .utf16_at(r.u64_at(at + 8).ok()? as usize)
            .unwrap_or_default();
        at += 0x30;
        if kind.contains("AlbedoMap") && !path.is_empty() {
            let base = path.rsplit(['\\', '/']).next().unwrap_or(&path);
            let base = base
                .rsplit_once('.')
                .map(|(b, _)| b)
                .unwrap_or(base)
                .to_lowercase();
            // Prefer the first albedo; `_1`/`_2` samplers are detail layers.
            if (found.is_none() || kind.ends_with("AlbedoMap") || kind.ends_with("AlbedoMap_0"))
                && found.is_none()
            {
                found = Some(base);
            }
        }
    }
    found
}
