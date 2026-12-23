use super::*;

/// Advance a cubic ease-out camera glide; returns `(center, finished)`.
fn advance_glide(from: [f32; 2], to: [f32; 2], elapsed_secs: f32) -> ([f32; 2], bool) {
    let t = (elapsed_secs / 0.35).clamp(0., 1.);
    let e = 1. - (1. - t).powi(3);
    let center = [
        from[0] + (to[0] - from[0]) * e,
        from[1] + (to[1] - from[1]) * e,
    ];
    (center, t >= 1.)
}

/// Camera `(center, scale)` that fits `fit_bounds` into `view_size` with margin.
fn fit_camera(fit_bounds: ([f32; 2], [f32; 2]), view_size: [f32; 2]) -> ([f32; 2], f32) {
    let (min, max) = fit_bounds;
    let w = (max[0] - min[0]).max(20.);
    let h = (max[1] - min[1]).max(20.);
    let scale = (view_size[0] / w).min(view_size[1] / h) * 0.88;
    let center = [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.];
    (center, scale)
}

fn pin_radius(scale: f32) -> f32 {
    (5. + scale * 0.6).clamp(7., 13.)
}

fn clamp_map_scale(scale: f32, factor: f32) -> f32 {
    (scale * factor).clamp(0.05, 60.)
}

fn area_extent(outline: &[[f32; 2]]) -> f32 {
    if outline.is_empty() {
        return 0.;
    }
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for p in outline {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (hi[0] - lo[0]) * (hi[1] - lo[1])
}

fn screen_to_world_point(
    bounds: Bounds<Pixels>,
    center: [f32; 2],
    scale: f32,
    position: Point<Pixels>,
) -> [f32; 2] {
    let half = point(bounds.size.width / 2., bounds.size.height / 2.);
    [
        center[0] + f32::from(position.x - bounds.origin.x - half.x) / scale,
        center[1] - f32::from(position.y - bounds.origin.y - half.y) / scale,
    ]
}

fn pick_nearest_place(
    places: &[[f32; 2]],
    visible: &[usize],
    at: [f32; 2],
    scale: f32,
) -> Option<usize> {
    let reach = 14. / scale.max(0.01);
    visible
        .iter()
        .map(|i| {
            let p = places[*i];
            (*i, (p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2))
        })
        .filter(|(_, d)| *d <= reach * reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

struct MapTransform {
    origin: Point<Pixels>,
    half: Point<Pixels>,
    center: [f32; 2],
    scale: f32,
}

impl MapTransform {
    fn new(bounds: Bounds<Pixels>, center: [f32; 2], scale: f32) -> Self {
        Self {
            origin: bounds.origin,
            half: point(bounds.size.width / 2., bounds.size.height / 2.),
            center,
            scale,
        }
    }

    fn to_screen(&self, p: [f32; 2]) -> Point<Pixels> {
        point(
            self.origin.x + self.half.x + px((p[0] - self.center[0]) * self.scale),
            self.origin.y + self.half.y - px((p[1] - self.center[1]) * self.scale),
        )
    }
}

/// Greedy screen-space label collision tracker: each label tries candidate
/// vertical offsets and is omitted if every spot overlaps a pin or prior label.
struct MapLabelPlacer {
    taken: Vec<Bounds<Pixels>>,
}

impl MapLabelPlacer {
    fn for_pins(geometry: &Geometry, visible: &[usize], transform: &MapTransform) -> Self {
        let r = px(pin_radius(transform.scale));
        let taken = visible
            .iter()
            .map(|index| {
                let at = transform.to_screen(geometry.places[*index]);
                Bounds::new(point(at.x - r, at.y - r), size(r * 2., r * 2.))
            })
            .collect();
        Self { taken }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        window: &mut Window,
        cx: &mut App,
        text: &str,
        at: Point<Pixels>,
        offsets: &[f32],
        color: u32,
        size_px: f32,
        always: bool,
    ) {
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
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
            .find(|b| always || !self.taken.iter().any(|t| t.intersects(b)));
        if let Some(spot) = spot {
            self.taken.push(spot);
            let _ = line.paint(spot.origin, height, TextAlign::Left, None, window, cx);
        }
    }
}

struct MapPaintData {
    geometry: Rc<Geometry>,
    visible: Vec<usize>,
    states: Vec<(Option<ProgressState>, bool)>,
    selected: Option<usize>,
    hovered: Option<usize>,
    area: Option<String>,
    all_routes: bool,
    trail: Vec<[f32; 2]>,
    player: Option<([f32; 2], usize)>,
    accent: u32,
}

fn paint_map_areas(
    window: &mut Window,
    geometry: &Geometry,
    transform: &MapTransform,
    area: Option<&str>,
    accent: u32,
) {
    for shape in &geometry.areas {
        let mut path = PathBuilder::fill();
        for (i, p) in shape.outline.iter().enumerate() {
            if i == 0 {
                path.move_to(transform.to_screen(*p));
            } else {
                path.line_to(transform.to_screen(*p));
            }
        }
        path.close();
        let focused = area == Some(shape.id.as_str());
        let dim = area.is_some() && !focused;
        if let Ok(path) = path.build() {
            window.paint_path(path, rgba(if dim { 0x1c1b2230 } else { 0x1f1e27c0 }));
        }
        let mut line = PathBuilder::stroke(px(1.));
        for (i, p) in shape.outline.iter().enumerate() {
            if i == 0 {
                line.move_to(transform.to_screen(*p));
            } else {
                line.line_to(transform.to_screen(*p));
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
}

fn paint_map_routes(
    window: &mut Window,
    geometry: &Geometry,
    transform: &MapTransform,
    selected: Option<usize>,
    all_routes: bool,
    accent: u32,
) {
    for route in &geometry.routes {
        let connected = selected.is_some() && (route.from == selected || route.to == selected);
        if !all_routes && !connected {
            continue;
        }
        let mut line = PathBuilder::stroke(px(if connected { 2.5 } else { 1.2 }));
        if route.one_way {
            line = line.dash_array(&[px(5.), px(4.)]);
        }
        for (i, p) in route.points.iter().enumerate() {
            if i == 0 {
                line.move_to(transform.to_screen(*p));
            } else {
                line.line_to(transform.to_screen(*p));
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
}

fn paint_area_labels(
    window: &mut Window,
    cx: &mut App,
    geometry: &Geometry,
    transform: &MapTransform,
    labels: &mut MapLabelPlacer,
) {
    let mut shapes: Vec<&AreaShape> = geometry.areas.iter().collect();
    shapes.sort_by(|a, b| area_extent(&b.outline).total_cmp(&area_extent(&a.outline)));
    for shape in shapes {
        let at = transform.to_screen(shape.center);
        labels.paint(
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

fn paint_map_pins(
    window: &mut Window,
    cx: &mut App,
    bounds: Bounds<Pixels>,
    data: &MapPaintData,
    transform: &MapTransform,
    labels: &mut MapLabelPlacer,
) {
    let mut order: Vec<usize> = (0..data.visible.len()).collect();
    order.sort_by_key(|i| {
        let index = data.visible[*i];
        (Some(index) == data.selected, Some(index) == data.hovered)
    });
    let radius = pin_radius(transform.scale);
    for i in order {
        let index = data.visible[i];
        let place = &data.geometry.pack.places[index];
        let at = transform.to_screen(data.geometry.places[index]);
        if !bounds.dilate(px(20.)).contains(&at) {
            continue;
        }
        let (state, goal) = data.states[i];
        let done = is_done(state);
        let active = Some(index) == data.selected || Some(index) == data.hovered;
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
            rgb(if Some(index) == data.selected {
                0xffffff
            } else if goal {
                data.accent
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
        if active || transform.scale > 9. {
            labels.paint(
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
}

fn paint_trail_and_player(
    window: &mut Window,
    cx: &mut App,
    trail: &[[f32; 2]],
    player: Option<([f32; 2], usize)>,
    transform: &MapTransform,
    labels: &mut MapLabelPlacer,
) {
    if trail.len() > 1 {
        let mut line = PathBuilder::stroke(px(2.)).dash_array(&[px(2.), px(3.)]);
        for (i, p) in trail.iter().enumerate() {
            if i == 0 {
                line.move_to(transform.to_screen(*p));
            } else {
                line.line_to(transform.to_screen(*p));
            }
        }
        if let Ok(line) = line.build() {
            window.paint_path(line, rgba(0x6cb6ffc0));
        }
    }
    if let Some((at, _)) = player {
        let at = transform.to_screen(at);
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
        labels.paint(window, cx, "You", at, &[-30.], 0xffffff, 12., true);
    }
}

fn paint_map_scene(
    data: &MapPaintData,
    bounds: Bounds<Pixels>,
    center: [f32; 2],
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let transform = MapTransform::new(bounds, center, scale);
    window.paint_quad(fill(bounds, rgb(0x0c0c0f)));
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        paint_map_areas(
            window,
            &data.geometry,
            &transform,
            data.area.as_deref(),
            data.accent,
        );
        paint_map_routes(
            window,
            &data.geometry,
            &transform,
            data.selected,
            data.all_routes,
            data.accent,
        );
        let mut labels = MapLabelPlacer::for_pins(&data.geometry, &data.visible, &transform);
        // Area names when zoomed out enough to need orientation,
        // larger areas first so they keep their names.
        if data.area.is_none() && scale < 6. {
            paint_area_labels(window, cx, &data.geometry, &transform, &mut labels);
        }
        paint_map_pins(window, cx, bounds, data, &transform, &mut labels);
        paint_trail_and_player(
            window,
            cx,
            &data.trail,
            data.player,
            &transform,
            &mut labels,
        );
    });
}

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
        self.advance_map_glide(game, window);
        let states: Vec<(Option<ProgressState>, bool)> = visible
            .iter()
            .map(|i| (self.effective(&geometry, *i), self.manual(&geometry, *i).1))
            .collect();
        let player = self.player_on_map(game, &geometry);
        let view = self
            .maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default();
        let hovered = view.hovered;
        let camera = (view.center, view.scale);
        let auto = (view.auto, view.fit_size);
        let fit_bounds = geometry.area_bounds(view.area.as_deref());
        let paint_data = MapPaintData {
            geometry: geometry.clone(),
            visible,
            states,
            selected: view.selected,
            hovered,
            area: view.area.clone(),
            all_routes: view.all_routes,
            trail: if view.show_trail {
                view.trail.clone()
            } else {
                Vec::new()
            },
            player,
            accent,
        };
        let canvas = self.map_canvas_element(
            game,
            paint_data,
            camera,
            auto,
            fit_bounds,
            bounds_cell.clone(),
            cx,
        );
        let container = div()
            .id(SharedString::from(key))
            .relative()
            .size_full()
            .overflow_hidden()
            .cursor(if hovered.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .child(canvas);
        let container = Self::attach_map_canvas_input(
            container,
            game,
            geometry.clone(),
            hit_visible,
            bounds_cell,
            cx,
        );
        container
            .child(self.map_zoom_controls(game, player.is_some(), cx))
            .child(self.map_status_bar(context, &geometry, shown, player, cx))
            .into_any_element()
    }

    fn advance_map_glide(&mut self, game: Game, window: &mut Window) {
        let view = self.map_view(game);
        if let Some((from, start, to)) = view.glide {
            let (center, finished) = advance_glide(from, to, start.elapsed().as_secs_f32());
            view.center = center;
            if finished {
                view.glide = None;
            } else {
                window.request_animation_frame();
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn map_canvas_element(
        &self,
        game: Game,
        paint_data: MapPaintData,
        camera: ([f32; 2], f32),
        auto: (bool, [f32; 2]),
        fit_bounds: ([f32; 2], [f32; 2]),
        bounds_cell: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let desktop = cx.entity().downgrade();
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                bounds_cell.set(bounds);
                let (mut center, mut scale) = camera;
                let now = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
                if (scale <= 0. || (auto.0 && now != auto.1)) && now[0] > 1. {
                    let fitted = fit_camera(fit_bounds, now);
                    center = fitted.0;
                    scale = fitted.1;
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
                paint_map_scene(&paint_data, bounds, center, scale, window, cx);
            },
        )
        .size_full()
        .into_any_element()
    }

    fn map_screen_to_world(
        &self,
        game: Game,
        bounds_cell: &Cell<Bounds<Pixels>>,
        position: Point<Pixels>,
    ) -> Option<[f32; 2]> {
        let view = self.maps.views.get(veyveytool_core::route::game_id(game))?;
        Some(screen_to_world_point(
            bounds_cell.get(),
            view.center,
            view.scale,
            position,
        ))
    }

    fn map_pick_place(
        &self,
        game: Game,
        geometry: &Geometry,
        visible: &[usize],
        bounds_cell: &Cell<Bounds<Pixels>>,
        position: Point<Pixels>,
    ) -> Option<usize> {
        let view = self.maps.views.get(veyveytool_core::route::game_id(game))?;
        let at = self.map_screen_to_world(game, bounds_cell, position)?;
        pick_nearest_place(&geometry.places, visible, at, view.scale)
    }

    fn map_zoom_at(
        &mut self,
        game: Game,
        bounds_cell: &Cell<Bounds<Pixels>>,
        position: Point<Pixels>,
        factor: f32,
    ) {
        let Some(before) = self.map_screen_to_world(game, bounds_cell, position) else {
            return;
        };
        let view = self.map_view(game);
        view.glide = None;
        view.auto = false;
        view.scale = clamp_map_scale(view.scale, factor);
        let after = self
            .map_screen_to_world(game, bounds_cell, position)
            .unwrap_or(before);
        let view = self.map_view(game);
        view.center[0] += before[0] - after[0];
        view.center[1] += before[1] - after[1];
    }

    fn attach_map_canvas_input(
        el: Stateful<Div>,
        game: Game,
        geometry: Rc<Geometry>,
        visible: Vec<usize>,
        bounds_cell: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let scroll_bounds = bounds_cell.clone();
        let pinch_bounds = bounds_cell.clone();
        let move_bounds = bounds_cell.clone();
        let move_geometry = geometry.clone();
        let move_visible = visible.clone();
        el.on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
            let delta = event.delta.pixel_delta(px(20.));
            if event.modifiers.control || event.modifiers.platform {
                // Ctrl+wheel, and Windows/X11 touchpad pinches, zoom.
                this.map_zoom_at(
                    game,
                    &scroll_bounds,
                    event.position,
                    (f32::from(delta.y) * 0.004).exp(),
                );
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
            this.map_zoom_at(game, &pinch_bounds, event.position, 1. + event.delta);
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
            let hovered = this.map_pick_place(
                game,
                &move_geometry,
                &move_visible,
                &move_bounds,
                event.position,
            );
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
                    let index = this.map_pick_place(
                        game,
                        &geometry,
                        &visible,
                        &bounds_cell,
                        event.position,
                    );
                    this.map_action(MapAction::Select(game, index, false), window, cx);
                }
                cx.notify();
            }),
        )
    }

    fn map_zoom_controls(&self, game: Game, has_player: bool, cx: &Context<Self>) -> Div {
        // Zoom controls float over the canvas like a map app's.
        column()
            .absolute()
            .right(px(10.))
            .bottom(px(10.))
            .gap_1()
            .children(has_player.then(|| {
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
            )
    }

    fn map_status_bar(
        &mut self,
        context: FeatureContext,
        geometry: &Geometry,
        shown: usize,
        player: Option<([f32; 2], usize)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let count_el = if shown == 0 {
            self.no_matches(context, Field::Filter, cx)
        } else {
            label(format!("{shown} shown")).into_any_element()
        };
        let live_progress = self
            .snapshot
            .map
            .as_ref()
            .is_some_and(|m| m.game == geometry.game);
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
            .child(count_el)
            .children(player.map(|(_, near)| {
                row()
                    .gap_1()
                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x6cb6ff)))
                    .child(format!("Near {}", geometry.pack.places[near].name))
            }))
            .children(live_progress.then(|| {
                row()
                    .gap_1()
                    .child(div().size(px(6.)).rounded_full().bg(rgb(0x5cc98a)))
                    .child("Live progress")
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Bounds, MapTransform, advance_glide, area_extent, clamp_map_scale, fit_camera,
        pick_nearest_place, pin_radius, point, px, screen_to_world_point, size,
    };

    #[test]
    fn glide_eases_out_and_finishes_at_target() {
        let (start, done0) = advance_glide([0., 10.], [100., -10.], 0.);
        assert_eq!(start, [0., 10.]);
        assert!(!done0);

        let (mid, done_mid) = advance_glide([0., 10.], [100., -10.], 0.175);
        assert!(!done_mid);
        assert!(
            mid[0] > 50.,
            "cubic ease-out should be past halfway: {mid:?}"
        );

        let (end, done_end) = advance_glide([0., 10.], [100., -10.], 0.5);
        assert_eq!(end, [100., -10.]);
        assert!(done_end);
    }

    #[test]
    fn fit_camera_centers_bounds_with_padding_and_min_extent() {
        let (center, scale) = fit_camera(([-100., -50.], [100., 50.]), [400., 200.]);
        assert_eq!(center, [0., 0.]);
        assert!((scale - 1.76).abs() < 1e-4);

        // Degenerate bounds clamp to 20x20 minimum extent.
        let (tiny_center, tiny_scale) = fit_camera(([5., 5.], [5., 5.]), [200., 100.]);
        assert_eq!(tiny_center, [5., 5.]);
        assert!((tiny_scale - 4.4).abs() < 1e-4);
    }

    #[test]
    fn screen_and_world_coordinates_round_trip() {
        let bounds = Bounds::new(point(px(20.), px(40.)), size(px(800.), px(600.)));
        let center = [12.5, -7.25];
        let scale = 4.0;
        let world = [30.0, 15.0];
        let screen = MapTransform::new(bounds, center, scale).to_screen(world);
        let back = screen_to_world_point(bounds, center, scale, screen);
        assert!((back[0] - world[0]).abs() < 1e-4);
        assert!((back[1] - world[1]).abs() < 1e-4);
    }

    #[test]
    fn pick_nearest_place_respects_reach_and_visibility() {
        let places = [[0., 0.], [2., 0.], [50., 50.]];
        // At scale 2.0, reach is 7.0 world units.
        assert_eq!(
            pick_nearest_place(&places, &[0, 1, 2], [1.6, 0.2], 2.0),
            Some(1)
        );
        // Hidden place index 1 is ignored even if closer.
        assert_eq!(
            pick_nearest_place(&places, &[0, 2], [1.6, 0.2], 2.0),
            Some(0)
        );
        // Outside reach returns None.
        assert_eq!(
            pick_nearest_place(&places, &[0, 1, 2], [20., 20.], 2.0),
            None
        );
    }

    #[test]
    fn area_extent_pin_radius_and_scale_clamping() {
        assert_eq!(area_extent(&[]), 0.);
        assert_eq!(
            area_extent(&[[0., 0.], [10., 0.], [10., 5.], [0., 5.]]),
            50.
        );
        assert_eq!(pin_radius(0.), 7.);
        assert_eq!(pin_radius(100.), 13.);
        assert_eq!(clamp_map_scale(0.01, 0.5), 0.05);
        assert_eq!(clamp_map_scale(50., 2.), 60.);
    }
}
