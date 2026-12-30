//! Building a frame: a list of primitives plus how to project world space.
use crate::math::{Camera, Mat4, Vec2, Vec3, add, cross, normalize, scale};
use crate::protocol::{self as p, Kind, slot};

/// An RGBA color, stored like Dear ImGui's `ImU32` (`0xAABBGGRR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const WHITE: Self = Self::rgb(255, 255, 255);
    pub const BLACK: Self = Self::rgb(0, 0, 0);
    pub const RED: Self = Self::rgb(235, 64, 52);
    pub const GREEN: Self = Self::rgb(80, 220, 100);
    pub const BLUE: Self = Self::rgb(66, 135, 245);
    pub const YELLOW: Self = Self::rgb(250, 210, 60);
    pub const CYAN: Self = Self::rgb(70, 220, 230);
    pub const MAGENTA: Self = Self::rgb(225, 80, 220);

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(u32::from_le_bytes([r, g, b, a]))
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self(self.0 & 0x00ff_ffff | (a as u32) << 24)
    }

    pub const fn to_rgba(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

/// A camera the DLL reads from game memory each frame. The camera struct is
/// found by following `base` through `offsets` (`p = base; p = read(p) + off`
/// for each offset), so it survives the game reallocating the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteCamera {
    pub base: u64,
    pub offsets: [i32; 4],
    pub offset_count: u32,
    /// Offset of four f32 × 4 rows (right, up, forward, position) in the struct.
    pub matrix_offset: u32,
    /// Offset of the f32 vertical field of view, or `None` to use `fov`.
    pub fov_offset: Option<i32>,
    pub fov_in_degrees: bool,
    /// Used when `fov_offset` is `None`, radians.
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

impl RemoteCamera {
    /// Follow the chain with `read_u64`, returning the camera struct address.
    pub fn resolve(&self, mut read_u64: impl FnMut(u64) -> Option<u64>) -> Option<u64> {
        let mut address = self.base;
        for &offset in &self.offsets[..self.offset_count.min(4) as usize] {
            address = read_u64(address)?;
            if address == 0 {
                return None;
            }
            address = address.wrapping_add_signed(offset.into());
        }
        Some(address)
    }

    /// The view-projection from the matrix rows and field of view read at the
    /// resolved struct.
    pub fn view_proj(&self, rows: [[f32; 4]; 4], fov: Option<f32>, aspect: f32) -> Option<Mat4> {
        let fov = match (self.fov_offset, fov) {
            (Some(_), Some(f)) if self.fov_in_degrees => f.to_radians(),
            (Some(_), Some(f)) => f,
            (Some(_), None) => return None,
            (None, _) => self.fov,
        };
        let camera = Camera::from_fromsoft(rows, fov, aspect, self.near, self.far);
        camera.is_valid().then(|| camera.view_proj())
    }
}

/// How world-space primitives are projected in a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Projection {
    /// No world-space drawing.
    #[default]
    None,
    Matrix(Mat4),
    Remote(RemoteCamera),
}

/// One frame of primitives. Build it, then hand it to
/// [`crate::Overlay::publish`]. Coordinates are pixels from the top left of
/// the game window for 2D primitives and game world units for 3D ones.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    body: Vec<u8>,
    count: u32,
    pub projection: Projection,
    /// Milliseconds the DLL keeps drawing this frame without a newer one
    /// (0 = until replaced).
    pub ttl_ms: u32,
    /// Echoed by the DLL after drawing, even when other layers share the frame.
    pub tag: u32,
}

struct Record<'a> {
    frame: &'a mut Frame,
    start: usize,
}

impl Record<'_> {
    fn u32(self, v: u32) -> Self {
        self.frame.body.extend_from_slice(&v.to_le_bytes());
        self
    }
    fn f32(self, v: f32) -> Self {
        self.u32(v.to_bits())
    }
    fn v2(self, v: Vec2) -> Self {
        self.f32(v[0]).f32(v[1])
    }
    fn v3(self, v: Vec3) -> Self {
        self.f32(v[0]).f32(v[1]).f32(v[2])
    }
    fn bytes(self, b: &[u8]) -> Self {
        self.frame.body.extend_from_slice(b);
        while !self.frame.body.len().is_multiple_of(4) {
            self.frame.body.push(0);
        }
        self
    }
    fn end(self) {
        let size = self.frame.body.len() - self.start;
        debug_assert!(size <= p::MAX_RECORD && size.is_multiple_of(4));
        self.frame.body[self.start + 2..self.start + 4]
            .copy_from_slice(&(size as u16).to_le_bytes());
        self.frame.count += 1;
    }
}

/// Points per polyline record so a record stays under its 16-bit size.
const POLYLINE2_CHUNK: usize = (p::MAX_RECORD - 20) / 8;
const POLYLINE3_CHUNK: usize = (p::MAX_RECORD - 20) / 12;

fn truncate_text(text: &str) -> &str {
    if text.len() <= p::MAX_TEXT {
        return text;
    }
    let mut end = p::MAX_TEXT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

impl Frame {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.count as usize
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    pub fn clear(&mut self) {
        self.body.clear();
        self.count = 0;
    }

    /// Draws everything of `other` on top, with this frame's projection.
    pub fn append(&mut self, other: &Self) {
        self.body.extend_from_slice(&other.body);
        self.count += other.count;
        if other.tag != 0 {
            self.tag = other.tag;
        }
    }

    /// Bytes this frame needs in a slot.
    pub fn encoded_len(&self) -> usize {
        p::SLOT_HEADER_SIZE + self.body.len()
    }

    pub fn set_camera(&mut self, camera: &Camera) {
        self.projection = Projection::Matrix(camera.view_proj());
    }

    fn record(&mut self, kind: Kind) -> Record<'_> {
        let start = self.body.len();
        self.body.extend_from_slice(&(kind as u16).to_le_bytes());
        self.body.extend_from_slice(&[0, 0]);
        Record { frame: self, start }
    }

    pub fn line(&mut self, a: Vec2, b: Vec2, color: Color, thickness: f32) -> &mut Self {
        self.record(Kind::Line)
            .u32(color.0)
            .f32(thickness)
            .v2(a)
            .v2(b)
            .end();
        self
    }

    pub fn line_3d(&mut self, a: Vec3, b: Vec3, color: Color, thickness: f32) -> &mut Self {
        self.record(Kind::Line3)
            .u32(color.0)
            .f32(thickness)
            .v3(a)
            .v3(b)
            .end();
        self
    }

    fn polyline_flags(&mut self, points: &[Vec2], color: Color, thickness: f32, flags: u32) {
        if points.len() <= POLYLINE2_CHUNK || flags & p::FILLED != 0 {
            let points = &points[..points.len().min(POLYLINE2_CHUNK)];
            let mut r = self
                .record(Kind::Polyline)
                .u32(color.0)
                .f32(thickness)
                .u32(flags)
                .u32(points.len() as u32);
            for &pt in points {
                r = r.v2(pt);
            }
            r.end();
            return;
        }
        // Long open lines go out in overlapping chunks; a closed one closes
        // with an extra segment back to the start.
        for chunk in points
            .windows(2)
            .collect::<Vec<_>>()
            .chunks(POLYLINE2_CHUNK - 1)
        {
            let mut pts: Vec<Vec2> = chunk.iter().map(|w| w[0]).collect();
            pts.push(chunk.last().unwrap()[1]);
            self.polyline_flags(&pts, color, thickness, 0);
        }
        if flags & p::CLOSED != 0 {
            self.line(*points.last().unwrap(), points[0], color, thickness);
        }
    }

    pub fn polyline(
        &mut self,
        points: &[Vec2],
        color: Color,
        thickness: f32,
        closed: bool,
    ) -> &mut Self {
        if points.len() >= 2 {
            self.polyline_flags(points, color, thickness, if closed { p::CLOSED } else { 0 });
        }
        self
    }

    /// A filled convex polygon.
    pub fn fill_convex(&mut self, points: &[Vec2], color: Color) -> &mut Self {
        if points.len() >= 3 {
            self.polyline_flags(points, color, 1., p::FILLED | p::CLOSED);
        }
        self
    }

    pub fn polyline_3d(
        &mut self,
        points: &[Vec3],
        color: Color,
        thickness: f32,
        closed: bool,
    ) -> &mut Self {
        if points.len() < 2 {
            return self;
        }
        if points.len() <= POLYLINE3_CHUNK {
            let flags = if closed { p::CLOSED } else { 0 };
            let mut r = self
                .record(Kind::Polyline3)
                .u32(color.0)
                .f32(thickness)
                .u32(flags)
                .u32(points.len() as u32);
            for &pt in points {
                r = r.v3(pt);
            }
            r.end();
            return self;
        }
        let mut start = 0;
        while start + 1 < points.len() {
            let end = (start + POLYLINE3_CHUNK).min(points.len());
            self.polyline_3d(&points[start..end], color, thickness, false);
            start = end - 1;
        }
        if closed {
            self.line_3d(*points.last().unwrap(), points[0], color, thickness);
        }
        self
    }

    pub fn circle(&mut self, center: Vec2, radius: f32, color: Color, thickness: f32) -> &mut Self {
        self.record(Kind::Circle)
            .u32(color.0)
            .f32(thickness)
            .u32(0)
            .u32(0)
            .v2(center)
            .f32(radius)
            .end();
        self
    }

    pub fn fill_circle(&mut self, center: Vec2, radius: f32, color: Color) -> &mut Self {
        self.record(Kind::Circle)
            .u32(color.0)
            .f32(1.)
            .u32(p::FILLED)
            .u32(0)
            .v2(center)
            .f32(radius)
            .end();
        self
    }

    /// A wire sphere: three great circles around the world axes.
    pub fn sphere(&mut self, center: Vec3, radius: f32, color: Color, thickness: f32) -> &mut Self {
        self.record(Kind::Sphere3)
            .u32(color.0)
            .f32(thickness)
            .u32(32)
            .v3(center)
            .f32(radius)
            .end();
        self
    }

    pub fn rect(
        &mut self,
        min: Vec2,
        max: Vec2,
        color: Color,
        thickness: f32,
        rounding: f32,
    ) -> &mut Self {
        self.record(Kind::Rect)
            .u32(color.0)
            .f32(thickness)
            .u32(0)
            .f32(rounding)
            .v2(min)
            .v2(max)
            .end();
        self
    }

    pub fn fill_rect(&mut self, min: Vec2, max: Vec2, color: Color, rounding: f32) -> &mut Self {
        self.record(Kind::Rect)
            .u32(color.0)
            .f32(1.)
            .u32(p::FILLED)
            .f32(rounding)
            .v2(min)
            .v2(max)
            .end();
        self
    }

    /// A hexahedron from 8 corners: near face 0..4 and far face 4..8, both
    /// in the same winding, so corner `i` connects to `i + 4`.
    pub fn hexahedron(&mut self, corners: [Vec3; 8], color: Color, thickness: f32) -> &mut Self {
        let mut r = self.record(Kind::Box3).u32(color.0).f32(thickness);
        for c in corners {
            r = r.v3(c);
        }
        r.end();
        self
    }

    /// An axis-aligned box.
    pub fn aabb(&mut self, min: Vec3, max: Vec3, color: Color, thickness: f32) -> &mut Self {
        let c = |x: f32, y: f32, z: f32| [x, y, z];
        self.hexahedron(
            [
                c(min[0], min[1], min[2]),
                c(max[0], min[1], min[2]),
                c(max[0], max[1], min[2]),
                c(min[0], max[1], min[2]),
                c(min[0], min[1], max[2]),
                c(max[0], min[1], max[2]),
                c(max[0], max[1], max[2]),
                c(min[0], max[1], max[2]),
            ],
            color,
            thickness,
        )
    }

    /// A camera's view volume between `near` and `far` (use a short `far`
    /// for keyframe markers).
    pub fn frustum(
        &mut self,
        camera: &Camera,
        near: f32,
        far: f32,
        color: Color,
        thickness: f32,
    ) -> &mut Self {
        let h = (camera.fov_y * 0.5).tan();
        let w = h * camera.aspect;
        let corner = |d: f32, sx: f32, sy: f32| {
            add(
                add(camera.position, scale(camera.forward, d)),
                add(
                    scale(camera.right, sx * w * d),
                    scale(camera.up, sy * h * d),
                ),
            )
        };
        let face = |d: f32| {
            [
                corner(d, -1., 1.),
                corner(d, 1., 1.),
                corner(d, 1., -1.),
                corner(d, -1., -1.),
            ]
        };
        let (n, f) = (face(near), face(far));
        self.hexahedron(
            [n[0], n[1], n[2], n[3], f[0], f[1], f[2], f[3]],
            color,
            thickness,
        )
    }

    /// A ring of `radius` around `axis` (world space).
    pub fn ring_3d(
        &mut self,
        center: Vec3,
        axis: Vec3,
        radius: f32,
        color: Color,
        thickness: f32,
    ) -> &mut Self {
        let Some(axis) = normalize(axis) else {
            return self;
        };
        let helper = if axis[1].abs() < 0.9 {
            [0., 1., 0.]
        } else {
            [1., 0., 0.]
        };
        let (Some(u), Some(v)) = (
            normalize(cross(axis, helper)),
            normalize(cross(axis, cross(axis, helper))),
        ) else {
            return self;
        };
        let points: Vec<Vec3> = (0..48)
            .map(|i| {
                let t = i as f32 / 48. * std::f32::consts::TAU;
                add(
                    center,
                    add(scale(u, radius * t.cos()), scale(v, radius * t.sin())),
                )
            })
            .collect();
        self.polyline_3d(&points, color, thickness, true)
    }

    pub fn text(&mut self, position: Vec2, text: &str, color: Color, size: f32) -> &mut Self {
        self.text_with(position, text, color, size, 0)
    }

    /// Text with `CENTERED`, `RIGHT` and `PLAIN` of [`crate::protocol`].
    pub fn text_with(
        &mut self,
        position: Vec2,
        text: &str,
        color: Color,
        size: f32,
        flags: u32,
    ) -> &mut Self {
        let text = truncate_text(text);
        self.record(Kind::Text)
            .u32(color.0)
            .f32(size)
            .u32(flags)
            .v2(position)
            .u32(text.len() as u32)
            .bytes(text.as_bytes())
            .end();
        self
    }

    /// Text at a world position, centered on it.
    pub fn text_3d(&mut self, position: Vec3, text: &str, color: Color, size: f32) -> &mut Self {
        let text = truncate_text(text);
        self.record(Kind::Text3)
            .u32(color.0)
            .f32(size)
            .u32(p::CENTERED)
            .v3(position)
            .u32(text.len() as u32)
            .bytes(text.as_bytes())
            .end();
        self
    }

    /// A dot of `radius` pixels at a world position.
    pub fn point_3d(&mut self, position: Vec3, color: Color, radius: f32) -> &mut Self {
        self.record(Kind::Point3)
            .u32(color.0)
            .f32(radius)
            .v3(position)
            .end();
        self
    }

    /// The slot image: slot header (sequence 0) followed by the records.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![0u8; p::SLOT_HEADER_SIZE];
        let put = |out: &mut Vec<u8>, at: usize, b: &[u8]| out[at..at + b.len()].copy_from_slice(b);
        put(&mut out, slot::LEN, &(self.body.len() as u32).to_le_bytes());
        put(&mut out, slot::COUNT, &self.count.to_le_bytes());
        put(&mut out, slot::TAG, &self.tag.to_le_bytes());
        put(&mut out, slot::TTL_MS, &self.ttl_ms.to_le_bytes());
        let kind = match self.projection {
            Projection::None => p::CameraKind::None,
            Projection::Matrix(m) => {
                for (i, v) in m.to_array().iter().enumerate() {
                    put(&mut out, slot::VIEW_PROJ + i * 4, &v.to_le_bytes());
                }
                p::CameraKind::Matrix
            }
            Projection::Remote(r) => {
                put(&mut out, slot::REMOTE_BASE, &r.base.to_le_bytes());
                for (i, o) in r.offsets.iter().enumerate() {
                    put(&mut out, slot::REMOTE_OFFSETS + i * 4, &o.to_le_bytes());
                }
                put(
                    &mut out,
                    slot::REMOTE_OFFSET_COUNT,
                    &r.offset_count.min(4).to_le_bytes(),
                );
                put(
                    &mut out,
                    slot::REMOTE_MATRIX,
                    &r.matrix_offset.to_le_bytes(),
                );
                put(
                    &mut out,
                    slot::REMOTE_FOV,
                    &r.fov_offset.unwrap_or(-1).to_le_bytes(),
                );
                put(&mut out, slot::NEAR, &r.near.to_le_bytes());
                put(&mut out, slot::FAR, &r.far.to_le_bytes());
                put(&mut out, slot::FOV, &r.fov.to_le_bytes());
                let flags = if r.fov_in_degrees {
                    p::REMOTE_FOV_DEGREES
                } else {
                    0
                };
                put(&mut out, slot::REMOTE_FLAGS, &flags.to_le_bytes());
                p::CameraKind::Remote
            }
        };
        put(&mut out, slot::CAMERA, &(kind as u32).to_le_bytes());
        out.extend_from_slice(&self.body);
        out
    }
}
