use super::*;

impl Desktop {
    pub(in crate::app) fn map3d_toolbar(&mut self, game: Game, cx: &mut Context<Self>) -> Div {
        let Some(title) = game_to_title(game) else {
            return row().gap_2().child(
                self.button(
                    "map-mode-2d",
                    "2D",
                    Action::Map3d(Map3dAction::Toggle3d(game)),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            );
        };
        self.ensure_catalog_for(title, cx);
        let maps: Arc<[MapInfo]> = self
            .inspector_catalog_arc(title)
            .map(|c| c.maps())
            .unwrap_or_default();
        let player_map = if self.snapshot.game == Some(game) && self.snapshot.connection.is_some() {
            self.snapshot
                .player
                .as_ref()
                .and_then(|p| resolve_player_map_id(&maps, p.map))
        } else {
            None
        };
        let current_map = self
            .maps
            .map3d
            .selected_map
            .get(&title)
            .cloned()
            .or(player_map)
            .or_else(|| maps.first().map(|m| m.id.clone()));

        let map_picker = {
            let label_text = current_map
                .as_deref()
                .map(|id| {
                    maps.iter()
                        .find(|m| m.id == id)
                        .and_then(|m| m.name.clone())
                        .unwrap_or_else(|| id.to_owned())
                })
                .unwrap_or_else(|| "Select map".to_string());
            let picker_open = self.maps.map3d.map_picker_open;
            Button::new("map3d-picker")
                .small()
                .ghost()
                .selected(picker_open)
                .label(label_text)
                .dropdown_caret(true)
                .tooltip("Fuzzy map picker · M")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.map3d_action(Map3dAction::ToggleMapPicker, cx);
                }))
        };

        row()
            .gap_2()
            .child(
                row()
                    .gap_1()
                    .child(
                        self.button(
                            "map-toggle-2d",
                            "2D",
                            Action::Map3d(Map3dAction::Toggle3d(game)),
                            true,
                            cx,
                        )
                        .small()
                        .ghost(),
                    )
                    .child(
                        Button::new("map-toggle-3d-active")
                            .small()
                            .ghost()
                            .selected(true)
                            .label("3D"),
                    ),
            )
            .child(map_picker)
    }

    /// Floating Blender-style viewport overlay (top-left): Settings gear dropdown
    /// for all layers/overlays, shading sphere cluster, and quick Pin Note button.
    pub(super) fn map3d_viewport_toolbar(&self, game: Game, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        let m = &self.maps.map3d;
        let is_simplified = matches!(m.detail, MapDetail::Simplified);
        let accent = self.ui.appearance.accent();

        let view_items: Vec<(&'static str, bool, Map3dAction)> = vec![
            (
                "Map pieces",
                m.layers.has(MapLayers::MAP_PIECES),
                Map3dAction::ToggleLayer(MapLayers::MAP_PIECES),
            ),
            (
                "Objects",
                m.layers.has(MapLayers::OBJECTS),
                Map3dAction::ToggleLayer(MapLayers::OBJECTS),
            ),
            (
                "Enemies",
                m.layers.has(MapLayers::ENEMIES),
                Map3dAction::ToggleLayer(MapLayers::ENEMIES),
            ),
            (
                "Triggers (T)",
                m.layers.has(MapLayers::REGIONS),
                Map3dAction::ToggleLayer(MapLayers::REGIONS),
            ),
            (
                "Grid",
                m.layers.has(MapLayers::GRID),
                Map3dAction::ToggleLayer(MapLayers::GRID),
            ),
            ("Markers", m.show_markers, Map3dAction::ToggleMarkers),
            ("Labels", m.show_labels, Map3dAction::ToggleLabels),
            ("Gizmo", m.show_gizmo, Map3dAction::ToggleGizmo),
            (
                "Cut ceilings (C)",
                m.cut_top.is_some(),
                Map3dAction::ToggleCutTop(game),
            ),
            (
                "Cut floors (B)",
                m.cut_bottom.is_some(),
                Map3dAction::ToggleCutBottom(game),
            ),
            ("Orthographic", m.camera.ortho, Map3dAction::ToggleOrtho),
        ];

        let has_cuts = m.cut_top.is_some() || m.cut_bottom.is_some();
        let nav = m.nav;
        let view_desktop = desktop.clone();
        let settings_btn = Button::new("map3d-view-settings")
            .ghost()
            .small()
            .icon(icon("settings"))
            .tooltip("Layers, grid, gizmo and view options")
            .accessibility_label("View")
            .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                for (name, checked, action) in &view_items {
                    menu = menu.item(
                        Self::menu_action(
                            &view_desktop,
                            (*name).to_owned(),
                            Action::Map3d(action.clone()),
                        )
                        .checked(*checked),
                    );
                }
                if has_cuts {
                    menu = menu.item(Self::menu_action(
                        &view_desktop,
                        "Reset height cuts (\\)",
                        Action::Map3d(Map3dAction::ResetCuts),
                    ));
                }
                menu = menu
                    .separator()
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Simplified (instant)",
                            Action::Map3d(Map3dAction::SetDetail(MapDetail::Simplified)),
                        )
                        .checked(is_simplified),
                    )
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Full res (textured)",
                            Action::Map3d(Map3dAction::SetDetail(MapDetail::FullRes {
                                max_texture: 512,
                            })),
                        )
                        .checked(!is_simplified),
                    )
                    .separator();
                for (name, speed) in ZOOM_SPEEDS {
                    menu = menu.item(
                        Self::menu_action(
                            &view_desktop,
                            format!("Zoom speed: {name}"),
                            Action::Map3d(Map3dAction::SetZoomSpeed(speed)),
                        )
                        .checked((nav.zoom_speed - speed).abs() < 0.01),
                    );
                }
                menu = menu
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Zoom to mouse position",
                            Action::Map3d(Map3dAction::ToggleZoomToMouse),
                        )
                        .checked(nav.zoom_to_mouse),
                    )
                    .item(
                        Self::menu_action(
                            &view_desktop,
                            "Invert zoom direction",
                            Action::Map3d(Map3dAction::ToggleInvertZoom),
                        )
                        .checked(nav.invert_zoom),
                    )
                    .separator()
                    .item(Self::menu_action(
                        &view_desktop,
                        "Frame all (Home)",
                        Action::Map3d(Map3dAction::FitCamera),
                    ))
                    .item(Self::menu_action(
                        &view_desktop,
                        "Frame selected (F)",
                        Action::Map3d(Map3dAction::FrameSelected(game)),
                    ));
                menu.min_w(px(190.))
            });

        // Blender-style viewport shading sphere buttons (Wireframe, MatCap, Depth, Textured).
        let shading = m.shading;
        let sphere_modes = [
            (MapShading::Wireframe, "Wireframe · hidden-line edges"),
            (MapShading::MatCap, "MatCap · Blender studio clay"),
            (
                MapShading::Depth,
                "Depth · foreground / background separation",
            ),
            (MapShading::Textured, "Textured · full-res map textures"),
        ];
        let mut shading_pill = row()
            .gap_1()
            .px_1p5()
            .py_0p5()
            .items_center()
            .rounded_md()
            .bg(rgba(0x09090bd9));
        for (mode, tip) in sphere_modes {
            let active = shading == mode;
            let sphere: AnyElement = match mode {
                MapShading::Wireframe => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0xa8a4b2 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(5.5))
                            .top(px(0.))
                            .w(px(1.))
                            .h(px(12.))
                            .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(5.5))
                            .w(px(12.))
                            .h(px(1.))
                            .bg(rgb(if active { 0xffffff } else { 0x8e8a98 })),
                    )
                    .into_any_element(),
                MapShading::MatCap => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .bg(rgb(0xa39c96))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x5c5856 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(2.5))
                            .top(px(2.))
                            .size(px(5.))
                            .rounded_full()
                            .bg(rgb(0xe8e2db)),
                    )
                    .into_any_element(),
                MapShading::Depth => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(0x2d6878))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x457d8c }))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .w(px(7.))
                            .h(px(14.))
                            .bg(rgb(0xe8c48e)),
                    )
                    .into_any_element(),
                MapShading::Textured => div()
                    .relative()
                    .size(px(14.))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(rgb(0x4f6853))
                    .border_1()
                    .border_color(rgb(if active { 0xffffff } else { 0x6f8772 }))
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .w(px(7.))
                            .h(px(7.))
                            .bg(rgb(0x8fa876)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(7.))
                            .top(px(7.))
                            .w(px(7.))
                            .h(px(7.))
                            .bg(rgb(0x8fa876)),
                    )
                    .into_any_element(),
            };
            shading_pill = shading_pill.child(
                div()
                    .id(SharedString::from(format!("map3d-sphere-{mode:?}")))
                    .p(px(3.))
                    .rounded(px(4.))
                    .when(active, |d| d.bg(rgba((accent << 8) | 0x38)))
                    .hover(|d| d.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(tip).build(window, cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.map3d_action(Map3dAction::SetShading(mode), cx);
                    }))
                    .child(sphere),
            );
        }

        let pin_note = self
            .icon_button(
                "map3d-pin-note-btn",
                "pin",
                "Pin a location note at the current 3D focus point",
                Action::Map3d(Map3dAction::PinNoteAtCamera(game)),
                true,
                cx,
            )
            .small();

        let help_btn = Button::new("map3d-help-btn")
            .ghost()
            .small()
            .selected(m.show_help)
            .label("?")
            .tooltip("3D map controls · ?")
            .accessibility_label("3D map controls")
            .on_click(cx.listener(|this, _, _, cx| {
                this.map3d_action(Map3dAction::ToggleHelp, cx);
            }));

        row()
            .absolute()
            .top_2()
            .left_2()
            .gap_1p5()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .gap_1()
                    .rounded_md()
                    .bg(rgba(0x09090bd9))
                    .child(settings_btn)
                    .child(pin_note),
            )
            .child(shading_pill)
            .child(div().rounded_md().bg(rgba(0x09090bd9)).child(help_btn))
            .into_any_element()
    }

    /// Floating Blender-style orientation gizmo + camera drag tools (top-right),
    /// matching the Boss 3D viewer's gold UX.
    pub(super) fn map3d_navigation_gizmo(
        &self,
        game: Game,
        has_live_player: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let bounds = self.maps.map3d.bounds.borrow();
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
        let camera = self.maps.map3d.camera;
        let show_gizmo = self.maps.map3d.show_gizmo;
        let has_selection = self.maps.map3d.selected.is_some()
            || self
                .maps
                .views
                .get(veyveytool_core::route::game_id(game))
                .is_some_and(|v| v.selected.is_some());
        let mut gizmo_el: Option<AnyElement> = None;
        if show_gizmo {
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
                .id("map3d-axis-gizmo")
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
                                line.move_to(
                                    bounds.origin + point(px(48. * scale), px(48. * scale)),
                                );
                                line.line_to(bounds.origin + point(px(x), px(y)));
                                if let Ok(path) = line.build() {
                                    window.paint_path(path, rgb(color));
                                }
                            }
                        },
                    )
                    .size_full(),
                );
            let mut order = [0usize, 1, 2];
            order.sort_by(|a, b| axes[*b].1.dot(forward).total_cmp(&axes[*a].1.dot(forward)));
            for i in order {
                let (name, _, color) = axes[i];
                let (x, y, _) = points[i];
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
                                this.maps.map3d.drag = Some((e.position, MapDrag::Axis(i, false)));
                                cx.stop_propagation();
                            }),
                        ),
                );
            }
            gizmo_el = Some(gizmo.into_any_element());
        }

        let drag_tool = |id: &'static str, glyph: &str, tip: &'static str, drag: MapDrag| {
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
                    this.maps.map3d.drag = Some((e.position, drag));
                    cx.stop_propagation();
                }))
        };

        let tools = row()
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
            .child(drag_tool(
                "map3d-pan-tool",
                "pan",
                "Pan · drag",
                MapDrag::Pan,
            ))
            .child(drag_tool(
                "map3d-zoom-tool",
                "search",
                "Zoom · drag",
                MapDrag::Zoom,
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
            );

        column()
            .absolute()
            .top_2()
            .right_2()
            .items_end()
            .gap_1()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(gizmo_el)
            .child(tools)
            .into_any_element()
    }

    /// Floating keyboard & mouse controls cheat-sheet toggled by `?` / `F1` / `H`.
    pub(super) fn map3d_help_overlay(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.maps.map3d.show_help {
            return None;
        }
        let key_row = |keys: &'static str, desc: &'static str| {
            row()
                .gap_2()
                .items_center()
                .justify_between()
                .py(px(2.))
                .child(
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(3.))
                        .bg(rgba(0xffffff12))
                        .border_1()
                        .border_color(rgb(BORDER))
                        .text_size(px(11.))
                        .text_color(rgb(0xe8e4ec))
                        .whitespace_nowrap()
                        .child(keys),
                )
                .child(muted(desc).text_size(px(11.5)).whitespace_nowrap())
        };

        let camera_col = column()
            .flex_1()
            .gap(px(3.))
            .child(
                label("Camera")
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1(),
            )
            .child(key_row("Left drag", "Orbit"))
            .child(key_row("Shift + drag / Middle", "Pan (edge-glide)"))
            .child(key_row("Ctrl + drag", "Zoom"))
            .child(key_row("Wheel", "Zoom to cursor"))
            .child(key_row("Ctrl / Shift + Wheel", "Pan H / V"))
            .child(key_row("Double-click", "Center on surface"))
            .child(key_row("Home", "Frame all"))
            .child(key_row("F / .", "Frame selected"))
            .child(key_row("P / 0", "Jump to player"))
            .child(key_row("1 / 3 / 7 (+Ctrl)", "Axis views"))
            .child(key_row("5", "Orthographic"));

        let slice_col = column()
            .flex_1()
            .gap(px(3.))
            .child(
                label("Slicing & Map")
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pb_1(),
            )
            .child(key_row("C", "Cut ceilings"))
            .child(key_row("B / Shift+C", "Cut floors"))
            .child(key_row("[ / ]", "Ceiling down / up"))
            .child(key_row("Shift+[ / ]", "Floor down / up"))
            .child(key_row("Ctrl / Alt + slice", "0.5 m / 12 m step"))
            .child(key_row("Alt + Wheel", "Ceiling slice"))
            .child(key_row("Alt+Shift + Wheel", "Floor slice"))
            .child(key_row("\\", "Reset cuts"))
            .child(key_row("T", "Toggle triggers"))
            .child(key_row("M / Ctrl+P", "Fuzzy map picker"))
            .child(key_row("? / F1 / H", "Controls"));

        let mut legend = row()
            .flex_wrap()
            .gap_x_3()
            .gap_y_1()
            .pt_2()
            .border_t_1()
            .border_color(rgb(BORDER));
        for kind in [
            RegionKind::Boss,
            RegionKind::Hazard,
            RegionKind::Transition,
            RegionKind::Spawn,
            RegionKind::Invasion,
            RegionKind::Enemy,
            RegionKind::Trigger,
            RegionKind::Environment,
            RegionKind::Other,
        ] {
            legend = legend.child(
                row()
                    .gap(px(5.))
                    .items_center()
                    .child(div().size(px(8.)).rounded_full().bg(rgb(kind.rgb_hex())))
                    .child(muted(kind.label()).text_size(px(11.))),
            );
        }

        let card = div()
            .id("map3d-help-card")
            .w(px(560.))
            .max_w(px(620.))
            .p_3()
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                row()
                    .items_center()
                    .justify_between()
                    .pb_2()
                    .mb_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(label("3D Map Controls").font_weight(FontWeight::SEMIBOLD))
                    .child(
                        Button::new("map3d-help-close")
                            .xsmall()
                            .ghost()
                            .label("×")
                            .tooltip("Close · Esc")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.maps.map3d.show_help = false;
                                this.maps.map3d.focus_in(window, cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                row()
                    .gap_4()
                    .items_start()
                    .child(camera_col)
                    .child(slice_col),
            )
            .child(div().mt_3().child(legend));

        Some(
            div()
                .id("map3d-help-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x00000055))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.maps.map3d.show_help = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.notify();
                    }),
                )
                .child(card)
                .into_any_element(),
        )
    }

    /// Floating fuzzy-searchable map picker overlay inside the 3D viewport.
    pub(super) fn map3d_picker_overlay(
        &mut self,
        title: Title,
        maps: &Arc<[MapInfo]>,
        current_map: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.maps.map3d.map_picker_open {
            return None;
        }
        self.maps.map3d.map_picker_title = Some(title);
        if self.maps.map3d.map_picker_input.is_none() {
            let input =
                cx.new(|cx| InputState::new(window, cx).placeholder("Search maps by name or ID…"));
            let sub = cx.subscribe_in(
                &input,
                window,
                |this, state, event, window, cx| match event {
                    InputEvent::Change => {
                        this.maps.map3d.map_picker_query = state.read(cx).value().to_string();
                        this.maps.map3d.map_picker_cursor = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let Some(active_title) = this.maps.map3d.map_picker_title else {
                            return;
                        };
                        let Some(cat) = this.inspector_catalog_arc(active_title) else {
                            return;
                        };
                        let maps = cat.maps();
                        let matches = fuzzy_filter_maps(&maps, &this.maps.map3d.map_picker_query);
                        let idx = this
                            .maps
                            .map3d
                            .map_picker_cursor
                            .min(matches.len().saturating_sub(1));
                        if let Some(&map_idx) = matches.get(idx)
                            && let Some(info) = maps.get(map_idx)
                        {
                            let id = info.id.clone();
                            this.map3d_action(Map3dAction::SelectMap(active_title, id), cx);
                            this.maps.map3d.focus_in(window, cx);
                        }
                    }
                    _ => {}
                },
            );
            self.maps.map3d.map_picker_input = Some(input);
            self.maps.map3d.map_picker_sub = Some(sub);
        }

        let input = self.maps.map3d.map_picker_input.clone()?;
        if self.maps.map3d.map_picker_focus_pending {
            self.maps.map3d.map_picker_focus_pending = false;
            input.update(cx, |st, cx| {
                if !st.value().is_empty() {
                    st.set_value("", window, cx);
                }
                st.focus(window, cx);
            });
        }

        let query = self.maps.map3d.map_picker_query.clone();
        let filtered = fuzzy_filter_maps(maps, &query);
        let match_count = filtered.len();
        let total_count = maps.len();
        if match_count == 0 {
            self.maps.map3d.map_picker_cursor = 0;
        } else if self.maps.map3d.map_picker_cursor >= match_count {
            self.maps.map3d.map_picker_cursor = match_count - 1;
        }
        let cursor = self.maps.map3d.map_picker_cursor;
        let accent = self.ui.appearance.accent();
        let scroll = self.maps.map3d.map_picker_scroll.clone();

        let count_text = if query.trim().is_empty() {
            format!("{total_count}")
        } else {
            format!("{match_count}/{total_count}")
        };

        let mut list = column()
            .id("map3d-picker-list")
            .track_scroll(&scroll)
            .overflow_y_scroll()
            .max_h(px(360.))
            .gap(px(2.))
            .p_1();

        if filtered.is_empty() {
            list = list.child(
                div()
                    .px_2()
                    .py_3()
                    .child(muted("No matching maps").text_size(px(12.))),
            );
        } else {
            for (row_idx, &map_idx) in filtered.iter().take(200).enumerate() {
                let info = &maps[map_idx];
                let is_current = info.id == current_map;
                let is_cursor = row_idx == cursor;
                let map_id_click = info.id.clone();
                let display_name = info.name.clone().unwrap_or_else(|| info.id.clone());
                let show_id = info.name.is_some();

                list = list.child(
                    div()
                        .id(SharedString::from(format!("map3d-pick-row-{row_idx}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py(px(5.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .bg(if is_cursor {
                            rgba(0xffffff18)
                        } else {
                            rgba(0x00000000)
                        })
                        .hover(|s| s.bg(rgba(0xffffff14)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.map3d_action(
                                Map3dAction::SelectMap(title, map_id_click.clone()),
                                cx,
                            );
                            this.maps.map3d.focus_in(window, cx);
                        }))
                        .child(div().size(px(6.)).rounded_full().bg(if is_current {
                            rgb(accent)
                        } else {
                            rgba(0x00000000)
                        }))
                        .child(
                            label(display_name)
                                .text_size(px(12.5))
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .when(show_id, |el| {
                            el.child(muted(info.id.clone()).text_size(px(11.)))
                        }),
                );
            }
        }

        let picker_card = div()
            .id("map3d-picker-card")
            .absolute()
            .top_2()
            .left_2()
            .w(px(360.))
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                match e.keystroke.key.as_str() {
                    "escape" => {
                        this.maps.map3d.map_picker_open = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "down" => {
                        if match_count > 0 {
                            let next = (this.maps.map3d.map_picker_cursor + 1) % match_count;
                            this.maps.map3d.map_picker_cursor = next;
                            this.maps.map3d.map_picker_scroll.scroll_to_item(next);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    "up" => {
                        if match_count > 0 {
                            let next = this
                                .maps
                                .map3d
                                .map_picker_cursor
                                .checked_sub(1)
                                .unwrap_or(match_count - 1);
                            this.maps.map3d.map_picker_cursor = next;
                            this.maps.map3d.map_picker_scroll.scroll_to_item(next);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .child(
                row()
                    .gap_2()
                    .items_center()
                    .p_2()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(Input::new(&input).small().flex_1())
                    .child(muted(count_text).text_size(px(11.))),
            )
            .child(list);

        Some(
            div()
                .id("map3d-picker-backdrop")
                .absolute()
                .inset_0()
                .bg(rgba(0x00000040))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.maps.map3d.map_picker_open = false;
                        this.maps.map3d.focus_in(window, cx);
                        cx.notify();
                    }),
                )
                .child(picker_card)
                .into_any_element(),
        )
    }
}
