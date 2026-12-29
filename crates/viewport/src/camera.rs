use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub fov: f32,
    /// Orthographic projection (Blender's numpad 5).
    pub ortho: bool,
}

/// Blender-style preset views (numpad 1/3/7 and Ctrl for the opposite side).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Facing the enemy's front.
    Front,
    Back,
    /// The enemy's right side.
    Right,
    Left,
    Top,
    Bottom,
}

impl Camera {
    /// A three-quarter view that fits a model of these bounds.
    pub fn fit(bounds: (Vec3, Vec3)) -> Self {
        let (lo, hi) = bounds;
        let height = (hi.y - lo.y).clamp(1.0, 40.0);
        // Wide models (wingspans) frame by their width too.
        let span = height
            .max((hi.x - lo.x) * 0.35)
            .max((hi.z - lo.z) * 0.35)
            .min(60.0);
        // From the side, between the enemy and a player a few meters in
        // front of it (the view's +Z), so lunges stay in frame.
        Self {
            yaw: 1.9,
            pitch: 0.32,
            distance: (span * 2.6).clamp(8.0, 90.0),
            target: Vec3::new(0.0, height * 0.4, 2.5),
            fov: 0.8,
            ortho: false,
        }
    }

    /// This camera moved so that all points of the enemy's space are in a view that is
    /// `aspect` times as wide as high, as near as that allows. Its angle stays.
    pub fn framing(&self, points: impl IntoIterator<Item = Vec3>, aspect: f32) -> Self {
        let back = (self.eye() - self.target).normalize_or(Vec3::Z);
        let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
        let up = back.cross(right);
        let high = (self.fov * 0.5).tan();
        let sides = [(right, high * aspect), (up, high)];
        // From a distance, each side of the view leaves out what is beyond a plane through
        // the camera. These are the planes that touch the points, where they pass the target.
        let mut ends = [(f32::MAX, f32::MIN); 2];
        let (mut farthest, mut nearest) = (f32::MAX, f32::MIN);
        for point in points {
            let point = point * Vec3::new(1.0, 1.0, -1.0);
            let near = point.dot(back);
            (farthest, nearest) = (farthest.min(near), nearest.max(near));
            for ((side, slope), (low, high)) in sides.into_iter().zip(&mut ends) {
                let at = point.dot(side);
                *low = low.min(at - near * slope);
                *high = high.max(at + near * slope);
            }
        }
        if nearest == f32::MIN {
            return *self;
        }
        let [across, along] = [0, 1].map(|side| (ends[side].0 + ends[side].1) / 2.0);
        let distances = [0, 1].map(|side| (ends[side].1 - ends[side].0) / 2.0 / sides[side].1);
        // Turning the camera around the middle of the points keeps them in view.
        let middle = (farthest + nearest) / 2.0;
        Self {
            target: right * across + up * along + back * middle,
            distance: (distances[0].max(distances[1]) - middle).max(0.5),
            ..*self
        }
    }

    /// This camera for a view of this size. A narrow one shows as much from
    /// side to side as one that's a bit wider than tall, and more above and
    /// below.
    pub fn shown_in(&self, width: f32, height: f32) -> Self {
        /// Wide enough for an enemy and the player beside it.
        const NARROW: f32 = 1.25;
        let wider = NARROW * height / width.max(1.0);
        let mut shown = *self;
        if wider > 1.0 {
            shown.fov = 2.0 * ((self.fov * 0.5).tan() * wider).atan();
        }
        shown
    }

    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(sy * cp, sp, cy * cp) * self.distance
    }

    #[allow(deprecated)]
    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        let up = if self.pitch.abs() > 1.5 {
            Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos()) * self.pitch.signum()
        } else {
            Vec3::Y
        };
        let view = Mat4::look_at_rh(self.eye(), self.target, up);
        // Keep whole maps in view when zoomed far out; the near plane grows
        // with the distance so depth precision holds up.
        let far = (self.distance * 8.0).max(500.0);
        let proj = if self.ortho {
            let h = self.distance * (self.fov * 0.5).tan();
            let w = h * aspect.max(0.1);
            Mat4::orthographic_rh(-w, w, -h, h, -far, far)
        } else {
            let near = (self.distance * 0.002).clamp(0.05, 5.0);
            Mat4::perspective_rh(self.fov, aspect.max(0.1), near, far)
        };
        proj * view * Mat4::from_scale(Vec3::new(1.0, 1.0, -1.0))
    }

    /// The game-space ground point (y = 0) under a screen position.
    pub fn ground_point(&self, x: f32, y: f32, width: f32, height: f32) -> Option<Vec3> {
        let inv = self.view_proj(width / height).inverse();
        let nx = x / width * 2.0 - 1.0;
        let ny = 1.0 - y / height * 2.0;
        let near = inv.project_point3(Vec3::new(nx, ny, 0.0));
        let far = inv.project_point3(Vec3::new(nx, ny, 1.0));
        let dir = far - near;
        if dir.y.abs() < 1e-6 {
            return None;
        }
        let t = -near.y / dir.y;
        (t > 0.0).then(|| near + dir * t)
    }

    /// This camera shifted so it looks at a game-space ground point instead
    /// of the enemy's start (follow mode).
    pub fn following(&self, focus: Vec3) -> Self {
        let mut c = *self;
        // Jumps and leaps lift the view too; the bob of a walk does not.
        let up = focus.y.signum() * (focus.y.abs() - 0.5).max(0.0);
        c.target += Vec3::new(focus.x, up, -focus.z);
        c
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.56, 1.56);
    }

    /// Snap to a preset view around the current target.
    pub fn set_view(&mut self, view: View) {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (yaw, pitch) = match view {
            View::Front => (0.0, 0.0),
            View::Back => (PI, 0.0),
            View::Right => (-FRAC_PI_2, 0.0),
            View::Left => (FRAC_PI_2, 0.0),
            View::Top => (0.0, 1.56),
            View::Bottom => (0.0, -1.56),
        };
        self.yaw = yaw;
        self.pitch = pitch;
    }

    /// Look from a game-space eye position at a game-space point (e.g. from
    /// the stand-in player's head at the enemy).
    pub fn look_from(&mut self, eye: Vec3, at: Vec3) {
        let flip = Vec3::new(1.0, 1.0, -1.0);
        let (eye, at) = (eye * flip, at * flip);
        let d = eye - at;
        self.distance = d.length().max(0.5);
        self.target = at;
        self.yaw = d.x.atan2(d.z);
        self.pitch = (d.y / self.distance).clamp(-1.0, 1.0).asin();
        self.ortho = false;
    }

    pub fn zoom(&mut self, steps: f32) {
        self.distance = (self.distance * (-steps * 0.1).exp()).clamp(0.5, 300.0);
    }

    /// Zoom around the cursor's point on the target plane.
    pub fn zoom_at(&mut self, steps: f32, x: f32, y: f32, width: f32, height: f32) {
        let old_distance = self.distance;
        self.zoom(steps);
        let forward = (self.target - self.eye()).normalize_or_zero();
        let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
        let up = right.cross(forward);
        let half = (old_distance - self.distance) * (self.fov * 0.5).tan();
        let nx = 2.0 * x / width.max(1.0) - 1.0;
        let ny = 1.0 - 2.0 * y / height.max(1.0);
        self.target += (right * nx * width / height.max(1.0) + up * ny) * half;
    }

    /// Move the target in the view plane by screen pixels.
    pub fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let eye = self.eye();
        let forward = (self.target - eye).normalize_or_zero();
        let right = Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin());
        let up = right.cross(forward);
        let scale = self.distance * (self.fov * 0.5).tan() * 2.0 / height.max(1.0);
        self.target += (-right * dx + up * dy) * scale;
    }
}
