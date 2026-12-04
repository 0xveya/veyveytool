//! `hkaSplineCompressedAnimation` blocks: per-track masks, quantized B-spline
//! control points and static values, decoded once and sampled per frame.
//! Port of SoulsAssetPipeline's SplineCompressedAnimation (GPL-3.0).
use crate::Transform;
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

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let s = self
            .d
            .get(self.p..self.p + n)
            .context("spline data truncated")?;
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into()?))
    }
    fn align(&mut self, n: usize) {
        if n > 1 {
            self.p = self.p.div_ceil(n) * n;
        }
    }
}

#[derive(Clone, Debug)]
struct Curve<T> {
    degree: usize,
    knots: Vec<u8>,
    points: Vec<T>,
}

#[derive(Clone, Debug, Default)]
struct Channel3 {
    /// Per axis: `None` = absent, `Some(Err(v))` = static, `Some(Ok(i))` = spline axis i.
    axes: [Option<Result<usize, f32>>; 3],
    curve: Option<Curve<[f32; 3]>>,
}

#[derive(Clone, Debug)]
enum Rotation {
    None,
    Static(Quat),
    Spline(Curve<Vec4>),
}

#[derive(Clone, Debug)]
struct Track {
    position: Channel3,
    rotation: Rotation,
    scale: Channel3,
}

#[derive(Clone, Debug)]
pub struct SplineAnimation {
    pub frames: usize,
    pub frames_per_block: usize,
    blocks: Vec<Vec<Track>>,
}

fn rotation_align(q: u8) -> usize {
    match q {
        0 | 5 => 4,
        2 | 4 => 2,
        _ => 1,
    }
}

fn quat(r: &mut Reader, q: u8) -> Result<Quat> {
    Ok(match q {
        0 => {
            // POLAR32
            let c = r.u32()?;
            let r_mask = (1u32 << 10) - 1;
            let r_frac = 1.0 / r_mask as f32;
            let pi = std::f32::consts::PI;
            let phi_frac = (pi / 2.0) / 511.0;
            let mut rr = ((c >> 18) & r_mask) as f32 * r_frac;
            rr = 1.0 - rr * rr;
            let phi_theta = (c & 0x3FFFF) as f32;
            let mut phi = phi_theta.sqrt().floor();
            let mut theta = 0.0;
            if phi > 0.0 {
                theta = (pi / 4.0) * (phi_theta - phi * phi) / phi;
                phi *= phi_frac;
            }
            let mag = (1.0 - rr * rr).max(0.0).sqrt();
            let mut v = [
                phi.sin() * theta.cos() * mag,
                phi.sin() * theta.sin() * mag,
                phi.cos() * mag,
                rr,
            ];
            for (i, bit) in [0x1000_0000u32, 0x2000_0000, 0x4000_0000, 0x8000_0000]
                .into_iter()
                .enumerate()
            {
                if c & bit != 0 {
                    v[i] = -v[i];
                }
            }
            Quat::from_xyzw(v[0], v[1], v[2], v[3])
        }
        1 => {
            // THREECOMP40
            let b = r.take(5)?;
            let c = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], 0, 0, 0]);
            let mask = (1u64 << 12) - 1;
            let half = (mask >> 1) as i64;
            let frac = 0.000_345_436_f32;
            let comps = [
                ((c & mask) as i64 - half) as f32 * frac,
                (((c >> 12) & mask) as i64 - half) as f32 * frac,
                (((c >> 24) & mask) as i64 - half) as f32 * frac,
            ];
            let shift = ((c >> 36) & 3) as usize;
            let negative = (c >> 38) & 1 != 0;
            expand(comps, shift, negative)
        }
        2 => {
            // THREECOMP48
            let x = r.i16()?;
            let y = r.i16()?;
            let z = r.i16()?;
            let shift = (((y >> 14) & 2) | ((x >> 15) & 1)) as usize;
            let negative = (z >> 15) != 0;
            let mask = (1i32 << 15) - 1;
            let f = |v: i16| ((v as i32 & mask) - (mask >> 1)) as f32 * 0.000_043_161_f32;
            expand([f(x), f(y), f(z)], shift, negative)
        }
        5 => Quat::from_xyzw(r.f32()?, r.f32()?, r.f32()?, r.f32()?),
        other => bail!("unsupported rotation quantization {other}"),
    })
}

fn expand(c: [f32; 3], shift: usize, negative: bool) -> Quat {
    let mut v = [0.0f32; 4];
    let mut k = 0;
    for (i, slot) in v.iter_mut().enumerate() {
        if i != shift {
            *slot = c[k];
            k += 1;
        }
    }
    let w = 1.0 - c[0] * c[0] - c[1] * c[1] - c[2] * c[2];
    v[shift] = if w <= 0.0 { 0.0 } else { w.sqrt() };
    if negative {
        v[shift] = -v[shift];
    }
    Quat::from_xyzw(v[0], v[1], v[2], v[3])
}

fn header(r: &mut Reader) -> Result<(usize, usize, Vec<u8>)> {
    let items = r.u16()? as usize;
    let degree = r.u8()? as usize;
    let knots = r.take(items + degree + 2)?.to_vec();
    Ok((items, degree, knots))
}

fn channel3(r: &mut Reader, flags: u8, quant: u8) -> Result<Channel3> {
    let mut ch = Channel3::default();
    let splined = flags & (SPLINE_X | SPLINE_Y | SPLINE_Z) != 0;
    if splined {
        let (items, degree, knots) = header(r)?;
        r.align(4);
        let mut bounds = [(0.0f32, 0.0f32); 3];
        for axis in 0..3 {
            if flags & (SPLINE_X << axis) != 0 {
                bounds[axis] = (r.f32()?, r.f32()?);
                ch.axes[axis] = Some(Ok(axis));
            } else if flags & (STATIC_X << axis) != 0 {
                ch.axes[axis] = Some(Err(r.f32()?));
            }
        }
        let mut points = Vec::with_capacity(items + 1);
        for _ in 0..=items {
            let mut p = [0.0f32; 3];
            for axis in 0..3 {
                if flags & (SPLINE_X << axis) != 0 {
                    let ratio = if quant == 0 {
                        r.u8()? as f32 / 255.0
                    } else {
                        r.u16()? as f32 / 65535.0
                    };
                    let (lo, hi) = bounds[axis];
                    p[axis] = lo + (hi - lo) * ratio;
                }
            }
            points.push(p);
        }
        ch.curve = Some(Curve {
            degree,
            knots,
            points,
        });
    } else {
        for axis in 0..3 {
            if flags & (STATIC_X << axis) != 0 {
                ch.axes[axis] = Some(Err(r.f32()?));
            }
        }
    }
    Ok(ch)
}

fn span(degree: usize, frame: f32, n: usize, knots: &[u8]) -> usize {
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

fn basis(span: usize, degree: usize, frame: f32, knots: &[u8]) -> [f32; 5] {
    let mut n = [1.0f32, 0.0, 0.0, 0.0, 0.0];
    for i in 1..=degree.min(4) {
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

impl<T: Copy> Curve<T> {
    fn eval(&self, frame: f32, zero: T, add: impl Fn(T, T, f32) -> T) -> T {
        if self.points.len() == 1 {
            return self.points[0];
        }
        let s = span(self.degree, frame, self.points.len(), &self.knots);
        let n = basis(s, self.degree, frame, &self.knots);
        let mut out = zero;
        for (i, w) in n.iter().enumerate().take(self.degree.min(4) + 1) {
            if let Some(p) = s.checked_sub(i).and_then(|k| self.points.get(k)) {
                out = add(out, *p, *w);
            }
        }
        out
    }
}

impl Channel3 {
    fn sample(&self, frame: f32, default: Vec3) -> Vec3 {
        let point = self.curve.as_ref().map(|c| {
            c.eval(frame, [0.0; 3], |acc, p, w| {
                [acc[0] + p[0] * w, acc[1] + p[1] * w, acc[2] + p[2] * w]
            })
        });
        let mut out = default;
        for axis in 0..3 {
            match self.axes[axis] {
                Some(Ok(i)) => out[axis] = point.map(|p| p[i]).unwrap_or(out[axis]),
                Some(Err(v)) => out[axis] = v,
                None => {}
            }
        }
        out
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
        let mut out = Vec::with_capacity(blocks);
        let mut r = Reader { d: data, p: 0 };
        for b in 0..blocks {
            if let Some(off) = block_offsets.get(b) {
                r.p = *off as usize;
            }
            let mut masks = Vec::with_capacity(tracks);
            for _ in 0..tracks {
                masks.push([r.u8()?, r.u8()?, r.u8()?, r.u8()?]);
            }
            r.align(4);
            let mut list = Vec::with_capacity(tracks);
            for m in masks {
                let pos_q = m[0] & 3;
                let rot_q = (m[0] >> 2) & 0xF;
                let scale_q = (m[0] >> 6) & 3;
                let position = channel3(&mut r, m[1], pos_q)?;
                r.align(4);
                let rotation = if m[2] & ANY_SPLINE != 0 {
                    let (items, degree, knots) = header(&mut r)?;
                    r.align(rotation_align(rot_q));
                    let mut points = Vec::with_capacity(items + 1);
                    for _ in 0..=items {
                        points.push(Vec4::from(quat(&mut r, rot_q)?));
                    }
                    Rotation::Spline(Curve {
                        degree,
                        knots,
                        points,
                    })
                } else if m[2] & ANY_STATIC != 0 {
                    r.align(rotation_align(rot_q));
                    Rotation::Static(quat(&mut r, rot_q)?)
                } else {
                    Rotation::None
                };
                r.align(4);
                let scale = channel3(&mut r, m[3], scale_q)?;
                r.align(4);
                list.push(Track {
                    position,
                    rotation,
                    scale,
                });
            }
            r.align(16);
            out.push(list);
        }
        Ok(Self {
            frames,
            frames_per_block: frames_per_block.max(2),
            blocks: out,
        })
    }

    /// Track transforms at a (fractional) frame; missing scales use `reference`.
    pub fn sample(&self, frame: f32, reference: &dyn Fn(usize) -> Transform) -> Vec<Transform> {
        let last = self.frames.saturating_sub(1) as f32;
        let frame = frame.clamp(0.0, last);
        let per = (self.frames_per_block - 1) as f32;
        let block = ((frame / per) as usize).min(self.blocks.len().saturating_sub(1));
        let local = frame - block as f32 * per;
        let Some(tracks) = self.blocks.get(block) else {
            return Vec::new();
        };
        tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let base = reference(i);
                let rotation = match &t.rotation {
                    Rotation::None => Quat::IDENTITY,
                    Rotation::Static(q) => *q,
                    Rotation::Spline(c) => {
                        let v = c.eval(local, Vec4::ZERO, |acc, q, w| acc + q * w);
                        let q = Quat::from_vec4(v);
                        if q.length_squared() > 1e-8 {
                            q.normalize()
                        } else {
                            Quat::IDENTITY
                        }
                    }
                };
                Transform {
                    translation: t.position.sample(local, Vec3::ZERO),
                    rotation,
                    scale: t.scale.sample(local, base.scale),
                }
            })
            .collect()
    }
}
