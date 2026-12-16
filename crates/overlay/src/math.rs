//! Small math for projecting world-space primitives: no external crates, so
//! the overlay DLL and the app share exactly the same code.
//!
//! Conventions: a [`Mat4`] is stored row-major and multiplies column vectors
//! (`clip = M · [x y z 1]ᵀ`). Clip space is Direct3D's: a point is in front of
//! the near plane when `z ≥ 0` and `w > 0`; NDC `x`/`y` run from -1 to 1 with
//! `y` up. Screen space is pixels from the top-left corner of the game window.

pub type Vec2 = [f32; 2];
pub type Vec3 = [f32; 3];

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

pub fn normalize(a: Vec3) -> Option<Vec3> {
    let l = length(a);
    (l.is_finite() && l > 1e-12).then(|| scale(a, 1. / l))
}

/// Rotate `v` by a unit quaternion `[x, y, z, w]`.
pub fn rotate(q: [f32; 4], v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.);
    add(add(v, scale(t, q[3])), cross(u, t))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [[f32; 4]; 4]);

impl Mat4 {
    pub const IDENTITY: Self = Self([
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ]);

    pub fn mul_point(&self, p: Vec3) -> [f32; 4] {
        let m = &self.0;
        let row = |r: usize| m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3];
        [row(0), row(1), row(2), row(3)]
    }

    pub fn mul(&self, other: &Self) -> Self {
        let mut out = [[0.; 4]; 4];
        for (r, row) in out.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().enumerate() {
                *cell = (0..4).map(|k| self.0[r][k] * other.0[k][c]).sum();
            }
        }
        Self(out)
    }

    pub fn is_finite(&self) -> bool {
        self.0.iter().flatten().all(|v| v.is_finite())
    }

    pub fn to_array(&self) -> [f32; 16] {
        let mut out = [0.; 16];
        for (i, v) in self.0.iter().flatten().enumerate() {
            out[i] = *v;
        }
        out
    }

    pub fn from_array(a: [f32; 16]) -> Self {
        let mut m = [[0.; 4]; 4];
        for (i, v) in a.into_iter().enumerate() {
            m[i / 4][i % 4] = v;
        }
        Self(m)
    }
}

/// A perspective camera given by its world-space position and orthonormal
/// basis. `forward` points where the camera looks, so the same struct works
/// for left- and right-handed worlds; only `right × up` vs `forward` differs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub position: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    /// Vertical field of view in radians.
    pub fov_y: f32,
    /// Width / height of the viewport.
    pub aspect: f32,
    pub near: f32,
    /// `f32::INFINITY` for an infinite far plane.
    pub far: f32,
}

impl Camera {
    /// A camera from a unit quaternion in a right-handed, Y-up world whose
    /// cameras look down local -Z (veyveytool's camera tool convention).
    pub fn from_rotation_rh(
        position: Vec3,
        rotation: [f32; 4],
        fov_y: f32,
        aspect: f32,
        near: f32,
        far: f32,
    ) -> Self {
        Self {
            position,
            right: rotate(rotation, [1., 0., 0.]),
            up: rotate(rotation, [0., 1., 0.]),
            forward: rotate(rotation, [0., 0., -1.]),
            fov_y,
            aspect,
            near,
            far,
        }
    }

    /// A camera from a FromSoftware camera matrix: four rows of `[x, y, z, w]`
    /// holding right, up, forward and position (row-vector convention, Y up,
    /// +Z forward). `w` is ignored.
    pub fn from_fromsoft(
        rows: [[f32; 4]; 4],
        fov_y: f32,
        aspect: f32,
        near: f32,
        far: f32,
    ) -> Self {
        let v = |r: usize| [rows[r][0], rows[r][1], rows[r][2]];
        Self {
            position: v(3),
            right: v(0),
            up: v(1),
            forward: v(2),
            fov_y,
            aspect,
            near,
            far,
        }
    }

    /// World → view: x right, y up, z depth along `forward`.
    pub fn view(&self) -> Mat4 {
        let row = |axis: Vec3| [axis[0], axis[1], axis[2], -dot(axis, self.position)];
        Mat4([
            row(self.right),
            row(self.up),
            row(self.forward),
            [0., 0., 0., 1.],
        ])
    }

    pub fn projection(&self) -> Mat4 {
        perspective(self.fov_y, self.aspect, self.near, self.far)
    }

    pub fn view_proj(&self) -> Mat4 {
        self.projection().mul(&self.view())
    }

    pub fn is_valid(&self) -> bool {
        let finite = |v: Vec3| v.iter().all(|c| c.is_finite());
        finite(self.position)
            && finite(self.right)
            && finite(self.up)
            && finite(self.forward)
            && length(self.forward) > 1e-6
            && self.fov_y.is_finite()
            && self.fov_y > 1e-4
            && self.fov_y < std::f32::consts::PI
            && self.aspect.is_finite()
            && self.aspect > 1e-4
            && self.near.is_finite()
            && self.near > 0.
            && self.far > self.near
    }
}

/// Direct3D-style perspective for view space with depth along +z
/// (`0 ≤ z_clip ≤ w` between near and far, `w` = view depth).
pub fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let y = 1. / (fov_y * 0.5).tan();
    let x = y / aspect;
    let (a, b) = if far.is_finite() {
        let a = far / (far - near);
        (a, -near * a)
    } else {
        (1., -near)
    };
    Mat4([
        [x, 0., 0., 0.],
        [0., y, 0., 0.],
        [0., 0., a, b],
        [0., 0., 1., 0.],
    ])
}

/// Smallest `w` treated as in front of the camera, against division blow-up.
const MIN_W: f32 = 1e-5;

fn visible(c: [f32; 4]) -> bool {
    c[2] >= 0. && c[3] >= MIN_W
}

fn to_screen(c: [f32; 4], viewport: Vec2) -> Option<Vec2> {
    let x = (c[0] / c[3] + 1.) * 0.5 * viewport[0];
    let y = (1. - c[1] / c[3]) * 0.5 * viewport[1];
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

/// Project a point; `None` behind the near plane. Off-screen points are
/// returned as they are; the renderer clips to the window.
pub fn project_point(view_proj: &Mat4, p: Vec3, viewport: Vec2) -> Option<Vec2> {
    let c = view_proj.mul_point(p);
    visible(c).then(|| to_screen(c, viewport)).flatten()
}

fn lerp4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

/// Clip a homogeneous segment against `z ≥ 0` and `w ≥ MIN_W`.
fn clip_segment(mut a: [f32; 4], mut b: [f32; 4]) -> Option<([f32; 4], [f32; 4])> {
    for plane in [|c: [f32; 4]| c[2], |c: [f32; 4]| c[3] - MIN_W] {
        let (da, db) = (plane(a), plane(b));
        match (da >= 0., db >= 0.) {
            (true, true) => {}
            (false, false) => return None,
            (true, false) => b = lerp4(a, b, da / (da - db)),
            (false, true) => a = lerp4(a, b, da / (da - db)),
        }
    }
    Some((a, b))
}

/// Project a world segment, cutting off the part behind the near plane.
pub fn project_segment(view_proj: &Mat4, a: Vec3, b: Vec3, viewport: Vec2) -> Option<(Vec2, Vec2)> {
    let (a, b) = clip_segment(view_proj.mul_point(a), view_proj.mul_point(b))?;
    Some((to_screen(a, viewport)?, to_screen(b, viewport)?))
}

/// Project a world polyline into one or more screen polylines: a run is
/// broken wherever the line passes behind the near plane.
pub fn project_polyline(
    view_proj: &Mat4,
    points: &[Vec3],
    closed: bool,
    viewport: Vec2,
) -> Vec<Vec<Vec2>> {
    let mut runs: Vec<Vec<Vec2>> = Vec::new();
    let mut current: Vec<Vec2> = Vec::new();
    let n = points.len();
    let segments = if closed && n > 2 {
        n
    } else {
        n.saturating_sub(1)
    };
    for i in 0..segments {
        let (a, b) = (points[i], points[(i + 1) % n]);
        match project_segment(view_proj, a, b, viewport) {
            Some((sa, sb)) => {
                let continues = current.last().is_some_and(|last| {
                    (last[0] - sa[0]).abs() < 1e-3 && (last[1] - sa[1]).abs() < 1e-3
                });
                if !continues {
                    if current.len() > 1 {
                        runs.push(std::mem::take(&mut current));
                    }
                    current.clear();
                    current.push(sa);
                }
                current.push(sb);
            }
            None => {
                if current.len() > 1 {
                    runs.push(std::mem::take(&mut current));
                }
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        runs.push(current);
    }
    runs
}
