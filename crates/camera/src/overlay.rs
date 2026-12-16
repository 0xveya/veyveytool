//! World-space geometry and projection for debug draw or a separate overlay.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Node,
    Active,
    Path,
    Playhead,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Marker {
    Point {
        position: Vec3,
        style: Style,
    },
    Line {
        from: Vec3,
        to: Vec3,
        style: Style,
    },
    Text {
        position: Vec3,
        label: String,
        style: Style,
    },
}

impl CameraPath {
    pub fn overlay(
        &self,
        player: Option<Transform>,
        time: Option<f32>,
        aspect: f32,
    ) -> Vec<Marker> {
        let mut out = Vec::new();
        let Some(basis) = self.basis(player) else {
            return out;
        };
        let points = self.polyline(16);
        let world = |p| basis.position + basis.orientation * p;
        for pair in points.windows(2) {
            out.push(Marker::Line {
                from: world(pair[0]),
                to: world(pair[1]),
                style: Style::Path,
            });
        }
        for (i, node) in self.nodes().iter().enumerate() {
            let pose = basis.apply(node.frame.pose);
            let style = if self.active() == Some(i) {
                Style::Active
            } else {
                Style::Node
            };
            let position = pose.position;
            out.push(Marker::Point { position, style });
            out.push(Marker::Text {
                position,
                label: (i + 1).to_string(),
                style,
            });
            let h = (pose.fov * 0.5).tan();
            let corners = [(-1., 1.), (1., 1.), (1., -1.), (-1., -1.)].map(|(x, y)| {
                position + pose.orientation * Vec3::new(x * h * aspect, y * h, -1.) * 0.25
            });
            for (j, &to) in corners.iter().enumerate() {
                out.push(Marker::Line {
                    from: position,
                    to,
                    style,
                });
                out.push(Marker::Line {
                    from: corners[(j + 1) % 4],
                    to,
                    style,
                });
            }
        }
        if let Some(frame) = time.and_then(|t| self.sample_world(t, player)) {
            out.push(Marker::Point {
                position: frame.pose.position,
                style: Style::Playhead,
            });
        }
        out
    }
}

/// Pixels from the top left. Behind-camera points are rejected, offscreen
/// coordinates are retained so the renderer can clip lines crossing the viewport.
pub fn project(pose: Pose, aspect: f32, viewport: UVec2, world: Vec3) -> Option<Vec2> {
    let p = pose.orientation.conjugate() * (world - pose.position);
    if p.z >= 0. || aspect <= 0. || viewport.min_element() == 0 {
        return None;
    }
    let ndc = Vec2::new(p.x / aspect, -p.y) / (-p.z * (pose.fov * 0.5).tan());
    let screen = (ndc + Vec2::ONE) * viewport.as_vec2() * 0.5;
    screen.is_finite().then_some(screen)
}
