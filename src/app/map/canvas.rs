use super::*;

impl Desktop {
    /// The map canvas pane body.
    pub(in crate::app) fn map_canvas(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = context.game;
        #[cfg(feature = "viewer3d")]
        if self.map_view(game).view_3d {
            return self.map3d_canvas(game, window, cx);
        }
        let Some(geometry) = self.geometry(game) else {
            return muted("This map could not be loaded.").into_any_element();
        };
        if std::mem::take(&mut self.maps.reattached) {
            self.save_instances(cx);
        }
        let visible = self.visible_places(game, &geometry);
        let hit_visible = visible.clone();
        let shown = visible.len();
        let accent = self.ui.appearance.accent();
        let key = format!(
            "map-canvas-{game:?}-{:?}",
            window.window_handle().window_id()
        );
        let bounds_cell = self
            .ui
            .bounds
            .entry(key.clone())
            .or_insert_with(|| Rc::new(Cell::new(Bounds::default())))
            .clone();
        // Advance a camera glide toward a picked place.
        {
            let view = self.map_view(game);
            if let Some((from, start, to)) = view.glide {
                let t = (start.elapsed().as_secs_f32() / 0.35).min(1.);
                let e = 1. - (1. - t).powi(3);
                view.center = [
                    from[0] + (to[0] - from[0]) * e,
                    from[1] + (to[1] - from[1]) * e,
                ];
                if t >= 1. {
                    view.glide = None;
                } else {
                    window.request_animation_frame();
                }
            }
        }
        let states: Vec<(Option<ProgressState>, bool)> = visible
            .iter()
            .map(|i| (self.effective(&geometry, *i), self.manual(&geometry, *i).1))
            .collect();
        let view = self
            .maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default();
        let selected = view.selected;
        let hovered = view.hovered;
        let area = view.area.clone();
        let all_routes = view.all_routes;
        let camera = (view.center, view.scale);
        let auto = (view.auto, view.fit_size);
        let fit_bounds = geometry.area_bounds(area.as_deref());
        let trail = if view.show_trail {
            view.trail.clone()
        } else {
            Vec::new()
        };
        let player = self.player_on_map(game, &geometry);
        let paint_geometry = geometry.clone();
        let desktop = cx.entity().downgrade();
        let capture = bounds_cell.clone();
        let canvas = canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                capture.set(bounds);
                let geometry = paint_geometry;
                let (mut center, mut scale) = camera;
                let view_size = bounds.size;
                let now = [f32::from(view_size.width), f32::from(view_size.height)];
                if (scale <= 0. || (auto.0 && now != auto.1)) && now[0] > 1. {
                    let (min, max) = fit_bounds;
                    let w = (max[0] - min[0]).max(20.);
                    let h = (max[1] - min[1]).max(20.);
                    scale = (f32::from(view_size.width) / w).min(f32::from(view_size.height) / h)
                        * 0.88;
                    center = [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
                    if let Some(desktop) = desktop.upgrade() {
                        desktop.update(cx, |this, _| {
                            let view = this.map_view(game);
                            view.scale = scale;
                            view.center = center;
                            view.fit_size = now;
                        });
                    }
                    // Filters that depend on zoom need one more frame.
                    window.request_animation_frame();
                }
                let origin = bounds.origin;
                let half = point(view_size.width / 2., view_size.height / 2.);
                let to_screen = |p: [f32; 2]| -> Point<Pixels> {
                    point(
                        origin.x + half.x + px((p[0] - center[0]) * scale),
                        origin.y + half.y - px((p[1] - center[1]) * scale),
                    )
                };
                window.paint_quad(fill(bounds, rgb(0x0c0c0f)));
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    // Areas: soft fills with an outline; the selected area pops.
                    for shape in &geometry.areas {
                        let mut path = PathBuilder::fill();
                        for (i, p) in shape.outline.iter().enumerate() {
                            if i == 0 {
                                path.move_to(to_screen(*p));
                            } else {
                                path.line_to(to_screen(*p));
                            }
                        }
                        path.close();
                        let focused = area.as_deref() == Some(shape.id.as_str());
                        let dim = area.is_some() && !focused;
                        if let Ok(path) = path.build() {
                            window
                                .paint_path(path, rgba(if dim { 0x1c1b2230 } else { 0x1f1e27c0 }));
                        }
                        let mut line = PathBuilder::stroke(px(1.));
                        for (i, p) in shape.outline.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        line.close();
                        if let Ok(line) = line.build() {
                            window.paint_path(
                                line,
                                rgba(if focused {
                                    (accent << 8) | 0xc0
                                } else {
                                    0x45434d90
                                }),
                            );
                        }
                    }
                    // Routes: every route faint, the selected place's routes bright.
                    for route in &geometry.routes {
                        let connected =
                            selected.is_some() && (route.from == selected || route.to == selected);
                        if !all_routes && !connected {
                            continue;
                        }
                        let mut line = PathBuilder::stroke(px(if connected { 2.5 } else { 1.2 }));
                        if route.one_way {
                            line = line.dash_array(&[px(5.), px(4.)]);
                        }
                        for (i, p) in route.points.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        if let Ok(line) = line.build() {
                            window.paint_path(
                                line,
                                rgba(if connected {
                                    (accent << 8) | 0xff
                                } else {
                                    0x6e768155
                                }),
                            );
                        }
                    }
                    let text_style = window.text_style();
                    // Labels are placed greedily: each tries a few spots and is left
                    // out if every spot would cover a pin or a label already placed.
                    let mut taken: Vec<Bounds<Pixels>> = visible
                        .iter()
                        .map(|index| {
                            let at = to_screen(geometry.places[*index]);
                            let r = px((5. + scale * 0.6).clamp(7., 13.));
                            Bounds::new(point(at.x - r, at.y - r), size(r * 2., r * 2.))
                        })
                        .collect();
                    let mut label = |window: &mut Window,
                                     cx: &mut App,
                                     text: &str,
                                     at: Point<Pixels>,
                                     offsets: &[f32],
                                     color: u32,
                                     size_px: f32,
                                     always: bool| {
                        let run = TextRun {
                            len: text.len(),
                            font: text_style.font(),
                            color: rgb(color).into(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            SharedString::from(text.to_owned()),
                            px(size_px),
                            &[run],
                            None,
                        );
                        let width = line.width;
                        let height = px(size_px * 1.3);
                        let spot = offsets
                            .iter()
                            .map(|dy| {
                                Bounds::new(
                                    point(at.x - width / 2., at.y + px(*dy)),
                                    size(width, height),
                                )
                            })
                            .find(|b| always || !taken.iter().any(|t| t.intersects(b)));
                        if let Some(spot) = spot {
                            taken.push(spot);
                            let _ =
                                line.paint(spot.origin, height, TextAlign::Left, None, window, cx);
                        }
                    };
                    // Area names when zoomed out enough to need orientation,
                    // larger areas first so they keep their names.
                    if area.is_none() && scale < 6. {
                        let mut shapes: Vec<&AreaShape> = geometry.areas.iter().collect();
                        shapes.sort_by(|a, b| {
                            let extent = |s: &AreaShape| {
                                let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
                                for p in &s.outline {
                                    for i in 0..2 {
                                        lo[i] = lo[i].min(p[i]);
                                        hi[i] = hi[i].max(p[i]);
                                    }
                                }
                                (hi[0] - lo[0]) * (hi[1] - lo[1])
                            };
                            extent(b).total_cmp(&extent(a))
                        });
                        for shape in shapes {
                            let at = to_screen(shape.center);
                            label(
                                window,
                                cx,
                                &shape.name,
                                at,
                                &[-16., -28., -4., -40.],
                                0x8b8794,
                                11.,
                                false,
                            );
                        }
                    }
                    // Pins, drawn so the selected and hovered pins land on top.
                    let mut order: Vec<usize> = (0..visible.len()).collect();
                    order.sort_by_key(|i| {
                        let index = visible[*i];
                        (Some(index) == selected, Some(index) == hovered)
                    });
                    let radius = (5. + scale * 0.6).clamp(7., 13.);
                    for i in order {
                        let index = visible[i];
                        let place = &geometry.pack.places[index];
                        let at = to_screen(geometry.places[index]);
                        if !bounds.dilate(px(20.)).contains(&at) {
                            continue;
                        }
                        let (state, goal) = states[i];
                        let done = is_done(state);
                        let active = Some(index) == selected || Some(index) == hovered;
                        let r = if active { radius + 3. } else { radius };
                        let pin = Bounds::new(
                            point(at.x - px(r), at.y - px(r)),
                            size(px(r * 2.), px(r * 2.)),
                        );
                        let color = tint(place.icon);
                        window.paint_quad(quad(
                            pin,
                            px(r),
                            rgba((color << 8) | if done { 0x40 } else { 0xff }),
                            px(if active || goal { 2. } else { 1. }),
                            rgb(if Some(index) == selected {
                                0xffffff
                            } else if goal {
                                accent
                            } else {
                                0x09090b
                            }),
                            BorderStyle::Solid,
                        ));
                        let glyph = Bounds::new(
                            point(at.x - px(r * 0.6), at.y - px(r * 0.6)),
                            size(px(r * 1.2), px(r * 1.2)),
                        );
                        let _ = window.paint_svg(
                            glyph,
                            SharedString::from(format!("map-icons/{}.svg", icon_name(place.icon))),
                            None,
                            TransformationMatrix::unit(),
                            rgba(if done { 0x09090b90 } else { 0x09090bff }).into(),
                            cx,
                        );
                        if done {
                            let check = Bounds::new(
                                point(at.x + px(r * 0.3), at.y - px(r * 1.1)),
                                size(px(r), px(r)),
                            );
                            window.paint_quad(quad(
                                check,
                                px(r / 2.),
                                rgb(0x5cc98a),
                                px(0.),
                                rgb(0x5cc98a),
                                BorderStyle::Solid,
                            ));
                        }
                        if active || scale > 9. {
                            label(
                                window,
                                cx,
                                &place.name,
                                at,
                                &[r + 2., -(r + 2.) - 16., r + 16.],
                                if active { 0xf4f1f5 } else { 0xb7b3c0 },
                                12.,
                                active,
                            );
                        }
                    }
                    // The walked trail: a thin dotted line of position estimates.
                    if trail.len() > 1 {
                        let mut line = PathBuilder::stroke(px(2.)).dash_array(&[px(2.), px(3.)]);
                        for (i, p) in trail.iter().enumerate() {
                            if i == 0 {
                                line.move_to(to_screen(*p));
                            } else {
                                line.line_to(to_screen(*p));
                            }
                        }
                        if let Ok(line) = line.build() {
                            window.paint_path(line, rgba(0x6cb6ffc0));
                        }
                    }
                    // You are here: a halo, a white dot and a label.
                    if let Some((at, _)) = player {
                        let at = to_screen(at);
                        let halo = 16.;
                        window.paint_quad(quad(
                            Bounds::new(
                                point(at.x - px(halo), at.y - px(halo)),
                                size(px(halo * 2.), px(halo * 2.)),
                            ),
                            px(halo),
                            rgba(0x6cb6ff33),
                            px(0.),
                            rgb(0x6cb6ff),
                            BorderStyle::Solid,
                        ));
                        let r = 7.;
                        window.paint_quad(quad(
                            Bounds::new(
                                point(at.x - px(r), at.y - px(r)),
                                size(px(r * 2.), px(r * 2.)),
                            ),
                            px(r),
                            rgb(0xffffff),
                            px(3.),
                            rgb(0x6cb6ff),
                            BorderStyle::Solid,
                        ));
                        label(window, cx, "You", at, &[-30.], 0xffffff, 12., true);
                    }
                });
            },
        )
        .size_full();
        let hit_geometry = geometry.clone();
        let hit_bounds = bounds_cell.clone();
        let screen_to_world = move |this: &Desktop, position: Point<Pixels>| -> Option<[f32; 2]> {
            let view = this.maps.views.get(veyveytool_core::route::game_id(game))?;
            let bounds = hit_bounds.get();
            let half = point(bounds.size.width / 2., bounds.size.height / 2.);
            Some([
                view.center[0] + f32::from(position.x - bounds.origin.x - half.x) / view.scale,
                view.center[1] - f32::from(position.y - bounds.origin.y - half.y) / view.scale,
            ])
        };
        let pick = {
            let screen_to_world = screen_to_world.clone();
            move |this: &Desktop, position: Point<Pixels>| -> Option<usize> {
                let view = this.maps.views.get(veyveytool_core::route::game_id(game))?;
                let at = screen_to_world(this, position)?;
                let reach = 14. / view.scale.max(0.01);
                hit_visible
                    .iter()
                    .map(|i| {
                        let p = hit_geometry.places[*i];
                        (*i, (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2))
                    })
                    .filter(|(_, d)| *d <= reach * reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(i, _)| i)
            }
        };
        let zoom_at = {
            let screen_to_world = screen_to_world.clone();
            move |this: &mut Desktop, position: Point<Pixels>, factor: f32| {
                let Some(before) = screen_to_world(this, position) else {
                    return;
                };
                let view = this.map_view(game);
                view.glide = None;
                view.auto = false;
                view.scale = (view.scale * factor).clamp(0.05, 60.);
                let after = screen_to_world(this, position).unwrap_or(before);
                let view = this.map_view(game);
                view.center[0] += before[0] - after[0];
                view.center[1] += before[1] - after[1];
            }
        };
        let zoom_pinch = zoom_at.clone();
        let pick_move = pick.clone();
        div()
            .id(SharedString::from(key))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if hovered.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .child(canvas)
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(20.));
                if event.modifiers.control || event.modifiers.platform {
                    // Ctrl+wheel, and Windows/X11 touchpad pinches, zoom.
                    zoom_at(this, event.position, (f32::from(delta.y) * 0.004).exp());
                } else {
                    let view = this.map_view(game);
                    view.glide = None;
                    view.auto = false;
                    let scale = view.scale.max(0.01);
                    view.center[0] -= f32::from(delta.x) / scale;
                    view.center[1] += f32::from(delta.y) / scale;
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                zoom_pinch(this, event.position, 1. + event.delta);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    let view = this.map_view(game);
                    view.glide = None;
                    view.drag = Some((event.position, view.center, false));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if this.workspaces.pan.is_some() {
                        return;
                    }
                    let view = this.map_view(game);
                    view.glide = None;
                    view.drag = Some((event.position, view.center, true));
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if this.workspaces.pan.is_some() || this.workspaces.drag.is_some() {
                    this.map_view(game).drag = None;
                    return;
                }
                let hovered = pick_move(this, event.position);
                let view = this.map_view(game);
                let mut changed = view.hovered != hovered;
                view.hovered = hovered;
                if let Some((start, center, moved)) = &mut view.drag {
                    if !matches!(
                        event.pressed_button,
                        Some(MouseButton::Left | MouseButton::Middle)
                    ) {
                        view.drag = None;
                    } else {
                        let delta = event.position - *start;
                        if !*moved && (f32::from(delta.x).abs() + f32::from(delta.y).abs()) > 4. {
                            *moved = true;
                        }
                        if *moved {
                            view.auto = false;
                            let scale = view.scale.max(0.01);
                            view.center = [
                                center[0] - f32::from(delta.x) / scale,
                                center[1] + f32::from(delta.y) / scale,
                            ];
                            changed = true;
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                    this.map_view(game).drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    let drag = this.map_view(game).drag.take();
                    if drag.is_some_and(|(_, _, moved)| !moved) {
                        let index = pick(this, event.position);
                        this.map_action(MapAction::Select(game, index, false), window, cx);
                    }
                    cx.notify();
                }),
            )
            .child(
                // Zoom controls float over the canvas like a map app's.
                column()
                    .absolute()
                    .right(px(10.))
                    .bottom(px(10.))
                    .gap_1()
                    .children(player.map(|_| {
                        self.icon_button(
                            format!("map-find-me-{game:?}"),
                            "person",
                            "Center on the player",
                            Action::Map(MapAction::FindMe(game)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE))
                    }))
                    .child(
                        self.icon_button(
                            format!("map-zoom-in-{game:?}"),
                            "add",
                            "Zoom in · pinch or Ctrl+scroll",
                            Action::Map(MapAction::Zoom(game, 1.4)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    )
                    .child(
                        self.icon_button(
                            format!("map-zoom-out-{game:?}"),
                            "remove",
                            "Zoom out",
                            Action::Map(MapAction::Zoom(game, 1. / 1.4)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    )
                    .child(
                        self.icon_button(
                            format!("map-fit-{game:?}"),
                            "target",
                            "Fit to view",
                            Action::Map(MapAction::Fit(game)),
                            true,
                            cx,
                        )
                        .bg(rgb(SURFACE)),
                    ),
            )
            .child(
                row()
                    .absolute()
                    .left(px(10.))
                    .bottom(px(10.))
                    .px_2()
                    .py_1()
                    .gap_2()
                    .rounded_md()
                    .bg(rgba((SURFACE << 8) | 0xd0))
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(if shown == 0 {
                        self.no_matches(context, Field::Filter, cx)
                    } else {
                        label(format!("{shown} shown")).into_any_element()
                    })
                    .children(player.map(|(_, near)| {
                        row()
                            .gap_1()
                            .child(div().size(px(6.)).rounded_full().bg(rgb(0x6cb6ff)))
                            .child(format!("Near {}", geometry.pack.places[near].name))
                    }))
                    .children(
                        self.snapshot
                            .map
                            .as_ref()
                            .filter(|m| m.game == geometry.game)
                            .map(|_| {
                                row()
                                    .gap_1()
                                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x5cc98a)))
                                    .child("Live progress")
                            }),
                    ),
            )
            .into_any_element()
    }
}
