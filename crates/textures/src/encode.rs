//! Replace the pixels of a PC DDS while retaining the game's header.
use super::{Format, Level, MAX_SIDE, decode_strip, level_within, swap_red_and_blue};
use anyhow::{Result, bail, ensure};
use rayon::prelude::*;
use std::borrow::Cow;
use veyveytool_bc_encode::Format as Bc;
use veyveytool_formats::reader::Reader;

/// Encode straight RGBA8 pixels in the original 2D DDS format. A complete
/// mip chain stays complete on resize, a partial chain keeps its level count.
pub fn encode_like(original_dds: &[u8], width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let r = Reader::new(original_dds);
    let level = level_within(original_dds, u32::MAX)?;
    ensure!(
        r.u32_at(112)? & 0x20_fe00 == 0 && r.u32_at(24)? <= 1,
        "can't replace a cube map or volume with one picture"
    );
    let dxgi = if level.header == 148 {
        ensure!(
            r.u32_at(132)? == 3 && r.u32_at(136)? & 4 == 0 && r.u32_at(140)? == 1,
            "expected a single 2D DDS, not a cube map, volume or array"
        );
        ensure!(
            r.u32_at(144)? & 7 != 2,
            "premultiplied DDS alpha is unsupported"
        );
        r.u32_at(128)?
    } else {
        0
    };
    ensure!(
        !matches!(r.slice(84, 4)?, b"DXT2" | b"DXT4"),
        "premultiplied DDS alpha is unsupported"
    );
    ensure!(
        !matches!(dxgi, 81 | 84),
        "can't encode signed DXGI format {dxgi} from RGBA8"
    );
    let format = match level.format {
        Format::Bc(1) => Some(Bc::Bc1),
        Format::Bc(2) => Some(Bc::Bc2),
        Format::Bc(3) => Some(Bc::Bc3),
        Format::Bc(4) => Some(Bc::Bc4),
        Format::Bc(5) => Some(Bc::Bc5),
        Format::Bc(7) => Some(Bc::Bc7),
        Format::Bc(_) => bail!("can't encode BC6H from RGBA8"),
        _ => None,
    };
    if format.is_none() && dxgi == 0 {
        let masks = [r.u32_at(92)?, r.u32_at(96)?, r.u32_at(100)?];
        ensure!(
            matches!(masks, [0xff, 0xff00, 0xff0000] | [0xff0000, 0xff00, 0xff])
                && matches!(r.u32_at(104)?, 0 | 0xff000000),
            "unsupported DDS channel masks"
        );
    }
    let old_count = r.u32_at(28)?.max(1);
    let count = if old_count > 1 && old_count == level.width.max(level.height).ilog2() + 1 {
        u32::MAX
    } else {
        old_count
    };
    let filter = match format {
        Some(Bc::Bc4) => Filter::Scalar,
        Some(Bc::Bc5) => Filter::NormalXY,
        _ if count > 1
            && !matches!(dxgi, 29 | 72 | 75 | 78 | 91 | 99)
            && looks_like_normals(original_dds, &level)? =>
        {
            Filter::NormalXYZ
        }
        _ => Filter::Color,
    };
    let mut out = original_dds[..level.header].to_vec();
    write_levels(
        &mut out,
        width,
        height,
        rgba,
        count,
        Layout {
            format,
            filter,
            bgra: matches!(level.format, Format::Bgra8),
        },
    )?;
    Ok(out)
}

/// A complete DDS and its TPF format byte when a foreign manifest has no
/// original DDS. Newer packs use UTF-16 names, older ones use Shift JIS.
pub fn encode_for_tpf(
    encoding: u8,
    format: u8,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<(Vec<u8>, u8)> {
    let (bc, byte) = match format {
        36 | 38 => (Bc::Bc7, 38),
        106 | 107 => (Bc::Bc7, format),
        102..=108 => (Bc::Bc7, 102),
        _ if encoding == 1 => (Bc::Bc7, 102),
        _ if rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 255) => (Bc::Bc3, 5),
        _ => (Bc::Bc1, 0),
    };
    let mut out = vec![0; 128];
    out[..4].copy_from_slice(b"DDS ");
    for (offset, value) in [(4, 124u32), (8, 0x81007), (76, 32), (80, 4), (108, 0x1000)] {
        out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    out[84..88].copy_from_slice(match bc {
        Bc::Bc1 => b"DXT1",
        Bc::Bc3 => b"DXT5",
        _ => b"DX10",
    });
    if bc == Bc::Bc7 {
        // BC7_UNORM, TEXTURE2D, no flags, one surface, unknown alpha mode.
        for value in [98u32, 3, 0, 1, 0] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    write_levels(
        &mut out,
        width,
        height,
        rgba,
        u32::MAX,
        Layout {
            format: Some(bc),
            filter: Filter::Color,
            bgra: false,
        },
    )?;
    Ok((out, byte))
}

#[derive(Clone, Copy)]
enum Filter {
    Color,
    Scalar,
    NormalXY,
    NormalXYZ,
}

/// Sample at most 64 blocks of the original. A normal map mostly contains
/// unit vectors on the upper hemisphere, centred around the Z axis.
fn looks_like_normals(dds: &[u8], level: &Level) -> Result<bool> {
    let data = &dds[level.data.clone()];
    let stride = match level.format {
        Format::Bc(1) => 8,
        Format::Bc(_) => 16,
        _ => 4,
    };
    let mut count = 0;
    let mut normals = 0;
    let mut center = [0i32; 3];
    for block in data
        .chunks_exact(stride)
        .step_by((data.len() / stride).div_ceil(64))
    {
        let mut decoded = [0; 64];
        let pixels = match level.format {
            Format::Bc(n) => {
                decode_strip(n, block, 4, 4, &mut decoded)?;
                &decoded[..]
            }
            _ => block,
        };
        for &[r, g, b, _] in pixels.as_chunks::<4>().0 {
            let rgb = if matches!(level.format, Format::Bgra8) {
                [b, g, r]
            } else {
                [r, g, b]
            };
            let [x, y, z] = rgb.map(|c| i32::from(c) * 2 - 255);
            count += 1;
            if z >= 0 && (56000..=74000).contains(&(x * x + y * y + z * z)) {
                normals += 1;
            }
            for (s, c) in center.iter_mut().zip([x, y, z]) {
                *s += c;
            }
        }
    }
    Ok(normals * 10 >= count * 9
        && center[0].abs() < count * 48
        && center[1].abs() < count * 48
        && center[2] > count * 128)
}

struct Layout {
    format: Option<Bc>,
    filter: Filter,
    bgra: bool,
}

fn write_levels(
    out: &mut Vec<u8>,
    width: u32,
    height: u32,
    rgba: &[u8],
    count: u32,
    Layout {
        format,
        filter,
        bgra,
    }: Layout,
) -> Result<()> {
    ensure!(
        (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height),
        "invalid DDS size {width}x{height}"
    );
    ensure!(
        rgba.len() == width as usize * height as usize * 4,
        "expected {width}x{height} RGBA pixels"
    );
    let count = count.min(width.max(height).ilog2() + 1);
    let pitch = format.map_or(width * 4, |bc| {
        width.div_ceil(4) * height.div_ceil(4) * bc.block_bytes() as u32
    });
    let r = Reader::new(out);
    let mut flags = r.u32_at(8)?;
    let mut caps = r.u32_at(108)?;
    let old_count = r.u32_at(28)?;
    if count == 1 && old_count > 1 {
        flags &= !0x20000;
        caps &= !0x400008;
    } else if count > 1 && old_count <= 1 {
        flags |= 0x20000;
        caps |= 0x400008;
    }
    let pitch = if flags & 0x80008 == 0 {
        r.u32_at(20)?
    } else {
        pitch
    };
    for (offset, value) in [
        (8, flags),
        (12, height),
        (16, width),
        (20, pitch),
        (
            28,
            if old_count == 0 && count == 1 {
                0
            } else {
                count
            },
        ),
        (108, caps),
    ] {
        out[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    let (mut w, mut h) = (width, height);
    let mut pixels = Cow::Borrowed(rgba);
    for i in 0..count {
        if i > 0 {
            pixels = Cow::Owned(half(&pixels, w as usize, h as usize, filter));
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
        if let Some(bc) = format {
            bc.encode(w, h, &pixels, out)?;
        } else {
            let at = out.len();
            out.extend_from_slice(&pixels);
            if bgra {
                swap_red_and_blue(&mut out[at..]);
            }
        }
    }
    Ok(())
}

fn linear(v: u8) -> f32 {
    let s = f32::from(v) / 255.;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn srgb(v: f32) -> u8 {
    let s = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (s * 255.).round() as u8
}

fn half(pixels: &[u8], width: usize, height: usize, filter: Filter) -> Vec<u8> {
    let (w, h) = ((width / 2).max(1), (height / 2).max(1));
    let mut out = vec![0; w * h * 4];
    static LINEAR: std::sync::LazyLock<[f32; 256]> =
        std::sync::LazyLock::new(|| std::array::from_fn(|i| linear(i as u8)));
    let linear = &*LINEAR;
    let input = pixels.as_chunks::<4>().0;
    let row = |(y, dst): (usize, &mut [u8])| {
        for (x, p) in dst.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            // Include the last column and row even when a side is odd.
            let mut sum = [0.; 3];
            let mut alpha = 0.;
            let mut weight = 0.;
            let mut n = 0.;
            for sy in y * height / h..(y + 1) * height / h {
                for sx in x * width / w..(x + 1) * width / w {
                    let [r, g, b, a] = input[sy * width + sx];
                    let a = f32::from(a);
                    alpha += a;
                    n += 1.;
                    match filter {
                        Filter::Color => {
                            // Games also store other things than opacity in
                            // alpha, so the colour stays where it's zero.
                            let a = a.max(0.01);
                            weight += a;
                            for (s, c) in sum.iter_mut().zip([r, g, b]) {
                                *s += linear[c as usize] * a;
                            }
                        }
                        Filter::NormalXY => {
                            let [x, y] = [r, g].map(|c| f32::from(c) / 127.5 - 1.);
                            sum[0] += x;
                            sum[1] += y;
                            sum[2] += (1. - x * x - y * y).max(0.).sqrt();
                        }
                        Filter::NormalXYZ => {
                            for (s, c) in sum.iter_mut().zip([r, g, b]) {
                                *s += f32::from(c) / 127.5 - 1.;
                            }
                        }
                        Filter::Scalar => sum[0] += f32::from(r),
                    }
                }
            }
            let rgb = match filter {
                Filter::Color => sum.map(|v| srgb(v / weight)),
                Filter::Scalar => [(sum[0] / n).round() as u8, 0, 0],
                Filter::NormalXY | Filter::NormalXYZ => {
                    let length = sum
                        .iter()
                        .map(|v| v * v)
                        .sum::<f32>()
                        .sqrt()
                        .max(f32::EPSILON);
                    sum.map(|v| ((v / length + 1.) * 127.5).round() as u8)
                }
            };
            p[..3].copy_from_slice(&rgb);
            p[3] = (alpha / n).round() as u8;
        }
    };
    if w * h >= 16384 {
        out.par_chunks_mut(w * 4).enumerate().for_each(row);
    } else {
        out.chunks_mut(w * 4).enumerate().for_each(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{dds_info, decode_dds};

    fn template(cc: &[u8; 4], dxgi: u32, count: u32) -> Vec<u8> {
        let mut dds = vec![0; 148 + 128];
        dds[..4].copy_from_slice(b"DDS ");
        dds[84..88].copy_from_slice(cc);
        for (off, value) in [
            (4, 124),
            (8, 0xa1007),
            (12, 4),
            (16, 4),
            (28, count),
            (76, 32),
            (80, 4),
            (108, 0x401008),
            (128, dxgi),
            (132, 3),
            (140, 1),
        ] {
            dds[off..off + 4].copy_from_slice(&value.to_le_bytes());
        }
        dds
    }

    #[test]
    fn encodes_every_partial_block_and_channel() {
        for (cc, dxgi, bytes, channels) in [
            (b"DXT1", 0, 8, 4),
            (b"DXT3", 0, 16, 4),
            (b"DXT5", 0, 16, 4),
            (b"ATI1", 0, 8, 1),
            (b"ATI2", 0, 16, 2),
            (b"DX10", 99, 16, 4),
        ] {
            let original = template(cc, dxgi, 1);
            let start = if dxgi == 0 { 128 } else { 148 };
            for w in 1u32..=17 {
                for h in 1u32..=17 {
                    let rgba: Vec<_> = (0..w * h)
                        .flat_map(|i| {
                            let v = ((i % w) * 7 + (i / w) * 6) as u8;
                            [v, 255 - v, v, if cc == b"DXT1" { 255 } else { v }]
                        })
                        .collect();
                    let dds = encode_like(&original, w, h, &rgba).unwrap();
                    assert_eq!(
                        dds.len(),
                        start + (w.div_ceil(4) * h.div_ceil(4)) as usize * bytes
                    );
                    assert_eq!(&dds[84..88], cc);
                    let read = decode_dds("gradient", &dds, 17).unwrap();
                    assert_eq!((read.width, read.height), (w, h));
                    for (a, b) in read
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(rgba.as_chunks::<4>().0)
                    {
                        for i in 0..channels {
                            assert!(a[i].abs_diff(b[i]) <= 15, "{cc:?} {w}x{h}: {a:?} {b:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn bc1_has_one_bit_of_alpha() {
        let rgba = [[255, 0, 0, 127], [0, 255, 0, 128]].concat();
        let dds = encode_like(&template(b"DX10", 72, 1), 2, 1, &rgba).unwrap();
        assert_eq!(&dds[128..132], &72u32.to_le_bytes());
        assert_eq!(
            decode_dds("", &dds, 2).unwrap().rgba,
            [0, 0, 0, 0, 0, 255, 0, 255]
        );
    }

    #[test]
    fn resizes_full_and_partial_chains_and_keeps_masks() {
        for (old, new) in [(1, 1), (2, 2), (3, 5)] {
            let mut dds = template(&[0; 4], 0, old);
            for (off, value) in [
                (80, 0x41u32),
                (88, 32),
                (92, 0xff0000),
                (96, 0xff00),
                (100, 0xff),
                (104, 0xff000000),
            ] {
                dds[off..off + 4].copy_from_slice(&value.to_le_bytes());
            }
            let rgba = [230, 7, 10, 255].repeat(17);
            let out = encode_like(&dds, 17, 1, &rgba).unwrap();
            assert_eq!(dds_info(&out).unwrap().mipmaps, new);
            assert_eq!(&out[76..108], &dds[76..108]);
            assert_eq!(&out[128..132], &[10, 7, 230, 255]);
            assert_eq!(decode_dds("", &out, 17).unwrap().rgba, rgba);
        }
    }

    #[test]
    fn filters_in_linear_light_and_normalizes_vectors() {
        let rgba = [[0, 0, 0, 255], [255, 255, 255, 255], [255, 0, 0, 0]].concat();
        assert_eq!(half(&rgba, 3, 1, Filter::Color), [188, 188, 188, 170]);
        let hidden = [90, 120, 200, 0].repeat(4);
        assert_eq!(half(&hidden, 2, 2, Filter::Color), [90, 120, 200, 0]);
        let normals = [[255, 128, 0, 255], [128, 128, 0, 255]].concat();
        let small = half(&normals, 1, 2, Filter::NormalXY);
        assert!(small[0].abs_diff(218) <= 1 && small[2].abs_diff(218) <= 1);
    }

    #[test]
    fn rejects_non_2d_and_unwritable_layouts() {
        for (off, v) in [
            (112, 0x200u32),
            (112, 0x200000),
            (132, 4),
            (136, 4),
            (140, 2),
            (128, 84),
            (128, 95),
            (144, 2),
        ] {
            let mut dds = template(b"DX10", 98, 1);
            dds[off..off + 4].copy_from_slice(&v.to_le_bytes());
            assert!(encode_like(&dds, 1, 1, &[0; 4]).is_err());
        }
        let dds = template(b"DXT5", 0, 1);
        assert!(encode_like(&dds, 0, 1, &[]).is_err());
        assert!(encode_like(&dds, 2, 1, &[0; 4]).is_err());
    }
}
