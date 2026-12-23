//! The orientation gizmo and camera buttons at the viewport's top right.
use super::*;

const AXES: [(&str, Vec3, u32); 3] = [
    ("X", Vec3::NEG_X, 0xe36b7a),
    ("Y", Vec3::Y, 0x7ecb85),
    ("Z", Vec3::Z, 0x73a9ed),
];

/// The axes as seen from the camera, in the gizmo's 96 px square times `scale`.
struct GizmoLayout {
    scale: f32,
    /// Where each of [`AXES`] ends.
    tips: [(f32, f32); 3],
    /// Axis indices from farthest to nearest, so near ones cover far ones.
    order: [usize; 3],
}

impl GizmoLayout {
    fn new(camera: &Camera, scale: f32) -> Self {
        let forward = (camera.target - camera.eye()).normalize_or_zero();
        let right = Vec3::new(camera.yaw.cos(), 0.0, -camera.yaw.sin());
        let up = right.cross(forward);
        let mut order = [0usize, 1, 2];
        order.sort_by(|a, b| AXES[*b].1.dot(forward).total_cmp(&AXES[*a].1.dot(forward)));
        Self {
            scale,
            tips: AXES.map(|(_, dir, _)| {
                (
                    (48.0 + dir.dot(right) * 30.0) * scale,
                    (48.0 - dir.dot(up) * 30.0) * scale,
                )
            }),
            order,
        }
    }
}

/// The gizmo's scale in a viewport of this size; `None` when it is too low
/// for the controls. An unmeasured viewport (height 0) still gets them.
fn gizmo_scale(width: f32, height: f32) -> Option<f32> {
    if height > 0. && height < 150. {
        None
    } else if width < 420. || height < 300. {
        Some(0.75)
    } else {
        Some(1.)
    }
}

impl Desktop {
    /// Floating Blender-style orientation gizmo + camera drag tools (top-right),
    /// matching the Boss 3D viewer's gold UX.
    pub(super) fn map3d_navigation_gizmo(
        &self,
        game: Game,
        has_live_player: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let map = &self.maps.map3d;
        let size = map.bounds.borrow().size;
        let Some(scale) = gizmo_scale(f32::from(size.width), f32::from(size.height)) else {
            return div().into_any_element();
        };
        column()
            .absolute()
            .top_2()
            .right_2()
            .items_end()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(
                map.display
                    .gizmo
                    .then(|| Self::map3d_axis_gizmo(&GizmoLayout::new(&map.camera, scale), cx)),
            )
            .child(self.map3d_camera_tools(game, has_live_player, cx))
            .into_any_element()
    }

    /// Axis lines with a clickable end each: click to look along it, drag to orbit.
    fn map3d_axis_gizmo(layout: &GizmoLayout, cx: &Context<Self>) -> Stateful<Div> {
        let GizmoLayout { scale, tips, order } = *layout;
        let mut gizmo = div()
            .id("map3d-axis-gizmo")
            .relative()
            .w(px(96. * scale))
            .h(px(96. * scale))
            .cursor_grab()
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        for ((x, y), (_, _, color)) in tips.into_iter().zip(AXES) {
                            let mut line = PathBuilder::stroke(px(2.));
                            line.move_to(bounds.origin + point(px(48. * scale), px(48. * scale)));
                            line.line_to(bounds.origin + point(px(x), px(y)));
                            if let Ok(path) = line.build() {
                                window.paint_path(path, rgb(color));
                            }
                        }
                    },
                )
                .size_full(),
            );
        for i in order {
            let (name, _, color) = AXES[i];
            let (x, y) = tips[i];
            gizmo = gizmo.child(
                div()
                    .id(SharedString::from(format!("map3d-axis-{name}")))
                    .absolute()
                    .left(px(x - 10. * scale))
                    .top(px(y - 10. * scale))
                    .size(px(20. * scale))
                    .rounded_full()
                    .bg(rgb(color))
                    .text_color(rgb(BG))
                    .text_size(px(11. * scale))
                    .font_weight(FontWeight::BOLD)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(name)
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(match i {
                            0 => "Right / left · drag to orbit",
                            1 => "Top / bottom · drag to orbit",
                            _ => "Front / back · drag to orbit",
                        })
                        .build(window, cx)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            this.maps.map3d.pointer.drag =
                                Some((e.position, MapDrag::Axis(i, false)));
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        gizmo
    }

    fn map3d_camera_tools(&self, game: Game, has_live_player: bool, cx: &Context<Self>) -> Div {
        let camera = self.maps.map3d.camera;
        let has_selection = self.maps.map3d.selected.is_some()
            || self
                .maps
                .views
                .get(veyveytool_core::route::game_id(game))
                .is_some_and(|v| v.selected.is_some());
        row()
            .justify_end()
            .gap_1()
            .children(has_live_player.then(|| {
                self.icon_button(
                    "map3d-find-me",
                    "person",
                    "Jump to player location · P / 0",
                    Action::Map3d(Map3dAction::JumpToPlayer(game)),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3))
            }))
            .child(Self::map3d_drag_tool(
                "map3d-pan-tool",
                "pan",
                "Pan · drag",
                MapDrag::Pan,
                cx,
            ))
            .child(Self::map3d_drag_tool(
                "map3d-zoom-tool",
                "search",
                "Zoom · drag",
                MapDrag::Zoom,
                cx,
            ))
            .child(
                self.icon_button(
                    "map3d-ortho-btn",
                    "target",
                    if camera.ortho {
                        "Orthographic (click for perspective)"
                    } else {
                        "Perspective (click for orthographic)"
                    },
                    Action::Map3d(Map3dAction::ToggleOrtho),
                    true,
                    cx,
                )
                .small()
                .selected(camera.ortho)
                .bg(rgba(0x09090bb3)),
            )
            .children(has_selection.then(|| {
                self.icon_button(
                    "map3d-frame-selected-btn",
                    "fullscreen-exit",
                    "Frame selected · F",
                    Action::Map3d(Map3dAction::FrameSelected(game)),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3))
            }))
            .child(
                self.icon_button(
                    "map3d-frame-btn",
                    "fullscreen",
                    "Frame all · Home",
                    Action::Map3d(Map3dAction::FitCamera),
                    true,
                    cx,
                )
                .small()
                .bg(rgba(0x09090bb3)),
            )
    }

    /// A button that starts dragging the camera from wherever it is pressed.
    fn map3d_drag_tool(
        id: &'static str,
        glyph: &str,
        tip: &'static str,
        drag: MapDrag,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .rounded_md()
            .bg(rgba(0x09090bb3))
            .cursor_grab()
            .child(
                Button::new(format!("{id}-btn"))
                    .ghost()
                    .small()
                    .icon(icon(glyph))
                    .accessibility_label(tip)
                    .tooltip(tip),
            )
            .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                if e.button != MouseButton::Left {
                    return;
                }
                this.maps.map3d.pointer.drag = Some((e.position, drag));
                cx.stop_propagation();
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, GizmoLayout, Vec3, View, gizmo_scale};

    #[test]
    fn small_viewports_get_a_small_gizmo_and_tiny_ones_none() {
        assert_eq!(gizmo_scale(0., 0.), Some(0.75));
        assert_eq!(gizmo_scale(800., 149.), None);
        assert_eq!(gizmo_scale(800., 150.), Some(0.75));
        assert_eq!(gizmo_scale(419., 600.), Some(0.75));
        assert_eq!(gizmo_scale(420., 300.), Some(1.));
    }

    #[test]
    fn up_points_up_and_the_axis_facing_the_camera_is_drawn_last() {
        let mut camera = Camera::fit((Vec3::splat(-1.0), Vec3::splat(1.0)));
        camera.set_view(View::Front);
        let layout = GizmoLayout::new(&camera, 1.);
        let (x, y) = layout.tips[1];
        assert!((x - 48.).abs() < 1e-3 && (y - 18.).abs() < 1e-3);
        camera.set_view(View::Top);
        assert_eq!(GizmoLayout::new(&camera, 1.).order[2], 1);
        camera.set_view(View::Bottom);
        assert_eq!(GizmoLayout::new(&camera, 1.).order[0], 1);
    }
}
