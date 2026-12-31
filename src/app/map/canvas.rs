use super::paint::{MapPaintData, paint_map_scene};
use super::*;
use crate::app::viewports::Viewport;
use gpui::component::popover::Popover;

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

fn clamp_map_scale(scale: f32, factor: f32) -> f32 {
    (scale * factor).clamp(0.05, 60.)
}

/// Where the canvas looks, and what it fits until someone moves it.
struct MapCamera {
    center: [f32; 2],
    scale: f32,
    /// Fit the map to whatever size the pane has.
    auto: bool,
    fit_bounds: ([f32; 2], [f32; 2]),
}

impl MapCamera {
    /// The `(center, scale)` that fits the map to `size`, unless it was moved.
    fn fitted(&self, size: [f32; 2]) -> Option<([f32; 2], f32)> {
        let fits = self.scale <= 0. || self.auto;
        (fits && size[0] > 1.).then(|| fit_camera(self.fit_bounds, size))
    }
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

const CONTROLS: [(&str, &str); 6] = [
    ("Drag / Wheel button", "Move"),
    ("Wheel", "Up and down"),
    ("Shift + Wheel", "Left and right"),
    ("Ctrl + Wheel / Pinch", "Zoom"),
    ("Click", "Select a place"),
    ("/", "Search"),
];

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
        if self.map_view(game).in_3d(game) {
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
        let accent = ACCENT.get();
        let place = self.view_place(Viewport::Map(game), window);
        let key = format!("map-canvas-{game:?}-{:?}-{}", place.window, place.nth);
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
        let camera = MapCamera {
            center: view.center,
            scale: view.scale,
            auto: view.auto,
            fit_bounds: geometry.area_bounds(view.area.as_deref()),
        };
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
        let canvas = self.map_canvas_element(game, paint_data, camera, bounds_cell.clone(), cx);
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
            .child(canvas)
            .when_some(
                hovered.and_then(|i| geometry.pack.places.get(i)),
                |el, p| crate::app::notes::DragLink::place(game, &p.name).attach(el),
            );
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

    fn map_canvas_element(
        &self,
        game: Game,
        paint_data: MapPaintData,
        camera: MapCamera,
        bounds_cell: Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let desktop = cx.entity().downgrade();
        canvas(
            move |bounds, _, _| bounds,
            move |bounds, _, window, cx| {
                let resized = bounds_cell.replace(bounds).size != bounds.size;
                let (mut center, mut scale) = (camera.center, camera.scale);
                let now = [f32::from(bounds.size.width), f32::from(bounds.size.height)];
                if let Some(fitted) = camera.fitted(now) {
                    let first = scale <= 0.;
                    (center, scale) = fitted;
                    if let Some(desktop) = desktop.upgrade() {
                        desktop.update(cx, |this, _| {
                            let view = this.map_view(game);
                            view.scale = scale;
                            view.center = center;
                        });
                    }
                    // Filters that depend on zoom need one more frame.
                    if first || resized {
                        window.request_animation_frame();
                    }
                }
                paint_map_scene(&paint_data, bounds, center, scale, window, cx);
            },
        )
        .size_full()
        .into_any_element()
    }

    /// Another pane may have fitted the map to its own size last; the pointer
    /// means what is drawn in this one.
    fn settle_map_fit(
        &mut self,
        game: Game,
        geometry: &Geometry,
        bounds_cell: &Cell<Bounds<Pixels>>,
    ) {
        let size = bounds_cell.get().size;
        let view = self.map_view(game);
        let camera = MapCamera {
            center: view.center,
            scale: view.scale,
            auto: view.auto,
            fit_bounds: geometry.area_bounds(view.area.as_deref()),
        };
        if let Some(fitted) = camera.fitted([size.width.into(), size.height.into()]) {
            (view.center, view.scale) = fitted;
        }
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
        let settle = {
            let (geometry, bounds_cell) = (geometry.clone(), bounds_cell.clone());
            Rc::new(move |this: &mut Self| this.settle_map_fit(game, &geometry, &bounds_cell))
        };
        let (scroll_settle, pinch_settle) = (settle.clone(), settle.clone());
        let (middle_settle, move_settle) = (settle.clone(), settle.clone());
        let scroll_bounds = bounds_cell.clone();
        let pinch_bounds = bounds_cell.clone();
        let move_bounds = bounds_cell.clone();
        let move_geometry = geometry.clone();
        let move_visible = visible.clone();
        el.on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
            let event = &keyhints::scrolled(event, window);
            scroll_settle(this);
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
            pinch_settle(this);
            this.map_zoom_at(game, &pinch_bounds, event.position, 1. + event.delta);
            cx.notify();
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                settle(this);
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
                middle_settle(this);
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
            move_settle(this);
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
            if cx.has_active_drag() {
                view.drag = None;
            }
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
            .child(
                Popover::new("map-controls")
                    .anchor(Anchor::BottomRight)
                    .trigger(
                        Button::new("map-help")
                            .label("?")
                            .ghost()
                            .bg(SURFACE.rgb())
                            .tooltip("Controls"),
                    )
                    .child(widgets::key_column("Map", &CONTROLS).w(dp(250.))),
            )
            .children(has_player.then(|| {
                self.icon_button(
                    format!("map-find-me-{game:?}"),
                    "person",
                    "Center on the player",
                    Action::Map(MapAction::FindMe(game)),
                    true,
                    cx,
                )
                .bg(SURFACE.rgb())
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
                .bg(SURFACE.rgb()),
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
                .bg(SURFACE.rgb()),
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
                .bg(SURFACE.rgb()),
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
            .bg(SURFACE.alpha(0xd0))
            .text_size(px(12.))
            .text_color(MUTED.rgb())
            .child(count_el)
            .children(player.map(|(_, near)| {
                row()
                    .gap_1()
                    .child(div().size(px(6.)).rounded_full().bg(INFO.rgb()))
                    .child(format!("Near {}", geometry.pack.places[near].name))
            }))
            .children(live_progress.then(|| {
                row()
                    .gap_1()
                    .child(div().size(px(6.)).rounded_full().bg(GOOD.rgb()))
                    .child("Live progress")
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::paint::MapTransform;
    use super::{
        Bounds, MapCamera, advance_glide, clamp_map_scale, fit_camera, pick_nearest_place, point,
        px, screen_to_world_point, size,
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
    fn each_pane_fits_the_map_to_its_own_size_until_it_is_moved() {
        let camera = |scale, auto| MapCamera {
            center: [0., 0.],
            scale,
            auto,
            fit_bounds: ([-100., -50.], [100., 50.]),
        };
        // Never fitted yet, whatever the mode.
        assert!(camera(0., false).fitted([400., 200.]).is_some());
        // Whatever another pane fitted last doesn't matter.
        let scale = |size| camera(2., true).fitted(size).unwrap().1;
        assert!(scale([400., 200.]) < scale([800., 400.]));
        assert!(camera(2., false).fitted([500., 200.]).is_none());
        // A pane without a size yet cannot be fitted.
        assert!(camera(0., true).fitted([0., 0.]).is_none());
    }

    #[test]
    fn zooming_stays_within_limits() {
        assert_eq!(clamp_map_scale(0.01, 0.5), 0.05);
        assert_eq!(clamp_map_scale(50., 2.), 60.);
    }
}
