//! The camera tool in the 3D map: the active path, its keys and what each
//! one frames, and the live camera. Keys can be dragged (Shift: height) and
//! the view can look through a key or the live camera.
use super::*;
use veyveytool_camera::{Pose, Transform};
use veyveytool_core::camera::Command as CameraCommand;

const KEY: u32 = 0xf4f1f5;
const LIVE: u32 = 0x5cc98a;
/// Frustum length in metres.
const REACH: f32 = 3.;

/// Camera space mirrors Elden Ring's Z; map space is per map block. The
/// two differ by a translation that the player's position in both gives.
#[derive(Clone, Copy, Debug)]
pub(super) struct CameraSpace {
    offset: Vec3,
}

fn mirror(v: Vec3) -> Vec3 {
    Vec3::new(v.x, v.y, -v.z)
}

impl CameraSpace {
    fn new(player_map: Vec3, player: Transform) -> Self {
        Self {
            offset: player_map - mirror(player.position),
        }
    }
    fn to_map(self, p: Vec3) -> Vec3 {
        mirror(p) + self.offset
    }
    fn to_game(self, p: Vec3) -> Vec3 {
        mirror(p - self.offset)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct KeyDrag {
    pub index: usize,
    pub pose: Pose,
    pub current: Vec3,
    pub vertical: bool,
}

#[derive(Clone)]
pub(super) struct CameraScene {
    space: CameraSpace,
    /// World (camera-space) pose and map position of each key.
    keys: Vec<(Pose, Vec3)>,
    line: Vec<Vec3>,
    live: Option<Pose>,
    active: Option<usize>,
}

fn project(vp: Mat4, w: f32, h: f32, p: Vec3) -> Option<(f32, f32)> {
    let c = vp * p.extend(1.);
    if c.w <= 0.01 {
        return None;
    }
    let (nx, ny) = (c.x / c.w, c.y / c.w);
    Some(((nx * 0.5 + 0.5) * w, (0.5 - ny * 0.5) * h))
}

/// Frustum corner rays, in map space, for a pose seen at 16:9.
fn frustum(space: CameraSpace, pose: Pose) -> [Vec3; 4] {
    let y = (pose.fov * 0.5).tan();
    let x = y * 16. / 9.;
    [(-x, y), (x, y), (x, -y), (-x, -y)].map(|(cx, cy)| {
        let local = Vec3::new(cx, cy, -1.).normalize() * REACH;
        space.to_map(pose.position + pose.orientation * local)
    })
}

impl Desktop {
    /// The camera tool's state placed in this map, while the player stands
    /// in it (the only time camera space can be related to map space).
    pub(super) fn map3d_camera_scene(
        &self,
        game: Game,
        live_player: Option<[f32; 3]>,
    ) -> Option<CameraScene> {
        if self.snapshot.game != Some(game) {
            return None;
        }
        let view = self.snapshot.camera.as_ref()?;
        let player = view.player?;
        let space = CameraSpace::new(Vec3::from_array(live_player?), player);
        let mut scene = CameraScene {
            space,
            keys: Vec::new(),
            line: Vec::new(),
            live: view.enabled.then_some(view.pose),
            active: None,
        };
        if let Some(path) = &view.path
            && let Some(basis) = path.basis(Some(player))
        {
            scene.active = path.active();
            scene.keys = path
                .nodes()
                .iter()
                .map(|n| {
                    let pose = basis.apply(n.frame.pose);
                    (pose, space.to_map(pose.position))
                })
                .collect();
            let duration = path.duration();
            if path.nodes().len() > 1 && duration > 0. {
                let steps = (path.nodes().len() * 24).clamp(32, 400);
                scene.line = (0..=steps)
                    .filter_map(|s| {
                        let t = duration * s as f32 / steps as f32;
                        Some(space.to_map(path.sample_world(t, Some(player))?.pose.position))
                    })
                    .collect();
            }
        }
        Some(scene)
    }

    /// Lines (path, frusta) and clickable key markers over the viewport.
    pub(super) fn map3d_camera_layer(
        &self,
        scene: &CameraScene,
        vp: Mat4,
        w: f32,
        h: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let accent = self.ui.appearance.accent();
        let drag = self.maps.map3d.pointer.camera_key;
        let mut keys = scene.keys.clone();
        if let Some(d) = drag
            && let Some(key) = keys.get_mut(d.index)
        {
            key.1 = d.current;
        }
        let lines = {
            let scene = scene.clone();
            let keys = keys.clone();
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let origin = bounds.origin;
                    let at = |p: Vec3| {
                        project(vp, w, h, p).map(|(x, y)| point(origin.x + px(x), origin.y + px(y)))
                    };
                    let stroke =
                        |window: &mut Window, pts: &[Point<Pixels>], width: f32, color: Hsla| {
                            if pts.len() < 2 {
                                return;
                            }
                            let mut b = PathBuilder::stroke(px(width));
                            b.move_to(pts[0]);
                            for p in &pts[1..] {
                                b.line_to(*p);
                            }
                            if let Ok(path) = b.build() {
                                window.paint_path(path, color);
                            }
                        };
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        let mut run = Vec::new();
                        for p in &scene.line {
                            match at(*p) {
                                Some(q) => run.push(q),
                                None => {
                                    stroke(window, &run, 2., rgb(accent).into());
                                    run.clear();
                                }
                            }
                        }
                        stroke(window, &run, 2., rgb(accent).into());
                        let mut frusta: Vec<(Pose, Vec3, Hsla)> = Vec::new();
                        if let Some(i) = scene.active
                            && let Some((pose, map)) = keys.get(i)
                        {
                            frusta.push((*pose, *map, rgb(accent).into()));
                        }
                        if let Some(live) = scene.live {
                            frusta.push((
                                live,
                                scene.space.to_map(live.position),
                                rgb(LIVE).into(),
                            ));
                        }
                        for (pose, map, color) in frusta {
                            let shift = map - scene.space.to_map(pose.position);
                            let corners = frustum(scene.space, pose).map(|c| c + shift);
                            let Some(apex) = at(map) else {
                                continue;
                            };
                            let pts: Vec<_> = corners.iter().filter_map(|c| at(*c)).collect();
                            if pts.len() == 4 {
                                for p in &pts {
                                    stroke(window, &[apex, *p], 1., color);
                                }
                                stroke(
                                    window,
                                    &[pts[0], pts[1], pts[2], pts[3], pts[0]],
                                    1.,
                                    color,
                                );
                            }
                        }
                    });
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .into_any_element()
        };
        let mut out = vec![lines];
        for (i, (_, map)) in keys.iter().enumerate() {
            let Some((x, y)) = project(vp, w, h, *map) else {
                continue;
            };
            if x < -20. || y < -20. || x > w + 20. || y > h + 20. {
                continue;
            }
            let selected = scene.active == Some(i);
            out.push(
                div()
                    .id(SharedString::from(format!("map3d-camera-key-{i}")))
                    .absolute()
                    .left(px(x - 7.))
                    .top(px(y - 7.))
                    .size(px(14.))
                    .rounded(px(3.))
                    .bg(rgb(if selected { accent } else { KEY }))
                    .border_2()
                    .border_color(rgb(BG))
                    .cursor_move()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if e.click_count >= 2 {
                                this.map3d_look_through(Some(i));
                            } else {
                                this.map3d_camera_grab(i, e.modifiers.shift, cx);
                            }
                            cx.notify();
                        }),
                    )
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(format!(
                            "Key {} · drag to move, Shift-drag for height, double-click to look through",
                            i + 1
                        ))
                        .build(window, cx)
                    })
                    .into_any_element(),
            );
            out.push(
                div()
                    .absolute()
                    .left(px(x + 9.))
                    .top(px(y - 8.))
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(if selected { accent } else { KEY }))
                    .child(format!("{}", i + 1))
                    .into_any_element(),
            );
        }
        if let Some(live) = scene.live
            && let Some((x, y)) = project(vp, w, h, scene.space.to_map(live.position))
        {
            out.push(
                div()
                    .absolute()
                    .left(px(x - 6.))
                    .top(px(y - 6.))
                    .size(px(12.))
                    .rounded_full()
                    .bg(rgb(LIVE))
                    .border_2()
                    .border_color(rgb(BG))
                    .into_any_element(),
            );
        }
        out
    }

    /// Floating buttons to look through the selected key or the live camera.
    pub(super) fn map3d_camera_controls(
        &self,
        scene: &CameraScene,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if scene.keys.is_empty() && scene.live.is_none() {
            return None;
        }
        let mut bar = row()
            .absolute()
            .left_2()
            .bottom(px(40.))
            .gap_1()
            .px_1()
            .py_1()
            .rounded(px(4.))
            .bg(rgba(0x111114dd))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some(i) = scene.active.filter(|i| *i < scene.keys.len()) {
            bar = bar.child(
                self.button(
                    "map3d-look-key",
                    format!("View from key {}", i + 1),
                    Action::Map3d(Map3dAction::LookThrough(Some(i))),
                    true,
                    cx,
                )
                .xsmall()
                .ghost(),
            );
        }
        if scene.live.is_some() {
            bar = bar.child(
                self.button(
                    "map3d-look-live",
                    "View from camera",
                    Action::Map3d(Map3dAction::LookThrough(None)),
                    true,
                    cx,
                )
                .xsmall()
                .ghost(),
            );
        }
        Some(bar.into_any_element())
    }

    fn map3d_camera_scene_now(&self) -> Option<CameraScene> {
        let game = self.snapshot.game?;
        let player = self.snapshot.player?;
        self.map3d_camera_scene(game, Some(player.coords))
    }

    /// Point the map view through a key (or the live camera with `None`).
    pub(super) fn map3d_look_through(&mut self, key: Option<usize>) {
        let Some(scene) = self.map3d_camera_scene_now() else {
            return;
        };
        let pose = match key {
            Some(i) => scene.keys.get(i).map(|k| k.0),
            None => scene.live,
        };
        let Some(pose) = pose else {
            return;
        };
        let eye = game_to_view(scene.space.to_map(pose.position));
        // Camera space and view space both mirror the game's Z.
        let forward = (pose.orientation * Vec3::NEG_Z).normalize();
        let back = -forward;
        let m = &mut self.maps.map3d;
        let distance = 0.5;
        m.camera.target = eye + forward * distance;
        m.camera.distance = distance;
        m.camera.pitch = back.y.clamp(-1., 1.).asin();
        m.camera.yaw = back.x.atan2(back.z);
        m.camera.fov = pose.fov.clamp(0.1, 2.5);
        m.camera.ortho = false;
        m.zoom_pivot = None;
        m.mark_moved();
    }

    fn map3d_camera_grab(&mut self, index: usize, vertical: bool, cx: &mut Context<Self>) {
        let Some(scene) = self.map3d_camera_scene_now() else {
            return;
        };
        let Some(&(pose, map)) = scene.keys.get(index) else {
            return;
        };
        if scene.active != Some(index) {
            self.camera_edit(
                super::camera::Edit::Send(CameraCommand::SelectNode(index)),
                cx,
            );
        }
        self.maps.map3d.pointer.camera_key = Some(KeyDrag {
            index,
            pose,
            current: map,
            vertical,
        });
    }

    /// Follow the cursor on the key's height plane, or vertically with Shift.
    pub(super) fn map3d_camera_drag_move(&mut self, position: Point<Pixels>) -> bool {
        let Some(mut drag) = self.maps.map3d.pointer.camera_key else {
            return false;
        };
        let b = *self.maps.map3d.bounds.borrow();
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        if w < 16. || h < 16. {
            return false;
        }
        let local = position - b.origin;
        let (origin, dir) = screen_ray(
            &self.maps.map3d.camera,
            f32::from(local.x),
            f32::from(local.y),
            w,
            h,
        );
        if drag.vertical {
            let eye = self.maps.map3d.camera.eye();
            let eye = game_to_view(eye);
            let mut normal = eye - drag.current;
            normal.y = 0.;
            let normal = normal.normalize_or_zero();
            let denom = dir.dot(normal);
            if denom.abs() < 1e-5 {
                return false;
            }
            let t = (drag.current - origin).dot(normal) / denom;
            if t <= 0. {
                return false;
            }
            drag.current.y = (origin + dir * t).y;
        } else {
            if dir.y.abs() < 1e-5 {
                return false;
            }
            let t = (drag.current.y - origin.y) / dir.y;
            if t <= 0. {
                return false;
            }
            let hit = origin + dir * t;
            drag.current.x = hit.x;
            drag.current.z = hit.z;
        }
        self.maps.map3d.pointer.camera_key = Some(drag);
        true
    }

    /// Send the moved key's new world pose.
    pub(super) fn map3d_camera_drop(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.maps.map3d.pointer.camera_key.take() else {
            return false;
        };
        let Some(scene) = self.map3d_camera_scene_now() else {
            return true;
        };
        let Some(&(_, before)) = scene.keys.get(drag.index) else {
            return true;
        };
        if before.distance(drag.current) > 1e-3 {
            let pose = Pose {
                position: scene.space.to_game(drag.current),
                ..drag.pose
            };
            self.camera_edit(
                super::camera::Edit::Send(CameraCommand::NodePose(drag.index, pose)),
                cx,
            );
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn camera_space_round_trips_through_the_map() {
        let player = Transform {
            position: Vec3::new(10., 2., -30.),
            orientation: veyveytool_camera::Quat::IDENTITY,
        };
        // The player stands at (110, 2, 230) in map coordinates.
        let space = CameraSpace::new(Vec3::new(110., 2., 230.), player);
        assert_eq!(space.to_map(player.position), Vec3::new(110., 2., 230.));
        let p = Vec3::new(13., 5., -27.);
        assert!(space.to_game(space.to_map(p)).abs_diff_eq(p, 1e-4));
        // One metre along camera -Z is one metre along map +Z (mirrored).
        let ahead = space.to_map(player.position + Vec3::NEG_Z);
        assert!(ahead.abs_diff_eq(Vec3::new(110., 2., 231.), 1e-4));
    }
}
