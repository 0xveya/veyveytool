//! Full-metadata PC TPF reader/writer and DDS inspection/encoding helpers.
//! Binary layout follows SoulsFormats (GPL-3.0).
use anyhow::{Result, bail, ensure};
use veyveytool_formats::reader::Reader;
use veyveytool_formats::{budget::Budget, dcx};

/// Optional float metadata attached to a TPF texture entry.
#[derive(Clone, Debug, PartialEq)]
pub struct FloatStruct {
    pub unk00: i32,
    pub values: Vec<f32>,
}

/// One texture inside a PC TPF archive with all header fields preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct TpfTexture {
    pub name: String,
    pub format: u8,
    pub tex_type: u8,
    pub mipmaps: u8,
    pub flags1: u8,
    pub float_struct: Option<FloatStruct>,
    pub data: Vec<u8>,
}

/// Full parsed PC TPF archive.
#[derive(Clone, Debug, PartialEq)]
pub struct Tpf {
    pub platform: u8,
    pub flag2: u8,
    pub encoding: u8,
    /// Zero-padding gap between the names table and the first texture's data
    /// (e.g. DSR TPFs reserve `16 * count` zero bytes here; DS2/DS3/ER use `0`).
    pub pre_data_pad: usize,
    pub textures: Vec<TpfTexture>,
}

/// Basic dimensions and format of a DDS header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DdsInfo {
    pub width: u32,
    pub height: u32,
    pub mipmaps: u32,
    pub format: &'static str,
}

/// One texture inside a PC TPF archive with borrowed DDS payload bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct TpfTextureSlice<'a> {
    pub name: String,
    pub format: u8,
    pub tex_type: u8,
    pub mipmaps: u8,
    pub flags1: u8,
    pub float_struct: Option<FloatStruct>,
    pub data: &'a [u8],
}

/// Full parsed PC TPF archive with zero-copy borrowed texture payloads.
#[derive(Clone, Debug, PartialEq)]
pub struct TpfSlice<'a> {
    pub platform: u8,
    pub flag2: u8,
    pub encoding: u8,
    pub pre_data_pad: usize,
    pub textures: Vec<TpfTextureSlice<'a>>,
}

impl TpfSlice<'_> {
    pub fn into_owned(self) -> Tpf {
        Tpf {
            platform: self.platform,
            flag2: self.flag2,
            encoding: self.encoding,
            pre_data_pad: self.pre_data_pad,
            textures: self
                .textures
                .into_iter()
                .map(|t| TpfTexture {
                    name: t.name,
                    format: t.format,
                    tex_type: t.tex_type,
                    mipmaps: t.mipmaps,
                    flags1: t.flags1,
                    float_struct: t.float_struct,
                    data: t.data.to_vec(),
                })
                .collect(),
        }
    }
}

/// Parse an uncompressed PC TPF archive without copying texture payloads.
pub fn read_tpf_slices(raw: &[u8]) -> Result<TpfSlice<'_>> {
    let r = Reader::new(raw);
    ensure!(raw.starts_with(b"TPF\0"), "not a TPF");
    let count = r.table(0x10, r.u32_at(8)? as usize, 20)?;
    let platform = r.u8_at(0x0C)?;
    ensure!(platform == 0, "only PC texture packs are supported");
    let flag2 = r.u8_at(0x0D)?;
    let encoding = r.u8_at(0x0E)?;

    let mut at = 0x10;
    let mut textures = Vec::with_capacity(count);
    let mut names_end = 0usize;
    let mut first_data_off = usize::MAX;
    let budget = Budget::new(dcx::MAX_DECOMPRESSED);
    for _ in 0..count {
        let offset = r.u32_at(at)? as usize;
        let size = r.u32_at(at + 4)? as usize;
        let format = r.u8_at(at + 8)?;
        let tex_type = r.u8_at(at + 9)?;
        let mipmaps = r.u8_at(at + 10)?;
        let flags1 = r.u8_at(at + 11)?;
        let name_at = r.u32_at(at + 12)? as usize;
        let has_float = r.u32_at(at + 16)? == 1;
        at += 20;
        let float_struct = if has_float {
            let unk00 = r.i32_at(at)?;
            let len = r.u32_at(at + 4)? as usize;
            ensure!(len.is_multiple_of(4), "bad TPF float struct length");
            let mut values = Vec::with_capacity(len / 4);
            for i in 0..len / 4 {
                values.push(r.f32_at(at + 8 + i * 4)?);
            }
            at += 8 + len;
            Some(FloatStruct { unk00, values })
        } else {
            None
        };
        let (name, name_bytes) = if encoding == 1 {
            let s = r.utf16_at(name_at)?;
            let len = (s.encode_utf16().count() + 1) * 2;
            (s, len)
        } else {
            let raw_name = r.cstr_bytes_at(name_at)?;
            (
                veyveytool_formats::reader::shift_jis(raw_name),
                raw_name.len() + 1,
            )
        };
        names_end = names_end.max(name_at + name_bytes);
        if size > 0 {
            first_data_off = first_data_off.min(offset);
        }
        let slice = r.slice(offset, size)?;
        budget.take(name.len() + slice.len())?;
        textures.push(TpfTextureSlice {
            name,
            format,
            tex_type,
            mipmaps,
            flags1,
            float_struct,
            data: slice,
        });
    }
    let pre_data_pad = if first_data_off != usize::MAX
        && first_data_off >= names_end
        && raw[names_end..first_data_off].iter().all(|&b| b == 0)
    {
        first_data_off - names_end
    } else {
        0
    };

    Ok(TpfSlice {
        platform,
        flag2,
        encoding,
        pre_data_pad,
        textures,
    })
}

/// Parse a PC TPF archive (DCX-compressed or plain) with full metadata.
pub fn read_tpf_full(data: &[u8]) -> Result<Tpf> {
    let raw = dcx::decompress_cow(data)?;
    read_tpf_slices(&raw).map(TpfSlice::into_owned)
}

/// Serialize a PC [`Tpf`] back into uncompressed binary bytes.
pub fn write_tpf(tpf: &Tpf) -> Result<Vec<u8>> {
    ensure!(tpf.platform == 0, "only PC TPF writing is supported");
    let headers_len: usize = 0x10
        + tpf
            .textures
            .iter()
            .map(|t| {
                20 + t
                    .float_struct
                    .as_ref()
                    .map_or(0, |fs| 8 + fs.values.len() * 4)
            })
            .sum::<usize>();

    let mut names_buf = Vec::new();
    let mut name_offsets = Vec::with_capacity(tpf.textures.len());
    for tex in &tpf.textures {
        name_offsets.push((headers_len + names_buf.len()) as u32);
        if tpf.encoding == 1 {
            for u in tex.name.encode_utf16() {
                names_buf.extend_from_slice(&u.to_le_bytes());
            }
            names_buf.extend_from_slice(&[0, 0]);
        } else {
            let encoded = veyveytool_formats::reader::encode_shift_jis(&tex.name);
            names_buf.extend_from_slice(&encoded);
            names_buf.push(0);
        }
    }

    let pre_data_len = headers_len + names_buf.len() + tpf.pre_data_pad;

    let mut data_buf = Vec::new();
    let mut data_offsets = Vec::with_capacity(tpf.textures.len());
    for tex in &tpf.textures {
        data_offsets.push((pre_data_len + data_buf.len()) as u32);
        data_buf.extend_from_slice(&tex.data);
    }
    let data_size = data_buf.len() as u32;

    let mut out = Vec::with_capacity(pre_data_len + data_buf.len());
    out.extend_from_slice(b"TPF\0");
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&(tpf.textures.len() as u32).to_le_bytes());
    out.push(tpf.platform);
    out.push(tpf.flag2);
    out.push(tpf.encoding);
    out.push(0);

    for (i, tex) in tpf.textures.iter().enumerate() {
        out.extend_from_slice(&data_offsets[i].to_le_bytes());
        out.extend_from_slice(&(tex.data.len() as u32).to_le_bytes());
        out.push(tex.format);
        out.push(tex.tex_type);
        out.push(tex.mipmaps);
        out.push(tex.flags1);
        out.extend_from_slice(&name_offsets[i].to_le_bytes());
        out.extend_from_slice(&u32::from(tex.float_struct.is_some()).to_le_bytes());
        if let Some(fs) = &tex.float_struct {
            out.extend_from_slice(&fs.unk00.to_le_bytes());
            out.extend_from_slice(&((fs.values.len() * 4) as u32).to_le_bytes());
            for &v in &fs.values {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    out.extend_from_slice(&names_buf);
    if tpf.pre_data_pad > 0 {
        out.resize(out.len() + tpf.pre_data_pad, 0);
    }
    out.extend_from_slice(&data_buf);
    Ok(out)
}

/// Inspect a DDS header without decoding pixels.
pub fn dds_info(dds: &[u8]) -> Result<DdsInfo> {
    let r = Reader::new(dds);
    ensure!(dds.starts_with(b"DDS "), "not a DDS");
    let height = r.u32_at(12)?;
    let width = r.u32_at(16)?;
    let mipmaps = r.u32_at(28)?.max(1);
    let pf_flags = r.u32_at(80)?;
    let fourcc = r.slice(84, 4)?;
    let format = match fourcc {
        b"DXT1" => "BC1 (DXT1)",
        b"DXT2" | b"DXT3" => "BC2 (DXT3)",
        b"DXT4" | b"DXT5" => "BC3 (DXT5)",
        b"ATI1" | b"BC4U" => "BC4",
        b"ATI2" | b"BC5U" => "BC5",
        b"DX10" => match r.u32_at(128)? {
            70..=72 => "BC1",
            73..=75 => "BC2",
            76..=78 => "BC3",
            79..=81 => "BC4",
            82..=84 => "BC5",
            94..=96 => "BC6H",
            97..=99 => "BC7",
            27..=29 => "RGBA8",
            87 | 88 | 90 | 91 => "BGRA8",
            _ => "DX10",
        },
        _ if pf_flags & 0x40 != 0 && r.u32_at(88)? == 32 => {
            if r.u32_at(92)? == 0xFF {
                "RGBA8"
            } else {
                "BGRA8"
            }
        }
        other => bail!(
            "unsupported DDS format {:?}",
            String::from_utf8_lossy(other)
        ),
    };
    Ok(DdsInfo {
        width,
        height,
        mipmaps,
        format,
    })
}

/// Encode raw RGBA8 pixels into an uncompressed DX10 `R8G8B8A8_UNORM` DDS file
/// with all smaller sizes, so edited PNG textures can be repacked into a TPF.
pub fn rgba_to_dds(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| anyhow::anyhow!("DDS dimensions overflow"))?;
    ensure!(
        rgba.len() == expected,
        "RGBA buffer length {} does not match {width}x{height}x4",
        rgba.len()
    );
    ensure!(width > 0 && height > 0, "the picture is empty");
    let mipmaps = width.max(height).ilog2() + 1;
    let mut out = vec![0u8; 148];
    out[0..4].copy_from_slice(b"DDS ");
    out[4..8].copy_from_slice(&124u32.to_le_bytes()); // dwSize
    // DDSD_CAPS | DDSD_HEIGHT | DDSD_WIDTH | DDSD_PITCH | DDSD_PIXELFORMAT | DDSD_MIPMAPCOUNT
    out[8..12].copy_from_slice(&0x0002_100Fu32.to_le_bytes());
    out[12..16].copy_from_slice(&height.to_le_bytes());
    out[16..20].copy_from_slice(&width.to_le_bytes());
    out[20..24].copy_from_slice(&(width * 4).to_le_bytes()); // pitch
    out[28..32].copy_from_slice(&mipmaps.to_le_bytes());
    out[76..80].copy_from_slice(&32u32.to_le_bytes()); // ddspf.dwSize
    out[80..84].copy_from_slice(&0x4u32.to_le_bytes()); // DDPF_FOURCC
    out[84..88].copy_from_slice(b"DX10");
    // DDSCAPS_TEXTURE | DDSCAPS_MIPMAP | DDSCAPS_COMPLEX
    out[108..112].copy_from_slice(&0x0040_1008u32.to_le_bytes());
    // DX10 header: DXGI_FORMAT_R8G8B8A8_UNORM (28), D3D10_RESOURCE_DIMENSION_TEXTURE2D (3), arraySize 1
    out[128..132].copy_from_slice(&28u32.to_le_bytes());
    out[132..136].copy_from_slice(&3u32.to_le_bytes());
    out[140..144].copy_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(rgba);
    let mut level = (width as usize, height as usize, rgba.to_vec());
    for _ in 1..mipmaps {
        level = half_size(&level);
        out.extend_from_slice(&level.2);
    }
    Ok(out)
}

/// The next smaller size: the average of every four pixels, weighted by how
/// opaque they are, so the color under see-through pixels doesn't bleed in.
fn half_size((width, height, rgba): &(usize, usize, Vec<u8>)) -> (usize, usize, Vec<u8>) {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut color = [0u32; 3];
            let mut alpha = 0;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (sx, sy) = ((x * 2 + dx).min(width - 1), (y * 2 + dy).min(height - 1));
                let pixel = &rgba[(sy * width + sx) * 4..][..4];
                for (sum, &c) in color.iter_mut().zip(pixel) {
                    *sum += u32::from(c) * (u32::from(pixel[3]) + 1);
                }
                alpha += u32::from(pixel[3]);
            }
            let weight = alpha + 4;
            out.extend(color.map(|sum| ((sum + weight / 2) / weight) as u8));
            out.push(((alpha + 2) / 4) as u8);
        }
    }
    (w, h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_tpf_and_rgba_dds() {
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
        ];
        let dds = rgba_to_dds(2, 2, &rgba).unwrap();
        let info = dds_info(&dds).unwrap();
        assert_eq!((info.width, info.height, info.format), (2, 2, "RGBA8"));
        let decoded = crate::decode_dds("t", &dds, u32::MAX).unwrap();
        assert_eq!(decoded.rgba, rgba);

        let tpf = Tpf {
            platform: 0,
            flag2: 3,
            encoding: 1,
            pre_data_pad: 0,
            textures: vec![
                TpfTexture {
                    name: "tex_a".into(),
                    format: 10,
                    tex_type: 0,
                    mipmaps: 1,
                    flags1: 0,
                    float_struct: None,
                    data: dds.clone(),
                },
                TpfTexture {
                    name: "tex_b".into(),
                    format: 0,
                    tex_type: 0,
                    mipmaps: 1,
                    flags1: 0,
                    float_struct: Some(FloatStruct {
                        unk00: 1,
                        values: vec![0.5, 1.0],
                    }),
                    data: dds,
                },
            ],
        };
        let bytes = write_tpf(&tpf).unwrap();
        let parsed = read_tpf_full(&bytes).unwrap();
        assert_eq!(parsed, tpf);
        assert_eq!(write_tpf(&parsed).unwrap(), bytes);
    }
}
