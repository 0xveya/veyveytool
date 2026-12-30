//! Reading frames on the DLL side: torn-read-safe snapshots, validation and
//! drawing through a renderer-independent [`Painter`].
use crate::frame::{Color, Projection, RemoteCamera};
use crate::math::{Mat4, Vec2, Vec3, project_point, project_polyline, project_segment};
use crate::protocol::{self as p, CameraKind, Kind, header, slot};

/// What a renderer must provide. Coordinates are window pixels.
pub trait Painter {
    fn line(&mut self, a: Vec2, b: Vec2, color: Color, thickness: f32);
    fn polyline(&mut self, points: &[Vec2], color: Color, thickness: f32, closed: bool);
    fn fill_convex(&mut self, points: &[Vec2], color: Color);
    fn circle(
        &mut self,
        center: Vec2,
        radius: f32,
        color: Color,
        thickness: f32,
        segments: u32,
        filled: bool,
    );
    fn rect(
        &mut self,
        min: Vec2,
        max: Vec2,
        color: Color,
        thickness: f32,
        rounding: f32,
        filled: bool,
    );
    /// `position` is the top-left corner of the text.
    fn text(&mut self, position: Vec2, color: Color, size: f32, text: &str, shadow: bool);
    /// Size of `text` in pixels, for centering.
    fn text_size(&self, size: f32, text: &str) -> Vec2 {
        [text.chars().count() as f32 * size * 0.5, size]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    Truncated,
    Length,
    Count,
    Record,
    Kind(u16),
    Camera,
    Text,
}

impl std::fmt::Display for Invalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Truncated => write!(f, "slot shorter than its header"),
            Self::Length => write!(f, "record bytes exceed the slot"),
            Self::Count => write!(f, "record count does not match"),
            Self::Record => write!(f, "malformed record"),
            Self::Kind(k) => write!(f, "unknown record kind {k}"),
            Self::Camera => write!(f, "unknown camera kind"),
            Self::Text => write!(f, "text is not UTF-8"),
        }
    }
}

impl std::error::Error for Invalid {}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn i32_at(b: &[u8], at: usize) -> i32 {
    u32_at(b, at) as i32
}

fn f32_at(b: &[u8], at: usize) -> f32 {
    f32::from_bits(u32_at(b, at))
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// The projection a slot image asks for.
pub fn projection(image: &[u8]) -> Result<Projection, Invalid> {
    if image.len() < p::SLOT_HEADER_SIZE {
        return Err(Invalid::Truncated);
    }
    Ok(
        match CameraKind::from_u32(u32_at(image, slot::CAMERA)).ok_or(Invalid::Camera)? {
            CameraKind::None => Projection::None,
            CameraKind::Matrix => {
                let mut a = [0.; 16];
                for (i, v) in a.iter_mut().enumerate() {
                    *v = f32_at(image, slot::VIEW_PROJ + i * 4);
                }
                Projection::Matrix(Mat4::from_array(a))
            }
            CameraKind::Remote => {
                let mut offsets = [0; 4];
                for (i, o) in offsets.iter_mut().enumerate() {
                    *o = i32_at(image, slot::REMOTE_OFFSETS + i * 4);
                }
                let fov = i32_at(image, slot::REMOTE_FOV);
                Projection::Remote(RemoteCamera {
                    base: u64_at(image, slot::REMOTE_BASE),
                    offsets,
                    offset_count: u32_at(image, slot::REMOTE_OFFSET_COUNT).min(4),
                    matrix_offset: u32_at(image, slot::REMOTE_MATRIX),
                    fov_offset: (fov >= 0).then_some(fov),
                    fov_in_degrees: u32_at(image, slot::REMOTE_FLAGS) & p::REMOTE_FOV_DEGREES != 0,
                    fov: f32_at(image, slot::FOV),
                    near: f32_at(image, slot::NEAR),
                    far: f32_at(image, slot::FAR),
                })
            }
        },
    )
}

/// The publisher's tag on a validated frame.
pub fn tag(image: &[u8]) -> u32 {
    u32_at(image, slot::TAG)
}

pub fn ttl_ms(image: &[u8]) -> u32 {
    if image.len() < p::SLOT_HEADER_SIZE {
        0
    } else {
        u32_at(image, slot::TTL_MS)
    }
}

/// One decoded primitive, borrowing its points and text from the image.
#[derive(Debug, PartialEq)]
enum Prim<'a> {
    Line {
        a: Vec2,
        b: Vec2,
    },
    Line3 {
        a: Vec3,
        b: Vec3,
    },
    Polyline {
        points: &'a [u8],
        flags: u32,
    },
    Polyline3 {
        points: &'a [u8],
        flags: u32,
    },
    Circle {
        center: Vec2,
        radius: f32,
        flags: u32,
        segments: u32,
    },
    Sphere3 {
        center: Vec3,
        radius: f32,
        segments: u32,
    },
    Rect {
        min: Vec2,
        max: Vec2,
        rounding: f32,
        flags: u32,
    },
    Box3 {
        corners: [Vec3; 8],
    },
    Text {
        position: Vec2,
        flags: u32,
        text: &'a str,
    },
    Text3 {
        position: Vec3,
        flags: u32,
        text: &'a str,
    },
    Point3 {
        position: Vec3,
    },
}

struct Decoded<'a> {
    color: Color,
    /// Thickness, text size or point radius.
    size: f32,
    prim: Prim<'a>,
}

fn v2(b: &[u8], at: usize) -> Vec2 {
    [f32_at(b, at), f32_at(b, at + 4)]
}

fn v3(b: &[u8], at: usize) -> Vec3 {
    [f32_at(b, at), f32_at(b, at + 4), f32_at(b, at + 8)]
}

fn decode(record: &[u8]) -> Result<Decoded<'_>, Invalid> {
    let kind_raw = u16::from_le_bytes([record[0], record[1]]);
    let kind = Kind::from_u16(kind_raw).ok_or(Invalid::Kind(kind_raw))?;
    let need = |n: usize| {
        if record.len() >= n {
            Ok(())
        } else {
            Err(Invalid::Record)
        }
    };
    need(12)?;
    let color = Color(u32_at(record, 4));
    let size = f32_at(record, 8);
    let text = |len_at: usize| -> Result<&str, Invalid> {
        let len = u32_at(record, len_at) as usize;
        let start = len_at + 4;
        let bytes = record
            .get(start..start.checked_add(len).ok_or(Invalid::Record)?)
            .ok_or(Invalid::Record)?;
        std::str::from_utf8(bytes).map_err(|_| Invalid::Text)
    };
    let points = |dims: usize| -> Result<&[u8], Invalid> {
        let n = u32_at(record, 16) as usize;
        let bytes = n.checked_mul(dims * 4).ok_or(Invalid::Record)?;
        record
            .get(20..20usize.checked_add(bytes).ok_or(Invalid::Record)?)
            .ok_or(Invalid::Record)
    };
    let prim = match kind {
        Kind::Line => {
            need(28)?;
            Prim::Line {
                a: v2(record, 12),
                b: v2(record, 20),
            }
        }
        Kind::Line3 => {
            need(36)?;
            Prim::Line3 {
                a: v3(record, 12),
                b: v3(record, 24),
            }
        }
        Kind::Polyline => {
            need(20)?;
            Prim::Polyline {
                points: points(2)?,
                flags: u32_at(record, 12),
            }
        }
        Kind::Polyline3 => {
            need(20)?;
            Prim::Polyline3 {
                points: points(3)?,
                flags: u32_at(record, 12),
            }
        }
        Kind::Circle => {
            need(32)?;
            Prim::Circle {
                flags: u32_at(record, 12),
                segments: u32_at(record, 16),
                center: v2(record, 20),
                radius: f32_at(record, 28),
            }
        }
        Kind::Sphere3 => {
            need(32)?;
            Prim::Sphere3 {
                segments: u32_at(record, 12),
                center: v3(record, 16),
                radius: f32_at(record, 28),
            }
        }
        Kind::Rect => {
            need(36)?;
            Prim::Rect {
                flags: u32_at(record, 12),
                rounding: f32_at(record, 16),
                min: v2(record, 20),
                max: v2(record, 28),
            }
        }
        Kind::Box3 => {
            need(12 + 96)?;
            let mut corners = [[0.; 3]; 8];
            for (i, c) in corners.iter_mut().enumerate() {
                *c = v3(record, 12 + i * 12);
            }
            Prim::Box3 { corners }
        }
        Kind::Text => {
            need(28)?;
            Prim::Text {
                flags: u32_at(record, 12),
                position: v2(record, 16),
                text: text(24)?,
            }
        }
        Kind::Text3 => {
            need(32)?;
            Prim::Text3 {
                flags: u32_at(record, 12),
                position: v3(record, 16),
                text: text(28)?,
            }
        }
        Kind::Point3 => {
            need(24)?;
            Prim::Point3 {
                position: v3(record, 12),
            }
        }
    };
    Ok(Decoded { color, size, prim })
}

/// Iterate a slot image's records, checking every size and the count.
fn records(image: &[u8]) -> Result<Vec<Decoded<'_>>, Invalid> {
    if image.len() < p::SLOT_HEADER_SIZE {
        return Err(Invalid::Truncated);
    }
    let len = u32_at(image, slot::LEN) as usize;
    let count = u32_at(image, slot::COUNT) as usize;
    let body = image
        .get(p::SLOT_HEADER_SIZE..p::SLOT_HEADER_SIZE + len)
        .ok_or(Invalid::Length)?;
    // Every record is at least 4 bytes.
    if count > len / 4 {
        return Err(Invalid::Count);
    }
    let mut out = Vec::with_capacity(count);
    let mut at = 0;
    while at < body.len() {
        let rest = &body[at..];
        if rest.len() < 4 {
            return Err(Invalid::Record);
        }
        let size = u16::from_le_bytes([rest[2], rest[3]]) as usize;
        if size < 4 || !size.is_multiple_of(4) || size > rest.len() {
            return Err(Invalid::Record);
        }
        out.push(decode(&rest[..size])?);
        at += size;
    }
    if out.len() != count {
        return Err(Invalid::Count);
    }
    projection(image)?;
    Ok(out)
}

/// Check a slot image completely without drawing it.
pub fn validate(image: &[u8]) -> Result<usize, Invalid> {
    records(image).map(|r| r.len())
}

fn finite2(v: Vec2) -> bool {
    v.iter().all(|c| c.is_finite())
}

fn finite3(v: Vec3) -> bool {
    v.iter().all(|c| c.is_finite())
}

/// Keep primitives from hanging a frame: thickness, radius and segment limits.
fn thickness(t: f32) -> f32 {
    if t.is_finite() { t.clamp(0.5, 64.) } else { 1. }
}

const MAX_COORD: f32 = 1e6;

fn sane2(v: Vec2) -> bool {
    finite2(v) && v.iter().all(|c| c.abs() < MAX_COORD)
}

fn sphere_rings(center: Vec3, radius: f32, segments: u32) -> [Vec<Vec3>; 3] {
    let n = segments.clamp(8, p::MAX_SEGMENTS) as usize;
    let ring = |f: &dyn Fn(f32, f32) -> Vec3| -> Vec<Vec3> {
        (0..n)
            .map(|i| {
                let t = i as f32 / n as f32 * std::f32::consts::TAU;
                let (s, c) = t.sin_cos();
                let o = f(s * radius, c * radius);
                [center[0] + o[0], center[1] + o[1], center[2] + o[2]]
            })
            .collect()
    };
    [
        ring(&|s, c| [c, s, 0.]),
        ring(&|s, c| [0., c, s]),
        ring(&|s, c| [c, 0., s]),
    ]
}

fn points2(bytes: &[u8]) -> Vec<Vec2> {
    bytes.as_chunks::<8>().0.iter().map(|c| v2(c, 0)).collect()
}

fn points3(bytes: &[u8]) -> Vec<Vec3> {
    bytes.as_chunks::<12>().0.iter().map(|c| v3(c, 0)).collect()
}

/// Draw a validated slot image. World primitives need `view_proj`; without
/// it they are skipped. Returns the number of primitives drawn, or an error
/// (and draws nothing) when the image is malformed.
pub fn render(
    image: &[u8],
    view_proj: Option<&Mat4>,
    viewport: Vec2,
    painter: &mut impl Painter,
) -> Result<usize, Invalid> {
    let records = records(image)?;
    let view_proj = view_proj.filter(|m| m.is_finite());
    let mut drawn = 0;
    for Decoded { color, size, prim } in records {
        let t = thickness(size);
        let ok = match prim {
            Prim::Line { a, b } => {
                let ok = sane2(a) && sane2(b);
                if ok {
                    painter.line(a, b, color, t);
                }
                ok
            }
            Prim::Polyline { points, flags } => {
                let pts = points2(points);
                let ok = pts.len() >= 2 && pts.iter().all(|&v| sane2(v));
                if ok {
                    if flags & p::FILLED != 0 {
                        painter.fill_convex(&pts, color);
                    } else {
                        painter.polyline(&pts, color, t, flags & p::CLOSED != 0);
                    }
                }
                ok
            }
            Prim::Circle {
                center,
                radius,
                flags,
                segments,
            } => {
                let ok = sane2(center) && radius.is_finite() && radius > 0. && radius < MAX_COORD;
                if ok {
                    painter.circle(
                        center,
                        radius,
                        color,
                        t,
                        segments.min(p::MAX_SEGMENTS),
                        flags & p::FILLED != 0,
                    );
                }
                ok
            }
            Prim::Rect {
                min,
                max,
                rounding,
                flags,
            } => {
                let ok = sane2(min) && sane2(max);
                if ok {
                    let r = if rounding.is_finite() {
                        rounding.clamp(0., 256.)
                    } else {
                        0.
                    };
                    painter.rect(min, max, color, t, r, flags & p::FILLED != 0);
                }
                ok
            }
            Prim::Text {
                position,
                flags,
                text,
            } => {
                let ok = sane2(position) && !text.is_empty();
                if ok {
                    let s = text_size(size);
                    let at = if flags & p::CENTERED != 0 {
                        centered(painter, position, s, text)
                    } else if flags & p::RIGHT != 0 {
                        [position[0] - painter.text_size(s, text)[0], position[1]]
                    } else {
                        position
                    };
                    painter.text(at, color, s, text, flags & p::PLAIN == 0);
                }
                ok
            }
            world => match view_proj {
                None => false,
                Some(m) => draw_world(world, m, viewport, color, t, size, painter),
            },
        };
        drawn += usize::from(ok);
    }
    Ok(drawn)
}

fn text_size(size: f32) -> f32 {
    if size.is_finite() && size > 0. {
        size.clamp(6., 128.)
    } else {
        16.
    }
}

fn centered(painter: &impl Painter, at: Vec2, size: f32, text: &str) -> Vec2 {
    let s = painter.text_size(size, text);
    [at[0] - s[0] * 0.5, at[1] - s[1] * 0.5]
}

fn draw_world(
    prim: Prim<'_>,
    m: &Mat4,
    viewport: Vec2,
    color: Color,
    t: f32,
    size: f32,
    painter: &mut impl Painter,
) -> bool {
    let polyline = |painter: &mut dyn FnMut(&[Vec2]), pts: &[Vec3], closed: bool| {
        if pts.iter().all(|&v| finite3(v)) {
            for run in project_polyline(m, pts, closed, viewport) {
                if run.iter().all(|&v| sane2(v)) {
                    painter(&run);
                }
            }
        }
    };
    match prim {
        Prim::Line3 { a, b } => {
            if let Some((sa, sb)) = (finite3(a) && finite3(b))
                .then(|| project_segment(m, a, b, viewport))
                .flatten()
                && sane2(sa)
                && sane2(sb)
            {
                painter.line(sa, sb, color, t);
            }
        }
        Prim::Polyline3 { points, flags } => {
            let pts = points3(points);
            polyline(
                &mut |run| painter.polyline(run, color, t, false),
                &pts,
                flags & p::CLOSED != 0,
            );
        }
        Prim::Sphere3 {
            center,
            radius,
            segments,
        } => {
            if !(radius.is_finite() && radius > 0.) {
                return false;
            }
            for ring in sphere_rings(center, radius, segments) {
                polyline(
                    &mut |run| painter.polyline(run, color, t, false),
                    &ring,
                    true,
                );
            }
        }
        Prim::Box3 { corners } => {
            const EDGES: [(usize, usize); 12] = [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ];
            if !corners.iter().all(|&c| finite3(c)) {
                return false;
            }
            for (a, b) in EDGES {
                if let Some((sa, sb)) = project_segment(m, corners[a], corners[b], viewport)
                    && sane2(sa)
                    && sane2(sb)
                {
                    painter.line(sa, sb, color, t);
                }
            }
        }
        Prim::Text3 {
            position,
            flags,
            text,
        } => {
            let Some(at) = finite3(position)
                .then(|| project_point(m, position, viewport))
                .flatten()
                .filter(|&v| sane2(v))
            else {
                return false;
            };
            let s = text_size(size);
            let at = if flags & p::CENTERED != 0 {
                centered(painter, at, s, text)
            } else {
                at
            };
            painter.text(at, color, s, text, true);
        }
        Prim::Point3 { position } => {
            let Some(at) = finite3(position)
                .then(|| project_point(m, position, viewport))
                .flatten()
                .filter(|&v| sane2(v))
            else {
                return false;
            };
            let r = if size.is_finite() {
                size.clamp(1., 64.)
            } else {
                4.
            };
            painter.circle(at, r, color, 1., 0, true);
        }
        _ => return false,
    }
    true
}

/// What [`Reader::poll`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Poll {
    /// No buffer header yet (or a different protocol version).
    NoHeader,
    /// The app cleared the overlay (or never drew).
    Empty,
    /// Same frame as before.
    Unchanged,
    /// A new, valid frame was copied.
    Updated,
    /// The slot was being written; the previous frame stays.
    Torn,
    /// The new frame is malformed and is dropped.
    Invalid(Invalid),
}

/// Copies frames out of the shared buffer. `read(offset, buf)` must copy
/// bytes of the buffer with volatile reads and an acquire fence afterwards.
#[derive(Default)]
pub struct Reader {
    image: Vec<u8>,
    /// Where the next frame is copied to, until it's known to be whole.
    next: Vec<u8>,
    key: Option<(u32, u32)>,
    valid: bool,
}

impl Reader {
    pub fn new() -> Self {
        Self::default()
    }

    /// The current frame's slot image, if it is valid.
    pub fn frame(&self) -> Option<&[u8]> {
        self.valid.then_some(&self.image[..])
    }

    /// `(slot, sequence)` of the current frame, which changes with every publish.
    pub fn key(&self) -> Option<(u32, u32)> {
        self.key
    }

    pub fn poll(&mut self, mut read: impl FnMut(usize, &mut [u8])) -> Poll {
        let mut head = [0u8; p::HEADER_SIZE];
        read(0, &mut head);
        if u64_at(&head, header::MAGIC) != p::MAGIC || u32_at(&head, header::VERSION) != p::VERSION
        {
            self.forget();
            return Poll::NoHeader;
        }
        let slot_size = u32_at(&head, header::SLOT_SIZE) as usize;
        let slots = u32_at(&head, header::SLOTS_OFFSET) as usize;
        let active = u32_at(&head, header::ACTIVE);
        if active as usize >= p::SLOT_COUNT {
            self.forget();
            return Poll::Empty;
        }
        if !(p::SLOT_HEADER_SIZE..=p::MAX_SLOT_SIZE).contains(&slot_size) {
            self.forget();
            return Poll::Invalid(Invalid::Length);
        }
        let base = slots + active as usize * slot_size;
        let mut seq = [0u8; 4];
        read(base + slot::SEQ, &mut seq);
        let before = u32::from_le_bytes(seq);
        if before % 2 == 1 {
            return Poll::Torn;
        }
        if self.key == Some((active, before)) {
            return Poll::Unchanged;
        }
        let mut slot_head = [0u8; p::SLOT_HEADER_SIZE];
        read(base, &mut slot_head);
        let len = u32_at(&slot_head, slot::LEN) as usize;
        if len > slot_size - p::SLOT_HEADER_SIZE {
            return self.reject(active, before, Invalid::Length);
        }
        self.next.clear();
        self.next.resize(p::SLOT_HEADER_SIZE + len, 0);
        read(base, &mut self.next);
        read(base + slot::SEQ, &mut seq);
        if u32::from_le_bytes(seq) != before {
            return Poll::Torn;
        }
        if let Err(e) = validate(&self.next) {
            return self.reject(active, before, e);
        }
        std::mem::swap(&mut self.image, &mut self.next);
        self.key = Some((active, before));
        self.valid = true;
        Poll::Updated
    }

    /// Nothing is drawn, and the next whole frame counts as a new one.
    fn forget(&mut self) {
        self.valid = false;
        self.key = None;
    }

    fn reject(&mut self, active: u32, seq: u32, e: Invalid) -> Poll {
        self.key = Some((active, seq));
        self.valid = false;
        Poll::Invalid(e)
    }
}
