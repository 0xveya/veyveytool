use veyveytool_viewport::{Camera, glam::Vec3};

#[test]
fn pan_tracks_screen_pixels_at_different_angles_and_sizes() {
    for (yaw, pitch, height) in [(0.0, 0.0, 400.0), (1.9, 0.32, 1000.0), (-1.0, 1.56, 700.0)] {
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::splat(3.0)));
        camera.yaw = yaw;
        camera.pitch = pitch;
        let point = camera.target * Vec3::new(1.0, 1.0, -1.0);
        camera.pan(40.0, -20.0, height);
        let projected = camera.view_proj(1.6).project_point3(point);
        assert!((projected.x * height * 1.6 / 2.0 - 40.0).abs() < 0.001);
        assert!((-projected.y * height / 2.0 + 20.0).abs() < 0.001);
    }
}

#[test]
fn cursor_zoom_preserves_the_point_on_the_target_plane() {
    for ortho in [false, true] {
        let mut camera = Camera::fit((Vec3::ZERO, Vec3::splat(3.0)));
        camera.ortho = ortho;
        let vp = camera.view_proj(1.6);
        let depth = vp
            .project_point3(camera.target * Vec3::new(1.0, 1.0, -1.0))
            .z;
        let point = vp.inverse().project_point3(Vec3::new(0.5, 0.4, depth));
        camera.zoom_at(2.0, 1200.0, 300.0, 1600.0, 1000.0);
        let projected = camera.view_proj(1.6).project_point3(point);
        assert!((projected.x - 0.5).abs() < 0.0001);
        assert!((projected.y - 0.4).abs() < 0.0001);
    }
}
