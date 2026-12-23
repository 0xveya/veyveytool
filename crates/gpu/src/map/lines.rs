use super::LineVertex;
use veyveytool_viewport::glam::{Mat4, Vec3};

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

#[cfg(test)]
mod tests {
    use super::{build_grid_lines, push_wire_box, push_wire_sphere};
    use veyveytool_viewport::glam::{Mat4, Vec3};

    #[test]
    fn the_grid_spans_the_map_just_under_its_floor() {
        let lines = build_grid_lines((Vec3::new(90.0, 5.0, -10.0), Vec3::new(110.0, 9.0, 10.0)));
        // 40 m is the smallest extent: 24 m each way in 10 m steps.
        assert_eq!(lines.len(), 7 * 4);
        assert!(lines.iter().all(|v| v.pos[1] == 4.95));
        let xs = lines.iter().map(|v| v.pos[0]);
        assert_eq!(xs.clone().fold(f32::MAX, f32::min), 70.0);
        assert_eq!(xs.fold(f32::MIN, f32::max), 130.0);
        // Only the two center lines stand out.
        let brightest = lines.iter().filter(|v| v.color[3] > 0.5);
        assert!(brightest.clone().count() == 4);
        assert!(brightest.into_iter().any(|v| v.pos == [100.0, 4.95, -30.0]));
    }

    #[test]
    fn a_huge_map_gets_a_bounded_coarser_grid() {
        let lines = build_grid_lines((Vec3::splat(-9000.0), Vec3::splat(9000.0)));
        assert_eq!(lines.len(), 37 * 4);
    }

    #[test]
    fn boxes_stand_on_their_origin() {
        let mut lines = Vec::new();
        let at = Mat4::from_translation(Vec3::new(10.0, 1.0, 0.0));
        push_wire_box(&mut lines, at, 2.0, 4.0, 6.0, [1.0; 4]);
        assert_eq!(lines.len(), 24);
        let mut corners: Vec<_> = lines.iter().map(|v| v.pos.map(|c| c as i32)).collect();
        corners.sort_unstable();
        corners.dedup();
        assert_eq!(corners.len(), 8);
        assert_eq!((corners[0], corners[7]), ([9, 1, -2], [11, 7, 2]));
        // Every edge runs along exactly one axis.
        for edge in lines.as_chunks::<2>().0 {
            let moved = (0..3).filter(|&k| edge[0].pos[k] != edge[1].pos[k]);
            assert_eq!(moved.count(), 1);
        }
    }

    #[test]
    fn sphere_rings_are_closed() {
        let mut lines = Vec::new();
        let center = Vec3::new(1.0, 2.0, 3.0);
        push_wire_sphere(&mut lines, center, 5.0, [1.0; 4]);
        for v in &lines {
            assert!((Vec3::from(v.pos).distance(center) - 5.0).abs() < 1e-4);
        }
        // Segments alternate between the two rings.
        let (first, last) = (lines[0].pos, lines[lines.len() - 3].pos);
        assert!(Vec3::from(first).distance(Vec3::from(last)) < 1e-4);
    }
}
