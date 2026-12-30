use super::renderer::Target;
use super::{Blend, EFFECT_EXPOSURE, Ghost, Quad, Texture, shade};
use glam::{Mat4, Vec3, Vec4, Vec4Swizzles};

/// How far in front of the camera things begin that reach behind it.
const NEAR: f32 = 0.0501;

/// Calls `each` with every pixel of a triangle in a picture of this size, and the depth
/// there.
fn fill(
    [a, b, c]: [Vec3; 3],
    [width, height]: [usize; 2],
    mut each: impl FnMut(usize, usize, f32),
) {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-6 {
        return;
    }
    let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i64;
    let maxx = a.x.max(b.x).max(c.x).ceil().min(width as f32 - 1.0) as i64;
    let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i64;
    let maxy = a.y.max(b.y).max(c.y).ceil().min(height as f32 - 1.0) as i64;
    if minx > maxx || miny > maxy {
        return;
    }
    let inv = 1.0 / area;
    let corners = [[a.x, a.y], [b.x, b.y], [c.x, c.y]];
    for y in miny..=maxy {
        let py = y as f32 + 0.5;
        let Some((x0, x1)) = row_span(corners, inv, py, minx, maxx) else {
            continue;
        };
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
            let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * a.z + w1 * b.z + w2 * c.z;
            each(x as usize, y as usize, z);
        }
    }
}

impl Target<'_> {
    /// Screen x, y and depth of a point in front of the camera.
    fn to_screen(&self, clip: Vec4) -> Vec3 {
        let v = clip.xyz() / clip.w;
        let (w, h) = (self.w as f32, self.h as f32);
        Vec3::new((v.x * 0.5 + 0.5) * w, (0.5 - v.y * 0.5) * h, v.z)
    }

    pub(super) fn project(&self, vp: &Mat4, p: Vec3) -> Option<Vec3> {
        self.project4(vp, p).map(|v| v.xyz())
    }

    /// Screen x, y, depth and 1/w (for perspective-correct texturing).
    pub(super) fn project4(&self, vp: &Mat4, p: Vec3) -> Option<Vec4> {
        let c = *vp * Vec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 0.05 {
            return None;
        }
        let n = c.xyz() / c.w;
        Some(Vec4::new(
            (n.x * 0.5 + 0.5) * self.w as f32,
            (0.5 - n.y * 0.5) * self.h as f32,
            n.z,
            1.0 / c.w,
        ))
    }

    /// A flat triangle in world space, clipped at the near plane so a ground
    /// zone reaching behind the camera still fills up to the screen's edge.
    pub(super) fn clipped_triangle(&mut self, vp: &Mat4, triangle: [Vec3; 3], rgb: [u8; 3]) {
        let clip = triangle.map(|p| *vp * p.extend(1.0));
        let mut poly = [Vec4::ZERO; 4];
        let mut n = 0;
        for i in 0..3 {
            let (a, b) = (clip[i], clip[(i + 1) % 3]);
            if a.w > NEAR {
                poly[n] = a;
                n += 1;
            }
            if (a.w > NEAR) != (b.w > NEAR) {
                poly[n] = a + (b - a) * ((NEAR - a.w) / (b.w - a.w));
                n += 1;
            }
        }
        for i in 1..n.saturating_sub(1) {
            let [a, b, c] = [poly[0], poly[i], poly[i + 1]].map(|corner| self.to_screen(corner));
            self.triangle(a, b, c, rgb);
        }
    }

    /// `label` centered on (x, y) in the built-in pixel font, `scale` pixels
    /// per font pixel, with a one-pixel `outline` so it reads on any ground.
    /// Drawn over everything (no depth test).
    pub(super) fn text(
        &mut self,
        x: f32,
        y: f32,
        label: &str,
        rgb: [u8; 3],
        outline: [u8; 3],
        scale: usize,
    ) {
        // One entry per font column: the glyph's rows and which of its five
        // columns, `None` for gaps. Spaces are narrower than glyphs.
        let mut columns: Vec<Option<([u8; 7], u32)>> = Vec::new();
        for c in label.chars() {
            if !columns.is_empty() {
                columns.push(None);
            }
            if c == ' ' {
                columns.extend([None, None]);
            } else {
                columns.extend((0..5).map(|i| Some((glyph(c), i))));
            }
        }
        let width = columns.len() * scale;
        let left = x as i64 - width as i64 / 2;
        let top = y as i64 - (7 * scale) as i64 / 2;
        let ink = |gx: i64, gy: i64| -> bool {
            if gx < 0 || !(0..7).contains(&gy) {
                return false;
            }
            columns
                .get(gx as usize)
                .copied()
                .flatten()
                .is_some_and(|(g, column)| g[gy as usize] & (0b10000 >> column) != 0)
        };
        let s = scale as i64;
        let cols = columns.len() as i64;
        for py in -1..7 * s + 1 {
            for px in -1..cols * s + 1 {
                let (sx, sy) = (left + px, top + py);
                if sx < 0 || sy < 0 || sx >= self.w as i64 || sy >= self.h as i64 {
                    continue;
                }
                let on = |dx: i64, dy: i64| {
                    let (fx, fy) = (px + dx, py + dy);
                    fx >= 0 && fy >= 0 && ink(fx / s, fy / s)
                };
                let color = if on(0, 0) {
                    rgb
                } else if on(-1, 0) || on(1, 0) || on(0, -1) || on(0, 1) {
                    outline
                } else {
                    continue;
                };
                let i = sy as usize * self.w + sx as usize;
                let c = &mut self.color[i * 4..i * 4 + 4];
                c[0] = color[2];
                c[1] = color[1];
                c[2] = color[0];
                c[3] = 255;
            }
        }
    }

    fn put(&mut self, x: usize, y: usize, z: f32, rgb: [u8; 3]) {
        let i = y * self.w + x;
        if z < self.depth[i] {
            self.depth[i] = z;
            let c = &mut self.color[i * 4..i * 4 + 4];
            c[0] = rgb[2];
            c[1] = rgb[1];
            c[2] = rgb[0];
            c[3] = 255;
        }
    }

    pub(super) fn triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, rgb: [u8; 3]) {
        fill([a, b, c], [self.w, self.h], |x, y, z| {
            self.put(x, y, z, rgb);
        });
    }

    /// Raises `strengths`, one for each pixel, to `strength` where the triangle isn't behind
    /// anything.
    pub(super) fn cover(&self, [a, b, c]: [Vec3; 3], strength: f32, strengths: &mut [f32]) {
        fill([a, b, c], [self.w, self.h], |x, y, z| {
            let pixel = y * self.w + x;
            if z < self.depth[pixel] {
                strengths[pixel] = strengths[pixel].max(strength);
            }
        });
    }

    /// Mixes this much of a color into each pixel.
    pub(super) fn tint(&mut self, rgb: [u8; 3], strengths: &[f32]) {
        let [r, g, b] = rgb.map(f32::from);
        let pixels = self.color.chunks_exact_mut(4).zip(strengths);
        for (pixel, strength) in pixels.filter(|(_, strength)| **strength > 0.0) {
            for (value, wanted) in pixel.iter_mut().zip([b, g, r]) {
                let now = f32::from(*value);
                *value = (now + (wanted - now) * strength).round() as u8;
            }
        }
    }

    /// Mixes the picture of a ghost into each pixel in which nothing is in front of it. It is
    /// `rgb` all over, as bright as the picture.
    pub(super) fn haunt(&mut self, rgb: [u8; 3], (color, depth): (&[u8], &[f32])) {
        /// How bright black and white get.
        const BRIGHTNESS: [f32; 2] = [0.3, 1.3];
        let pixels = self.color.chunks_exact_mut(4).zip(color.chunks_exact(4));
        let depths = self.depth.iter().zip(depth);
        for ((pixel, own), (there, away)) in pixels.zip(depths) {
            if away >= there {
                continue;
            }
            let light = f32::from(own[0].max(own[1]).max(own[2])) / 255.0;
            let [dark, bright] = BRIGHTNESS;
            let [r, g, b] = shade(rgb, dark + (bright - dark) * light);
            for (value, wanted) in pixel.iter_mut().zip([b, g, r]) {
                let (now, wanted) = (f32::from(*value), f32::from(wanted));
                *value = (now + (wanted - now) * Ghost::STRENGTH).round() as u8;
            }
        }
    }

    /// A textured triangle: perspective-correct UVs, alpha-tested texels
    /// scaled by the flat shading factor `k`.
    pub(super) fn textured(
        &mut self,
        p: [Vec4; 3],
        uv: [[f32; 2]; 3],
        tex: &Texture,
        k: f32,
        cutout: bool,
    ) {
        let [a, b, c] = p;
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-6 {
            return;
        }
        let minx = a.x.min(b.x).min(c.x).floor().max(0.0) as i64;
        let maxx = a.x.max(b.x).max(c.x).ceil().min(self.w as f32 - 1.0) as i64;
        let miny = a.y.min(b.y).min(c.y).floor().max(0.0) as i64;
        let maxy = a.y.max(b.y).max(c.y).ceil().min(self.h as f32 - 1.0) as i64;
        if minx > maxx || miny > maxy {
            return;
        }
        let inv = 1.0 / area;
        let (ua, ub, uc) = (uv[0][0] * a.w, uv[1][0] * b.w, uv[2][0] * c.w);
        let (va, vb, vc) = (uv[0][1] * a.w, uv[1][1] * b.w, uv[2][1] * c.w);
        let corners = [[a.x, a.y], [b.x, b.y], [c.x, c.y]];
        for y in miny..=maxy {
            let py = y as f32 + 0.5;
            let Some((x0, x1)) = row_span(corners, inv, py, minx, maxx) else {
                continue;
            };
            for x in x0..=x1 {
                let px = x as f32 + 0.5;
                let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inv;
                let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inv;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a.z + w1 * b.z + w2 * c.z;
                let i = y as usize * self.w + x as usize;
                if z >= self.depth[i] {
                    continue;
                }
                let iw = w0 * a.w + w1 * b.w + w2 * c.w;
                let u = (w0 * ua + w1 * ub + w2 * uc) / iw;
                let v = (w0 * va + w1 * vb + w2 * vc) / iw;
                let t = tex.sample(u, v);
                if cutout && t[3] < 96 {
                    continue;
                }
                self.put(x as usize, y as usize, z, shade([t[0], t[1], t[2]], k));
            }
        }
    }

    pub(super) fn line(&mut self, vp: &Mat4, p: Vec3, q: Vec3, rgb: [u8; 3], bias: f32) {
        let [a, b] = [p, q].map(|p| *vp * p.extend(1.0));
        if a.w.max(b.w) <= NEAR {
            return;
        }
        let clip = |end: Vec4, other: Vec4| {
            if end.w >= NEAR {
                return end;
            }
            end + (other - end) * ((NEAR - end.w) / (other.w - end.w))
        };
        let (a, b) = (self.to_screen(clip(a, b)), self.to_screen(clip(b, a)));
        // Only what is on the screen, as one end may be very far outside.
        let (mut from, mut to) = (0.0_f32, 1.0_f32);
        for (a, b, size) in [(a.x, b.x, self.w as f32), (a.y, b.y, self.h as f32)] {
            if a != b {
                let (t0, t1) = ((0.0 - a) / (b - a), (size - a) / (b - a));
                from = from.max(t0.min(t1));
                to = to.min(t0.max(t1));
            } else if a < 0.0 || a >= size {
                return;
            }
        }
        let (a, b) = (a + (b - a) * from, a + (b - a) * to);
        if from >= to {
            return;
        }
        let steps = (b.x - a.x).abs().max((b.y - a.y).abs()).ceil() as usize + 1;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let x = a.x + (b.x - a.x) * t;
            let y = a.y + (b.y - a.y) * t;
            if x < 0.0 || y < 0.0 || x >= self.w as f32 || y >= self.h as f32 {
                continue;
            }
            let z = a.z + (b.z - a.z) * t - bias;
            self.put(x as usize, y as usize, z, rgb);
        }
    }

    /// A wire sphere: three great circles, drawn over the model.
    pub(super) fn sphere(&mut self, vp: &Mat4, c: Vec3, r: f32, rgb: [u8; 3]) {
        let n = 32;
        for axis in 0..3 {
            for i in 0..n {
                let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
                let at = |a: f32| match axis {
                    0 => c + Vec3::new(a.cos(), a.sin(), 0.0) * r,
                    1 => c + Vec3::new(a.cos(), 0.0, a.sin()) * r,
                    _ => c + Vec3::new(0.0, a.cos(), a.sin()) * r,
                };
                self.line(vp, at(a0), at(a1), rgb, 1.0);
            }
        }
    }

    /// A filled sphere blended over the frame, brighter toward its rim like
    /// an explosion's glow, hidden where the scene is in front of it.
    pub(super) fn glow_sphere(&mut self, vp: &Mat4, c: Vec3, r: f32, rgb: [u8; 3], alpha: f32) {
        if r <= 0.0 || alpha <= 0.0 {
            return;
        }
        let (w, h) = (self.w as f32, self.h as f32);
        // Screen rectangle: the projected bounding box, or the whole screen
        // when the sphere reaches behind the camera.
        let mut rect = Some((f32::MAX, f32::MAX, f32::MIN, f32::MIN));
        for i in 0..8 {
            let corner = c + Vec3::new(
                if i & 1 == 0 { -r } else { r },
                if i & 2 == 0 { -r } else { r },
                if i & 4 == 0 { -r } else { r },
            );
            match (self.project(vp, corner), rect.as_mut()) {
                (Some(p), Some(b)) => {
                    b.0 = b.0.min(p.x);
                    b.1 = b.1.min(p.y);
                    b.2 = b.2.max(p.x);
                    b.3 = b.3.max(p.y);
                }
                _ => rect = None,
            }
        }
        let (x0, y0, x1, y1) = rect.unwrap_or((0.0, 0.0, w, h));
        let (x0, y0) = (x0.max(0.0) as usize, y0.max(0.0) as usize);
        let (x1, y1) = (x1.min(w).ceil() as usize, y1.min(h).ceil() as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let inv = vp.inverse();
        let unproject = |x: f32, y: f32, z: f32| {
            let v = inv * Vec4::new(x / w * 2.0 - 1.0, 1.0 - y / h * 2.0, z, 1.0);
            v.xyz() / v.w
        };
        let r2 = r * r;
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let o = unproject(px, py, 0.0);
                let d = (unproject(px, py, 1.0) - o).normalize_or_zero();
                let oc = o - c;
                let b = oc.dot(d);
                let disc = b * b - (oc.length_squared() - r2);
                if disc <= 0.0 {
                    continue;
                }
                let root = disc.sqrt();
                if -b + root <= 0.0 {
                    continue;
                }
                let (near, inside) = if -b - root > 0.0 {
                    (-b - root, false)
                } else {
                    (-b + root, true)
                };
                let p = o + d * near;
                let clip = *vp * p.extend(1.0);
                let z = clip.z / clip.w;
                let i = y * self.w + x;
                let a = if inside {
                    // Seen from inside: a faint veil.
                    alpha * 0.1
                } else if z < self.depth[i] {
                    let edge = 1.0 - ((p - c) / r).dot(-d).abs();
                    alpha * (0.16 + 0.6 * edge * edge)
                } else {
                    continue;
                };
                let px = &mut self.color[i * 4..i * 4 + 3];
                for (k, dst) in px.iter_mut().enumerate() {
                    let src = rgb[2 - k] as f32;
                    *dst = (*dst as f32 + (src - *dst as f32) * a) as u8;
                }
            }
        }
    }

    /// An effect particle, blended over the frame and hidden behind the scene.
    pub(super) fn sprite(&mut self, vp: &Mat4, q: &Quad, tex: Option<&Texture>) {
        let points = q.corners;
        let mut screen = [Vec3::ZERO; 4];
        for (i, p) in points.iter().enumerate() {
            match self.project(vp, *p) {
                Some(q) => screen[i] = q,
                None => return,
            }
        }
        let uvs = q.uvs;
        let [[u0, v0], _, [u1, v1], _] = uvs;
        for tri in [[0usize, 1, 2], [0, 2, 3]] {
            let [a, b, c] = tri.map(|i| screen[i]);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = a.x.min(b.x).min(c.x).floor().max(0.0) as usize;
            let x1 = (a.x.max(b.x).max(c.x).ceil() as usize).min(self.w);
            let y0 = a.y.min(b.y).min(c.y).floor().max(0.0) as usize;
            let y1 = (a.y.max(b.y).max(c.y).ceil() as usize).min(self.h);
            if x0 >= x1 || y0 >= y1 || (x1 - x0) * (y1 - y0) > self.w * self.h * 2 {
                continue;
            }
            let [ua, ub, uc] = tri.map(|i| uvs[i]);
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                    let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let i = y * self.w + x;
                    let z = a.z * w0 + b.z * w1 + c.z * w2;
                    if z >= self.depth[i] {
                        continue;
                    }
                    let u = ua[0] * w0 + ub[0] * w1 + uc[0] * w2;
                    let v = ua[1] * w0 + ub[1] * w1 + uc[1] * w2;
                    let texel = match tex {
                        Some(t) => {
                            let p = t.sample(u, v);
                            [p[0], p[1], p[2], p[3]].map(|c| c as f32 / 255.0)
                        }
                        None => {
                            // A soft round dot.
                            let du = (u - (u0 + u1) / 2.0) / ((u1 - u0) / 2.0);
                            let dv = (v - (v0 + v1) / 2.0) / ((v1 - v0) / 2.0);
                            let k = (1.0 - (du * du + dv * dv)).max(0.0);
                            [1.0, 1.0, 1.0, k * k]
                        }
                    };
                    let a_ = (texel[3] * q.color[3]).clamp(0.0, 1.0);
                    if a_ <= 0.002 {
                        continue;
                    }
                    let px = &mut self.color[i * 4..i * 4 + 3];
                    for (k, dst) in px.iter_mut().enumerate() {
                        // The frame is BGRA. Effect colors are HDR (bright
                        // ones go far above 1): tone-map them, and add light
                        // as a screen so stacked glows saturate softly
                        // instead of burning to white.
                        let ch = 2 - k;
                        let hdr = (texel[ch] * q.color[ch]).max(0.0);
                        let src = 1.0 - (-hdr * EFFECT_EXPOSURE).exp();
                        let d = *dst as f32 / 255.0;
                        let out = match q.blend {
                            Blend::Add => d + (1.0 - d) * src * a_,
                            Blend::Subtract => d - src * a_,
                            Blend::Multiply => d * (1.0 - a_ + a_ * src),
                            Blend::Alpha => d + (src - d) * a_,
                        };
                        *dst = (out.clamp(0.0, 1.0) * 255.0) as u8;
                    }
                }
            }
        }
    }

    /// The four side lines of a capsule between two sphere centers.
    pub(super) fn capsule_sides(&mut self, vp: &Mat4, p: Vec3, q: Vec3, r: f32, rgb: [u8; 3]) {
        let axis = (q - p).normalize_or(Vec3::Y);
        let side = axis.any_orthonormal_vector();
        let other = axis.cross(side);
        for o in [side, -side, other, -other] {
            self.line(vp, p + o * r, q + o * r, rgb, 1.0);
        }
    }

    pub(super) fn circle(&mut self, vp: &Mat4, center: Vec3, radius: f32, rgb: [u8; 3]) {
        let n = 96;
        for i in 0..n {
            let a0 = i as f32 / n as f32 * std::f32::consts::TAU;
            let a1 = (i + 1) as f32 / n as f32 * std::f32::consts::TAU;
            let p = center + Vec3::new(a0.cos(), 0.0, a0.sin()) * radius;
            let q = center + Vec3::new(a1.cos(), 0.0, a1.sin()) * radius;
            self.line(vp, p, q, rgb, 0.0005);
        }
    }
}

/// Width of a guide label in font pixels: five per glyph, two per space,
/// one between characters.
pub(super) fn text_columns(label: &str) -> usize {
    let n = label.chars().count();
    label
        .chars()
        .map(|c| if c == ' ' { 2 } else { 5 })
        .sum::<usize>()
        + n.saturating_sub(1)
}

/// A 5×7 glyph (rows top to bottom, 5 bits each) for guide labels: digits,
/// `.`, `m`, `°` and dashes; anything else is blank.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        '.' => [0, 0, 0, 0, 0, 0b01100, 0b01100],
        'm' => [0, 0, 0b11010, 0b10101, 0b10101, 0b10101, 0b10101],
        '°' => [0b01100, 0b10010, 0b10010, 0b01100, 0, 0, 0],
        '-' | '–' => [0, 0, 0, 0b11111, 0, 0, 0],
        _ => [0; 7],
    }
}

/// The columns of row `py` (a pixel-center y) that can be inside the
/// triangle, from its three edge functions (linear in x), widened by a pixel
/// so the exact per-pixel test still decides the edges. Large thin
/// triangles (ground zones fanning out from the enemy) then cost their
/// covered pixels instead of their whole bounding box.
pub(super) fn row_span(
    p: [[f32; 2]; 3],
    inv: f32,
    py: f32,
    minx: i64,
    maxx: i64,
) -> Option<(i64, i64)> {
    let (mut lo, mut hi) = (minx as f32, maxx as f32);
    // w_i(px) = slope * px + offset for the edge opposite corner i.
    let mut edge = |slope: f32, offset: f32| {
        if slope.abs() < 1e-12 {
            if offset < -1e-6 {
                hi = lo - 1.0;
            }
            return;
        }
        let at = -offset / slope - 0.5;
        if slope > 0.0 {
            lo = lo.max((at - 1.0).floor());
        } else {
            hi = hi.min((at + 1.0).ceil());
        }
    };
    let [a, b, c] = p;
    let (s0, o0) = (
        (b[1] - c[1]) * inv,
        (b[0] * (c[1] - py) - (b[1] - py) * c[0]) * inv,
    );
    let (s1, o1) = (
        (c[1] - a[1]) * inv,
        (c[0] * (a[1] - py) - (c[1] - py) * a[0]) * inv,
    );
    edge(s0, o0);
    edge(s1, o1);
    edge(-(s0 + s1), 1.0 - o0 - o1);
    if lo > hi {
        return None;
    }
    Some((lo as i64, hi as i64))
}
