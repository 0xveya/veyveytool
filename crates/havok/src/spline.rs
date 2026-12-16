//! `hkaSplineCompressedAnimation` blocks: per-track masks, quantized B-spline
//! control points and static values, decoded once and sampled per frame.
//! Port of SoulsAssetPipeline's SplineCompressedAnimation (GPL-3.0).
use crate::{Bone, Transform};
use anyhow::{Context, Result, bail};
use glam::{Quat, Vec3, Vec4};

const STATIC_X: u8 = 1;
const STATIC_Y: u8 = 2;
const STATIC_Z: u8 = 4;
const STATIC_W: u8 = 8;
const SPLINE_X: u8 = 16;
const SPLINE_Y: u8 = 32;
const SPLINE_Z: u8 = 64;
const SPLINE_W: u8 = 128;
const ANY_SPLINE: u8 = SPLINE_X | SPLINE_Y | SPLINE_Z | SPLINE_W;
const ANY_STATIC: u8 = STATIC_X | STATIC_Y | STATIC_Z | STATIC_W;
const ANY_SPLINE_3: u8 = SPLINE_X | SPLINE_Y | SPLINE_Z;
const ANY_STATIC_3: u8 = STATIC_X | STATIC_Y | STATIC_Z;

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    #[inline]
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let end = self.p.checked_add(n).context("spline data truncated")?;
        let s = self.d.get(self.p..end).context("spline data truncated")?;
        self.p = end;
        Ok(s)
    }
    #[inline]
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    #[inline]
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    #[inline]
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }
    #[inline]
    fn align(&mut self, n: usize) {
        if n > 1 {
            self.p = (self.p + n - 1) & !(n - 1);
        }
    }
}

/// Compact handle into `SplineAnimation`'s flat knot and control-point buffers.
#[derive(Clone, Copy, Debug, Default)]
struct CurveRef {
    knots_off: u32,
    points_off: u32,
    items: u16,
    degree: u8,
}

impl CurveRef {
    #[inline]
    fn points_len(self) -> usize {
        self.items as usize + 1
    }

    #[inline]
    fn knots_len(self) -> usize {
        self.items as usize + self.degree as usize + 2
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Channel3 {
    flags: u8,
    static_vals: [f32; 3],
    curve: CurveRef,
}

#[derive(Clone, Copy, Debug)]
enum Rotation {
    None,
    Static(Quat),
    Spline(CurveRef),
}

#[derive(Clone, Copy, Debug)]
struct Track {
    position: Channel3,
    rotation: Rotation,
    scale: Channel3,
}

#[derive(Clone, Debug)]
pub struct SplineAnimation {
    pub frames: usize,
    pub frames_per_block: usize,
    track_count: usize,
    block_count: usize,
    tracks: Vec<Track>,
    knots: Vec<u8>,
    vec3_points: Vec<Vec4>,
    rot_points: Vec<Vec4>,
}

#[inline]
fn rotation_align(q: u8) -> usize {
    match q {
        0 | 5 => 4,
        2 | 4 => 2,
        _ => 1,
    }
}

#[inline]
fn rotation_byte_size(q: u8) -> Result<usize> {
    Ok(match q {
        0 => 4,
        1 => 5,
        2 => 6,
        5 => 16,
        other => bail!("unsupported rotation quantization {other}"),
    })
}

#[inline]
fn expand_scalar(c: [f32; 3], shift: usize, negative: bool) -> Vec4 {
    let w = 1.0 - c[0] * c[0] - c[1] * c[1] - c[2] * c[2];
    let mut m = if w <= 0.0 { 0.0 } else { w.sqrt() };
    if negative {
        m = -m;
    }
    match shift {
        0 => Vec4::new(m, c[0], c[1], c[2]),
        1 => Vec4::new(c[0], m, c[1], c[2]),
        2 => Vec4::new(c[0], c[1], m, c[2]),
        _ => Vec4::new(c[0], c[1], c[2], m),
    }
}

#[inline]
fn decode_polar32_one(c: u32) -> Vec4 {
    const R_MASK: u32 = (1u32 << 10) - 1;
    const R_FRAC: f32 = 1.0 / R_MASK as f32;
    const PI: f32 = std::f32::consts::PI;
    const PHI_FRAC: f32 = (PI / 2.0) / 511.0;

    let mut rr = ((c >> 18) & R_MASK) as f32 * R_FRAC;
    rr = 1.0 - rr * rr;
    let phi_theta = (c & 0x3FFFF) as f32;
    let mut phi = phi_theta.sqrt().floor();
    let mut theta = 0.0f32;
    if phi > 0.0 {
        theta = (PI / 4.0) * (phi_theta - phi * phi) / phi;
        phi *= PHI_FRAC;
    }
    let mag = (1.0 - rr * rr).max(0.0).sqrt();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let (sin_theta, cos_theta) = theta.sin_cos();
    let mut x = sin_phi * cos_theta * mag;
    let mut y = sin_phi * sin_theta * mag;
    let mut z = cos_phi * mag;
    let mut w = rr;
    if c & 0x1000_0000 != 0 {
        x = -x;
    }
    if c & 0x2000_0000 != 0 {
        y = -y;
    }
    if c & 0x4000_0000 != 0 {
        z = -z;
    }
    if c & 0x8000_0000 != 0 {
        w = -w;
    }
    Vec4::new(x, y, z, w)
}

#[inline]
fn decode_threecomp40_one(b: &[u8; 5]) -> Vec4 {
    const FRAC: f32 = 0.000_345_436_f32;
    let lo = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let hi = b[4] as u32;
    let c0 = ((lo & 0xFFF) as i32 - 2047) as f32 * FRAC;
    let c1 = (((lo >> 12) & 0xFFF) as i32 - 2047) as f32 * FRAC;
    let c2 = ((((lo >> 24) | (hi << 8)) & 0xFFF) as i32 - 2047) as f32 * FRAC;
    let shift = ((hi >> 4) & 3) as usize;
    let negative = ((hi >> 6) & 1) != 0;
    expand_scalar([c0, c1, c2], shift, negative)
}

#[inline]
fn decode_threecomp48_one(b: &[u8; 6]) -> Vec4 {
    const FRAC: f32 = 0.000_043_161_f32;
    let x = u16::from_le_bytes([b[0], b[1]]);
    let y = u16::from_le_bytes([b[2], b[3]]);
    let z = u16::from_le_bytes([b[4], b[5]]);
    let shift = (((y >> 14) & 2) | (x >> 15)) as usize;
    let negative = (z >> 15) != 0;
    let c0 = ((x & 0x7FFF) as i32 - 0x3FFF) as f32 * FRAC;
    let c1 = ((y & 0x7FFF) as i32 - 0x3FFF) as f32 * FRAC;
    let c2 = ((z & 0x7FFF) as i32 - 0x3FFF) as f32 * FRAC;
    expand_scalar([c0, c1, c2], shift, negative)
}

#[inline]
fn decode_uncompressed_one(b: &[u8; 16]) -> Vec4 {
    Vec4::new(
        f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        f32::from_le_bytes([b[8], b[9], b[10], b[11]]),
        f32::from_le_bytes([b[12], b[13], b[14], b[15]]),
    )
}

fn quat_one(r: &mut Reader, q: u8) -> Result<Quat> {
    let v = match q {
        0 => {
            let b: [u8; 4] = r.take(4)?.try_into()?;
            decode_polar32_one(u32::from_le_bytes(b))
        }
        1 => {
            let b: [u8; 5] = r.take(5)?.try_into()?;
            decode_threecomp40_one(&b)
        }
        2 => {
            let b: [u8; 6] = r.take(6)?.try_into()?;
            decode_threecomp48_one(&b)
        }
        5 => {
            let b: [u8; 16] = r.take(16)?.try_into()?;
            decode_uncompressed_one(&b)
        }
        other => bail!("unsupported rotation quantization {other}"),
    };
    Ok(Quat::from_vec4(v))
}

fn decode_quats_bulk(raw: &[u8], count: usize, q: u8, out: &mut Vec<Vec4>) -> Result<()> {
    let base = out.len();
    out.resize(base + count, Vec4::ZERO);
    let dst = &mut out[base..base + count];
    match q {
        0 => decode_polar32_slice(raw, dst),
        1 => decode_threecomp40_slice(raw, dst),
        2 => decode_threecomp48_slice(raw, dst),
        5 => {
            for (d, chunk) in dst.iter_mut().zip(raw.as_chunks::<16>().0) {
                *d = decode_uncompressed_one(chunk);
            }
        }
        other => bail!("unsupported rotation quantization {other}"),
    }
    Ok(())
}

fn decode_threecomp40_slice(raw: &[u8], dst: &mut [Vec4]) {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    {
        if dst.len() >= 8 {
            // SAFETY: AVX2 enabled at compile time; `raw.len() >= dst.len() * 5`.
            unsafe {
                decode_threecomp40_avx2(raw, dst);
            }
            return;
        }
        if dst.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `raw.len() >= dst.len() * 5`.
            unsafe {
                decode_threecomp40_sse2(raw, dst);
            }
            return;
        }
    }
    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
    {
        if dst.len() >= 8 && is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime; `raw.len() >= dst.len() * 5`.
            unsafe {
                decode_threecomp40_avx2(raw, dst);
            }
            return;
        }
        if dst.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `raw.len() >= dst.len() * 5`.
            unsafe {
                decode_threecomp40_sse2(raw, dst);
            }
            return;
        }
    }
    decode_threecomp40_scalar(raw, dst);
}

#[inline]
fn decode_threecomp40_scalar(raw: &[u8], dst: &mut [Vec4]) {
    for (d, chunk) in dst.iter_mut().zip(raw.as_chunks::<5>().0) {
        *d = decode_threecomp40_one(chunk);
    }
}

fn decode_threecomp48_slice(raw: &[u8], dst: &mut [Vec4]) {
    #[cfg(all(target_arch = "x86_64", target_feature = "avx2"))]
    {
        if dst.len() >= 8 {
            // SAFETY: AVX2 enabled at compile time; `raw.len() >= dst.len() * 6`.
            unsafe {
                decode_threecomp48_avx2(raw, dst);
            }
            return;
        }
        if dst.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `raw.len() >= dst.len() * 6`.
            unsafe {
                decode_threecomp48_sse2(raw, dst);
            }
            return;
        }
    }
    #[cfg(all(target_arch = "x86_64", not(target_feature = "avx2")))]
    {
        if dst.len() >= 8 && is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime; `raw.len() >= dst.len() * 6`.
            unsafe {
                decode_threecomp48_avx2(raw, dst);
            }
            return;
        }
        if dst.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `raw.len() >= dst.len() * 6`.
            unsafe {
                decode_threecomp48_sse2(raw, dst);
            }
            return;
        }
    }
    decode_threecomp48_scalar(raw, dst);
}

#[inline]
fn decode_threecomp48_scalar(raw: &[u8], dst: &mut [Vec4]) {
    for (d, chunk) in dst.iter_mut().zip(raw.as_chunks::<6>().0) {
        *d = decode_threecomp48_one(chunk);
    }
}

fn decode_polar32_slice(raw: &[u8], dst: &mut [Vec4]) {
    #[cfg(target_arch = "x86_64")]
    {
        if dst.len() >= 8 && is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 support verified at runtime; `raw.len() >= dst.len() * 4`.
            unsafe {
                decode_polar32_avx2(raw, dst);
            }
            return;
        }
        if dst.len() >= 4 {
            // SAFETY: SSE2 is baseline on x86_64; `raw.len() >= dst.len() * 4`.
            unsafe {
                decode_polar32_sse2(raw, dst);
            }
            return;
        }
    }
    decode_polar32_scalar(raw, dst);
}

#[inline]
fn decode_polar32_scalar(raw: &[u8], dst: &mut [Vec4]) {
    for (d, chunk) in dst.iter_mut().zip(raw.as_chunks::<4>().0) {
        *d = decode_polar32_one(u32::from_le_bytes(*chunk));
    }
}

#[cfg(target_arch = "x86_64")]
mod simd_x86;

#[cfg(target_arch = "x86_64")]
use simd_x86::*;

fn read_header(r: &mut Reader, knots_buf: &mut Vec<u8>) -> Result<(u16, u8, u32)> {
    let items = r.u16()?;
    let degree = r.u8()?;
    let klen = items as usize + degree as usize + 2;
    let ks = r.take(klen)?;
    let knots_off = knots_buf.len() as u32;
    knots_buf.extend_from_slice(ks);
    Ok((items, degree, knots_off))
}

fn channel3(
    r: &mut Reader,
    flags: u8,
    quant: u8,
    knots_buf: &mut Vec<u8>,
    points_buf: &mut Vec<Vec4>,
) -> Result<Channel3> {
    let mut ch = Channel3 {
        flags,
        static_vals: [0.0; 3],
        curve: CurveRef::default(),
    };
    let splined = flags & ANY_SPLINE_3;
    if splined != 0 {
        let (items, degree, knots_off) = read_header(r, knots_buf)?;
        r.align(4);
        let inv_scale = if quant == 0 {
            1.0 / 255.0
        } else {
            1.0 / 65535.0
        };
        let mut lo = [0.0f32; 3];
        let mut scale = [0.0f32; 3];
        for axis in 0..3 {
            if flags & (SPLINE_X << axis) != 0 {
                let min = r.f32()?;
                let max = r.f32()?;
                lo[axis] = min;
                scale[axis] = (max - min) * inv_scale;
            } else if flags & (STATIC_X << axis) != 0 {
                ch.static_vals[axis] = r.f32()?;
            }
        }
        let count = items as usize + 1;
        let points_off = points_buf.len() as u32;
        let active_axes = (splined >> 4).count_ones() as usize;
        let elem_bytes = if quant == 0 { 1 } else { 2 };
        let raw = r.take(count * active_axes * elem_bytes)?;

        if splined == ANY_SPLINE_3 {
            let base = points_buf.len();
            points_buf.resize(base + count, Vec4::ZERO);
            let dst = &mut points_buf[base..base + count];
            #[cfg(target_arch = "x86_64")]
            {
                if quant == 0 {
                    // SAFETY: SSE2 is baseline on x86_64; `raw.len() == count * 3`.
                    unsafe { decode_vec3_u8_sse2(raw, lo, scale, dst) };
                } else {
                    // SAFETY: SSE2 is baseline on x86_64; `raw.len() == count * 6`.
                    unsafe { decode_vec3_u16_sse2(raw, lo, scale, dst) };
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                if quant == 0 {
                    for (d, c) in dst.iter_mut().zip(raw.as_chunks::<3>().0) {
                        *d = Vec4::new(
                            lo[0] + scale[0] * c[0] as f32,
                            lo[1] + scale[1] * c[1] as f32,
                            lo[2] + scale[2] * c[2] as f32,
                            0.0,
                        );
                    }
                } else {
                    for (d, c) in dst.iter_mut().zip(raw.as_chunks::<6>().0) {
                        *d = Vec4::new(
                            lo[0] + scale[0] * u16::from_le_bytes([c[0], c[1]]) as f32,
                            lo[1] + scale[1] * u16::from_le_bytes([c[2], c[3]]) as f32,
                            lo[2] + scale[2] * u16::from_le_bytes([c[4], c[5]]) as f32,
                            0.0,
                        );
                    }
                }
            }
        } else {
            points_buf.reserve(count);
            let mut off = 0usize;
            let sx = flags & SPLINE_X != 0;
            let sy = flags & SPLINE_Y != 0;
            let sz = flags & SPLINE_Z != 0;
            if quant == 0 {
                for _ in 0..count {
                    let x = if sx {
                        let v = raw[off] as f32;
                        off += 1;
                        lo[0] + scale[0] * v
                    } else {
                        0.0
                    };
                    let y = if sy {
                        let v = raw[off] as f32;
                        off += 1;
                        lo[1] + scale[1] * v
                    } else {
                        0.0
                    };
                    let z = if sz {
                        let v = raw[off] as f32;
                        off += 1;
                        lo[2] + scale[2] * v
                    } else {
                        0.0
                    };
                    points_buf.push(Vec4::new(x, y, z, 0.0));
                }
            } else {
                for _ in 0..count {
                    let x = if sx {
                        let v = u16::from_le_bytes([raw[off], raw[off + 1]]) as f32;
                        off += 2;
                        lo[0] + scale[0] * v
                    } else {
                        0.0
                    };
                    let y = if sy {
                        let v = u16::from_le_bytes([raw[off], raw[off + 1]]) as f32;
                        off += 2;
                        lo[1] + scale[1] * v
                    } else {
                        0.0
                    };
                    let z = if sz {
                        let v = u16::from_le_bytes([raw[off], raw[off + 1]]) as f32;
                        off += 2;
                        lo[2] + scale[2] * v
                    } else {
                        0.0
                    };
                    points_buf.push(Vec4::new(x, y, z, 0.0));
                }
            }
        }
        ch.curve = CurveRef {
            knots_off,
            points_off,
            items,
            degree,
        };
    } else if flags & ANY_STATIC_3 != 0 {
        for axis in 0..3 {
            if flags & (STATIC_X << axis) != 0 {
                ch.static_vals[axis] = r.f32()?;
            }
        }
    }
    Ok(ch)
}

#[inline(always)]
fn span(degree: usize, frame: f32, n: usize, knots: &[u8]) -> usize {
    if n == 0 || knots.len() <= n || frame >= knots[n] as f32 {
        return n.saturating_sub(1);
    }
    if degree >= n || frame < knots[degree] as f32 {
        return degree;
    }
    let range_len = n - degree;
    // Only pay the SIMD call overhead for medium knot tables; small ones binary-search in registers.
    if range_len > 32 && range_len <= 128 {
        let target = frame.floor() as u8;
        let slice = &knots[degree..n];
        let c = count_le_u8(slice, target);
        return degree + c.saturating_sub(1);
    }
    span_binary(degree, frame, n, knots)
}

#[inline]
fn count_le_u8(slice: &[u8], target: u8) -> usize {
    #[cfg(target_arch = "x86_64")]
    {
        if slice.len() >= 32 && is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified at runtime.
            return unsafe { count_le_u8_avx2(slice, target) };
        }
        if slice.len() >= 16 {
            // SAFETY: SSE2 is baseline on x86_64.
            return unsafe { count_le_u8_sse2(slice, target) };
        }
    }
    let mut c = 0usize;
    for &k in slice {
        c += usize::from(k <= target);
    }
    c
}

#[inline]
fn span_binary(degree: usize, frame: f32, n: usize, knots: &[u8]) -> usize {
    if n == 0 || knots.len() <= n || frame >= knots[n] as f32 {
        return n.saturating_sub(1);
    }
    let (mut low, mut high) = (degree, n);
    let mut mid = (low + high) / 2;
    for _ in 0..64 {
        if mid + 1 >= knots.len() {
            break;
        }
        if frame < knots[mid] as f32 {
            high = mid;
        } else if frame >= knots[mid + 1] as f32 {
            low = mid;
        } else {
            break;
        }
        mid = (low + high) / 2;
    }
    mid
}

#[inline]
fn basis(span: usize, degree: usize, frame: f32, knots: &[u8]) -> [f32; 5] {
    let mut n = [1.0f32, 0.0, 0.0, 0.0, 0.0];
    let deg = degree.min(4);
    for i in 1..=deg {
        for j in (0..i).rev() {
            let lo = knots.get(span.wrapping_sub(j)).copied().unwrap_or(0) as f32;
            let hi = knots.get(span + i - j).copied().unwrap_or(0) as f32;
            let a = if hi > lo {
                (frame - lo) / (hi - lo)
            } else {
                0.0
            };
            let tmp = n[j] * a;
            n[j + 1] += n[j] - tmp;
            n[j] = tmp;
        }
    }
    n
}

#[inline(always)]
fn eval_vec4(curve: CurveRef, frame: f32, knots: &[u8], points: &[Vec4]) -> Vec4 {
    let p_start = curve.points_off as usize;
    let p_len = curve.points_len();
    let pts = &points[p_start..p_start + p_len];
    if p_len == 1 {
        return pts[0];
    }
    let k_start = curve.knots_off as usize;
    let ks = &knots[k_start..k_start + curve.knots_len()];
    let deg = curve.degree as usize;
    let s = span(deg, frame, p_len, ks);
    // Specialized unrolled fast paths for cubic (degree 3, ~99% of Havok curves) & linear (degree 1).
    if deg == 3 && s >= 3 && s < p_len && s + 3 < ks.len() {
        let km2 = ks[s - 2] as f32;
        let km1 = ks[s - 1] as f32;
        let k0 = ks[s] as f32;
        let k1 = ks[s + 1] as f32;
        let k2 = ks[s + 2] as f32;
        let k3 = ks[s + 3] as f32;

        // i = 1
        let a10 = if k1 > k0 {
            (frame - k0) / (k1 - k0)
        } else {
            0.0
        };
        let n1 = 1.0 - a10;
        let n0 = a10;

        // i = 2
        let a21 = if k1 > km1 {
            (frame - km1) / (k1 - km1)
        } else {
            0.0
        };
        let t21 = n1 * a21;
        let n2 = n1 - t21;
        let a20 = if k2 > k0 {
            (frame - k0) / (k2 - k0)
        } else {
            0.0
        };
        let t20 = n0 * a20;
        let n1 = t21 + (n0 - t20);
        let n0 = t20;

        // i = 3
        let a32 = if k1 > km2 {
            (frame - km2) / (k1 - km2)
        } else {
            0.0
        };
        let t32 = n2 * a32;
        let n3 = n2 - t32;
        let a31 = if k2 > km1 {
            (frame - km1) / (k2 - km1)
        } else {
            0.0
        };
        let t31 = n1 * a31;
        let n2 = t32 + (n1 - t31);
        let a30 = if k3 > k0 {
            (frame - k0) / (k3 - k0)
        } else {
            0.0
        };
        let t30 = n0 * a30;
        let n1 = t31 + (n0 - t30);
        let n0 = t30;

        return pts[s] * n0 + pts[s - 1] * n1 + pts[s - 2] * n2 + pts[s - 3] * n3;
    }
    if deg == 1 && s >= 1 && s < p_len && s + 1 < ks.len() {
        let k0 = ks[s] as f32;
        let k1 = ks[s + 1] as f32;
        let a = if k1 > k0 {
            (frame - k0) / (k1 - k0)
        } else {
            0.0
        };
        return pts[s] * a + pts[s - 1] * (1.0 - a);
    }
    let n = basis(s, deg, frame, ks);
    let count = deg.min(4) + 1;
    let mut out = Vec4::ZERO;
    if s + 1 >= count && s < p_len {
        for i in 0..count {
            out += pts[s - i] * n[i];
        }
    } else {
        for i in 0..count {
            if let Some(p) = s.checked_sub(i).and_then(|k| pts.get(k)) {
                out += *p * n[i];
            }
        }
    }
    out
}

impl Channel3 {
    #[inline]
    fn sample(&self, frame: f32, default: Vec3, knots: &[u8], points: &[Vec4]) -> Vec3 {
        let splined = self.flags & ANY_SPLINE_3;
        if splined == 0 {
            if self.flags & ANY_STATIC_3 == 0 {
                return default;
            }
            return Vec3::new(
                if self.flags & STATIC_X != 0 {
                    self.static_vals[0]
                } else {
                    default.x
                },
                if self.flags & STATIC_Y != 0 {
                    self.static_vals[1]
                } else {
                    default.y
                },
                if self.flags & STATIC_Z != 0 {
                    self.static_vals[2]
                } else {
                    default.z
                },
            );
        }
        let p = eval_vec4(self.curve, frame, knots, points);
        if splined == ANY_SPLINE_3 {
            return p.truncate();
        }
        Vec3::new(
            if self.flags & SPLINE_X != 0 {
                p.x
            } else if self.flags & STATIC_X != 0 {
                self.static_vals[0]
            } else {
                default.x
            },
            if self.flags & SPLINE_Y != 0 {
                p.y
            } else if self.flags & STATIC_Y != 0 {
                self.static_vals[1]
            } else {
                default.y
            },
            if self.flags & SPLINE_Z != 0 {
                p.z
            } else if self.flags & STATIC_Z != 0 {
                self.static_vals[2]
            } else {
                default.z
            },
        )
    }
}

impl SplineAnimation {
    pub fn parse(
        data: &[u8],
        tracks: usize,
        blocks: usize,
        block_offsets: &[u32],
        frames: usize,
        frames_per_block: usize,
    ) -> Result<Self> {
        let mut flat_tracks = Vec::with_capacity(blocks.saturating_mul(tracks));
        let mut knots = Vec::with_capacity(data.len() / 8);
        let mut vec3_points = Vec::with_capacity(data.len() / 16);
        let mut rot_points = Vec::with_capacity(data.len() / 8);

        let mut r = Reader { d: data, p: 0 };
        for b in 0..blocks {
            if let Some(off) = block_offsets.get(b) {
                r.p = *off as usize;
            }
            let masks_bytes = r.take(tracks * 4)?;
            r.align(4);
            for m in masks_bytes.as_chunks::<4>().0 {
                let pos_q = m[0] & 3;
                let rot_q = (m[0] >> 2) & 0xF;
                let scale_q = (m[0] >> 6) & 3;
                let position = channel3(&mut r, m[1], pos_q, &mut knots, &mut vec3_points)?;
                r.align(4);
                let rotation = if m[2] & ANY_SPLINE != 0 {
                    let (items, degree, knots_off) = read_header(&mut r, &mut knots)?;
                    r.align(rotation_align(rot_q));
                    let count = items as usize + 1;
                    let stride = rotation_byte_size(rot_q)?;
                    let raw = r.take(count * stride)?;
                    let points_off = rot_points.len() as u32;
                    decode_quats_bulk(raw, count, rot_q, &mut rot_points)?;
                    Rotation::Spline(CurveRef {
                        knots_off,
                        points_off,
                        items,
                        degree,
                    })
                } else if m[2] & ANY_STATIC != 0 {
                    r.align(rotation_align(rot_q));
                    Rotation::Static(quat_one(&mut r, rot_q)?)
                } else {
                    Rotation::None
                };
                r.align(4);
                let scale = channel3(&mut r, m[3], scale_q, &mut knots, &mut vec3_points)?;
                r.align(4);
                flat_tracks.push(Track {
                    position,
                    rotation,
                    scale,
                });
            }
            r.align(16);
        }
        Ok(Self {
            frames,
            frames_per_block: frames_per_block.max(2),
            track_count: tracks,
            block_count: blocks,
            tracks: flat_tracks,
            knots,
            vec3_points,
            rot_points,
        })
    }

    #[inline]
    fn block_slice(&self, frame: f32) -> (f32, &[Track]) {
        if self.block_count == 0 || self.track_count == 0 {
            return (0.0, &[]);
        }
        let last = self.frames.saturating_sub(1) as f32;
        let frame = frame.clamp(0.0, last);
        let per = (self.frames_per_block - 1) as f32;
        let block = ((frame / per) as usize).min(self.block_count - 1);
        let local = frame - block as f32 * per;
        let start = block * self.track_count;
        (local, &self.tracks[start..start + self.track_count])
    }

    #[inline]
    fn sample_track(&self, t: &Track, local: f32, default_scale: Vec3) -> Transform {
        let rotation = match t.rotation {
            Rotation::None => Quat::IDENTITY,
            Rotation::Static(q) => q,
            Rotation::Spline(c) => {
                let v = eval_vec4(c, local, &self.knots, &self.rot_points);
                let q = Quat::from_vec4(v);
                if q.length_squared() > 1e-8 {
                    q.normalize()
                } else {
                    Quat::IDENTITY
                }
            }
        };
        Transform {
            translation: t
                .position
                .sample(local, Vec3::ZERO, &self.knots, &self.vec3_points),
            rotation,
            scale: t
                .scale
                .sample(local, default_scale, &self.knots, &self.vec3_points),
        }
    }

    /// Track transforms at a (fractional) frame; missing scales use `reference`.
    pub fn sample(&self, frame: f32, reference: &dyn Fn(usize) -> Transform) -> Vec<Transform> {
        let (local, tracks) = self.block_slice(frame);
        let mut out = Vec::with_capacity(tracks.len());
        for (i, t) in tracks.iter().enumerate() {
            let base = reference(i);
            out.push(self.sample_track(t, local, base.scale));
        }
        out
    }

    /// Sample directly into `out` (indexed by `map`, or identity when `map` is empty),
    /// with zero temporary heap allocations.
    pub fn sample_into(&self, frame: f32, out: &mut [Transform], map: &[i16], reference: &[Bone]) {
        self.sample_into_impl(frame, out, map, reference, false);
    }

    pub(crate) fn sample_into_impl(
        &self,
        frame: f32,
        out: &mut [Transform],
        map: &[i16],
        reference: &[Bone],
        additive: bool,
    ) {
        let (local, tracks) = self.block_slice(frame);
        let identity_map = map.is_empty();
        for (i, tr) in tracks.iter().enumerate() {
            let bone = if identity_map {
                i
            } else {
                let Some(&mapped) = map.get(i) else {
                    continue;
                };
                let Ok(b) = usize::try_from(mapped) else {
                    continue;
                };
                b
            };
            let Some(slot) = out.get_mut(bone) else {
                continue;
            };
            let default_scale = reference.get(bone).map_or(Vec3::ONE, |b| b.reference.scale);
            let t = self.sample_track(tr, local, default_scale);
            if additive {
                *slot = Transform {
                    translation: slot.translation + t.translation,
                    rotation: (slot.rotation * t.rotation).normalize(),
                    scale: slot.scale * t.scale,
                };
            } else {
                *slot = t;
            }
        }
    }
}

#[cfg(test)]
mod tests;
