use super::{LineVertex, Mat4, Vec3};

/// Build ground-grid line vertices centered under `bounds`.
pub fn build_grid_lines(bounds: (Vec3, Vec3)) -> Vec<LineVertex> {
    let center = (bounds.0 + bounds.1) * 0.5;
    let extent = (bounds.1 - bounds.0).length().clamp(40.0, 600.0) * 0.6;
    let step = if extent > 200.0 { 20.0 } else { 10.0 };
    let n = (extent / step).ceil() as i32;
    let y = bounds.0.y - 0.05;
    let mut lines = Vec::with_capacity(((n * 2 + 1) * 4) as usize);
    let half = n as f32 * step;
    for i in -n..=n {
        let color = if i == 0 {
            [0.36, 0.44, 0.56, 0.65]
        } else {
            [0.24, 0.27, 0.33, 0.42]
        };
        let off = i as f32 * step;
        lines.push(LineVertex {
            pos: [center.x - half, y, center.z + off],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + half, y, center.z + off],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + off, y, center.z - half],
            color,
        });
        lines.push(LineVertex {
            pos: [center.x + off, y, center.z + half],
            color,
        });
    }
    lines
}

/// Build wireframe line vertices for a box centered in XZ with base at Y=0.
pub fn push_wire_box(
    out: &mut Vec<LineVertex>,
    transform: Mat4,
    w: f32,
    d: f32,
    h: f32,
    color: [f32; 4],
) {
    let hw = w * 0.5;
    let hd = d * 0.5;
    let pts = [
        Vec3::new(-hw, 0.0, -hd),
        Vec3::new(hw, 0.0, -hd),
        Vec3::new(hw, 0.0, hd),
        Vec3::new(-hw, 0.0, hd),
        Vec3::new(-hw, h, -hd),
        Vec3::new(hw, h, -hd),
        Vec3::new(hw, h, hd),
        Vec3::new(-hw, h, hd),
    ]
    .map(|p| transform.transform_point3(p).to_array());
    let edges = [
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
    for (a, b) in edges {
        out.push(LineVertex { pos: pts[a], color });
        out.push(LineVertex { pos: pts[b], color });
    }
}

/// Build wireframe circle/sphere rings for a region marker.
pub fn push_wire_sphere(out: &mut Vec<LineVertex>, center: Vec3, radius: f32, color: [f32; 4]) {
    const SEG: usize = 16;
    for i in 0..SEG {
        let a0 = (i as f32 / SEG as f32) * std::f32::consts::TAU;
        let a1 = ((i + 1) as f32 / SEG as f32) * std::f32::consts::TAU;
        let (s0, c0) = a0.sin_cos();
        let (s1, c1) = a1.sin_cos();
        // XZ ring
        out.push(LineVertex {
            pos: [center.x + c0 * radius, center.y, center.z + s0 * radius],
            color,
        });
        out.push(LineVertex {
            pos: [center.x + c1 * radius, center.y, center.z + s1 * radius],
            color,
        });
        // XY ring
        out.push(LineVertex {
            pos: [center.x + c0 * radius, center.y + s0 * radius, center.z],
            color,
        });
        out.push(LineVertex {
            pos: [center.x + c1 * radius, center.y + s1 * radius, center.z],
            color,
        });
    }
}
