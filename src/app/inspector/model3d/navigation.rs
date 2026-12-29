//! Floating viewer menus and camera navigation, including drag tools for trackpads.
use super::*;
use crate::app::widgets::axis_tip;
use gpui::component::menu::DropdownMenu as _;
use veyveytool_inspector::model::Vec3;

impl Desktop {
    pub(super) fn viewer_toolbar(
        &self,
        title: Title,
        model: &Model,
        stand: f32,
        angle: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let v = &self.inspector.view3d;
        let overlay = &v.stage.overlay;
        let follow = v.stage.follow;
        let desktop = cx.entity();
        let mut view_items: Vec<(String, bool, View3dAction)> = [
            (
                "Distance rings",
                !overlay.rings.is_empty(),
                View3dAction::Rings(overlay.rings.is_empty()),
            ),
            (
                "Distance labels",
                overlay.distance_labels,
                View3dAction::DistanceLabels(!overlay.distance_labels),
            ),
            (
                "Angle guides",
                overlay.angle_guides,
                View3dAction::AngleGuides(!overlay.angle_guides),
            ),
            (
                "Hitboxes",
                v.show_hitboxes,
                View3dAction::Hitboxes(!v.show_hitboxes),
            ),
            (
                "Act ranges",
                v.show_zones,
                View3dAction::Zones(!v.show_zones),
            ),
            (
                "Effects",
                v.show_particles,
                View3dAction::Particles(!v.show_particles),
            ),
            (
                "Effect meshes",
                overlay.effects,
                View3dAction::Effects(!overlay.effects),
            ),
            (
                "Textures",
                overlay.textures,
                View3dAction::Textures(!overlay.textures),
            ),
            (
                "Bones",
                overlay.skeleton,
                View3dAction::Skeleton(!overlay.skeleton),
            ),
            ("Follow enemy", follow, View3dAction::Follow(!follow)),
            ("Frame model", false, View3dAction::ResetCamera),
        ]
        .into_iter()
        .map(|(name, on, action)| (name.to_owned(), on, action))
        .collect();
        for quality in TextureQuality::ALL {
            view_items.push((
                format!("Textures: {}", quality.label()),
                v.quality == quality,
                View3dAction::Quality(quality),
            ));
        }
        for mask in model.rig.masks() {
            let on = overlay.masks.contains(&mask);
            view_items.push((
                format!("Mesh #{mask:02}"),
                on,
                View3dAction::Mask(mask, !on),
            ));
        }
        let view_desktop = desktop.clone();
        let view = Button::new("m3d-view")
            .ghost()
            .small()
            .icon(icon("settings"))
            .tooltip("View")
            .accessibility_label("View")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                for (name, checked, action) in &view_items {
                    menu = menu.item(
                        Self::menu_action(
                            &view_desktop,
                            name.clone(),
                            Action::Inspector(InspectorAction::View3d(action.clone())),
                        )
                        .checked(*checked),
                    );
                }
                menu.min_w(px(180.))
            });
        let player_items = [
            (
                format!("Nearer · {:.1} m", (stand - 0.5).max(0.0)),
                EncounterAction::Stand(stand - 0.5).of(title),
            ),
            (
                format!("Farther · {:.1} m", stand + 0.5),
                EncounterAction::Stand(stand + 0.5).of(title),
            ),
        ]
        .into_iter()
        .map(|(name, action)| (name, false, action))
        .chain(
            [
                (0.0, "Front"),
                (90.0, "Right"),
                (180.0, "Behind"),
                (270.0, "Left"),
            ]
            .into_iter()
            .map(|(a, name)| {
                (
                    name.to_owned(),
                    (angle - a).abs() < 1.0,
                    EncounterAction::StandAngle(a).of(title),
                )
            }),
        )
        .collect::<Vec<_>>();
        let player = Button::new("m3d-player")
            .ghost()
            .small()
            .icon(icon("person"))
            .tooltip(format!(
                "Player · {stand:.1} m · {angle:.0}° · Shift+right-click to place"
            ))
            .accessibility_label("Player")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                for (name, checked, action) in &player_items {
                    menu = menu.item(
                        Self::menu_action(
                            &desktop,
                            name.clone(),
                            Action::Inspector(action.clone()),
                        )
                        .checked(*checked),
                    );
                }
                menu.min_w(px(180.))
            });
        row()
            .absolute()
            .top_2()
            .left_2()
            .gap_1()
            .rounded_md()
            .bg(BG.alpha(0xd9))
            .child(view)
            .child(player)
            .when(v.export.is_some(), |row| {
                row.child(
                    self.icon_button(
                        "m3d-cancel-gif",
                        "close",
                        "Cancel GIF export",
                        Action::Inspector(InspectorAction::View3d(View3dAction::CancelGif)),
                        true,
                        cx,
                    )
                    .small(),
                )
            })
            .into_any_element()
    }

    pub(super) fn navigation_gizmo(&self, cx: &Context<Self>) -> AnyElement {
        let bounds = self.inspector.view3d.stage.bounds();
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if height > 0. && height < 150. {
            return div().into_any_element();
        }
        let scale = if width < 420. || height < 300. {
            0.75
        } else {
            1.
        };
        let camera = self.inspector.view3d.stage.camera;
        let forward = (camera.target - camera.eye()).normalize_or_zero();
        let right = Vec3::new(camera.yaw.cos(), 0.0, -camera.yaw.sin());
        let up = right.cross(forward);
        let axes = [
            ("X", Vec3::NEG_X, 0xe36b7a),
            ("Y", Vec3::Y, 0x7ecb85),
            ("Z", Vec3::Z, 0x73a9ed),
        ];
        let points = axes.map(|(_, dir, color)| {
            (
                (48.0 + dir.dot(right) * 30.0) * scale,
                (48.0 - dir.dot(up) * 30.0) * scale,
                color,
            )
        });
        let mut gizmo = div()
            .id("m3d-axis-gizmo")
            .relative()
            .w(px(96. * scale))
            .h(px(96. * scale))
            .cursor_grab()
            .child(
                canvas(
                    move |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        for (x, y, color) in points {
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
        // Sort back to front so overlapping axis tips remain usable.
        let mut order = [0usize, 1, 2];
        order.sort_by(|a, b| axes[*b].1.dot(forward).total_cmp(&axes[*a].1.dot(forward)));
        for i in order {
            let (name, _, color) = axes[i];
            let (x, y, _) = points[i];
            gizmo = gizmo.child(
                axis_tip("m3d", name, i, (x, y), color, scale).on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        let stage = &mut this.inspector.view3d.stage;
                        stage.grab(e.position, Drag::Axis(i, false), window, cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        let tools = row()
            .justify_end()
            .gap_1()
            .child(self.camera_drag_tool("m3d-pan", "pan", "Pan · drag", Drag::Pan, cx))
            .child(self.camera_drag_tool("m3d-zoom", "search", "Zoom · drag", Drag::Zoom, cx))
            .child(
                self.icon_button(
                    "m3d-frame",
                    "fullscreen",
                    "Frame model · Home",
                    Action::Inspector(InspectorAction::View3d(View3dAction::ResetCamera)),
                    true,
                    cx,
                )
                .small(),
            );
        div()
            .absolute()
            .inset_0()
            .child(div().absolute().top(px(22.)).right_2().child(gizmo))
            .child(div().absolute().bottom_2().right_2().child(tools))
            .into_any_element()
    }

    fn camera_drag_tool(
        &self,
        id: &'static str,
        glyph: &str,
        tooltip: &'static str,
        drag: Drag,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .rounded_md()
            .bg(BG.alpha(0xb3))
            .cursor_grab()
            .child(
                Button::new(format!("{id}-button"))
                    .ghost()
                    .small()
                    .icon(icon(glyph))
                    .accessibility_label(tooltip)
                    .tooltip(tooltip),
            )
            .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                if e.button != MouseButton::Left {
                    return;
                }
                let stage = &mut this.inspector.view3d.stage;
                stage.touch();
                stage.grab(e.position, drag, window, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }
}
