//! Paints the 2D map: areas, routes, pins, names, the trail and the player.
use super::*;

fn pin_radius(scale: f32) -> f32 {
    (5. + scale * 0.6).clamp(7., 13.)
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

pub(super) struct MapTransform {
    origin: Point<Pixels>,
    half: Point<Pixels>,
    center: [f32; 2],
    scale: f32,
}

impl MapTransform {
    pub(super) fn new(bounds: Bounds<Pixels>, center: [f32; 2], scale: f32) -> Self {
        Self {
            origin: bounds.origin,
            half: point(bounds.size.width / 2., bounds.size.height / 2.),
            center,
            scale,
        }
    }

    pub(super) fn to_screen(&self, p: [f32; 2]) -> Point<Pixels> {
        point(
            self.origin.x + self.half.x + px((p[0] - self.center[0]) * self.scale),
            self.origin.y + self.half.y - px((p[1] - self.center[1]) * self.scale),
        )
    }
}

/// A name to write near a point on screen.
struct MapLabel<'a> {
    text: &'a str,
    at: Point<Pixels>,
    /// Vertical offsets to try, best first.
    offsets: &'a [f32],
    color: u32,
    size: f32,
    /// Draw it even where it overlaps something.
    always: bool,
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

    fn paint(&mut self, window: &mut Window, cx: &mut App, label: MapLabel<'_>) {
        let at = label.at;
        let run = TextRun {
            len: label.text.len(),
            font: window.text_style().font(),
            color: rgb(label.color).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            SharedString::from(label.text.to_owned()),
            px(label.size),
            &[run],
            None,
        );
        let width = line.width;
        let height = px(label.size * 1.3);
        let spot = label
            .offsets
            .iter()
            .map(|dy| {
                Bounds::new(
                    point(at.x - width / 2., at.y + px(*dy)),
                    size(width, height),
                )
            })
            .find(|b| label.always || !self.taken.iter().any(|t| t.intersects(b)));
        if let Some(spot) = spot {
            self.taken.push(spot);
            let _ = line.paint(spot.origin, height, TextAlign::Left, None, window, cx);
        }
    }
}

/// Everything one frame of the map draws.
pub(super) struct MapPaintData {
    pub(super) geometry: Rc<Geometry>,
    pub(super) visible: Vec<usize>,
    pub(super) states: Vec<(Option<ProgressState>, bool)>,
    pub(super) selected: Option<usize>,
    pub(super) hovered: Option<usize>,
    pub(super) area: Option<String>,
    pub(super) all_routes: bool,
    pub(super) trail: Vec<[f32; 2]>,
    pub(super) player: Option<([f32; 2], usize)>,
    pub(super) accent: u32,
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
            window.paint_path(path, BORDER.alpha(if dim { 0x28 } else { 0x90 }));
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
                    (BORDER_STRONG.get() << 8) | 0x90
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
        let connected = selected.is_some_and(|i| route.from == i || route.to == i);
        if !all_routes && !connected {
            continue;
        }
        let mut line = PathBuilder::stroke(px(if connected { 2.5 } else { 1.2 }));
        line.move_to(transform.to_screen(geometry.places[route.from]));
        line.line_to(transform.to_screen(geometry.places[route.to]));
        if let Ok(line) = line.build() {
            window.paint_path(
                line,
                rgba(if connected {
                    (accent << 8) | 0xff
                } else {
                    (FAINT.get() << 8) | 0x55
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
            MapLabel {
                text: &shape.name,
                at,
                offsets: &[-16., -28., -4., -40.],
                color: FAINT.get(),
                size: 11.,
                always: false,
            },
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
                TEXT.get()
            } else if goal {
                data.accent
            } else {
                BG.get()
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
                GOOD.rgb(),
                px(0.),
                GOOD.rgb(),
                BorderStyle::Solid,
            ));
        }
        if active || transform.scale > 9. {
            labels.paint(
                window,
                cx,
                MapLabel {
                    text: &place.name,
                    at,
                    offsets: &[r + 2., -(r + 2.) - 16., r + 16.],
                    color: if active { TEXT.get() } else { MUTED.get() },
                    size: 12.,
                    always: active,
                },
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
            window.paint_path(line, INFO.alpha(0xc0));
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
            INFO.alpha(0x33),
            px(0.),
            INFO.rgb(),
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
            INFO.rgb(),
            BorderStyle::Solid,
        ));
        labels.paint(
            window,
            cx,
            MapLabel {
                text: "You",
                at,
                offsets: &[-30.],
                color: TEXT.get(),
                size: 12.,
                always: true,
            },
        );
    }
}

pub(super) fn paint_map_scene(
    data: &MapPaintData,
    bounds: Bounds<Pixels>,
    center: [f32; 2],
    scale: f32,
    window: &mut Window,
    cx: &mut App,
) {
    let transform = MapTransform::new(bounds, center, scale);
    window.paint_quad(fill(bounds, BG.rgb()));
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

/// A small, fixed view of the same schematic for a place in a note.
pub(in crate::app) fn preview(game: GameEdition, id: &str) -> Option<image::RgbaImage> {
    use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
    let geometry = Geometry::build(game).ok()?;
    let index = geometry.pack.places.iter().position(|p| p.id == id)?;
    let center = geometry.places[index];
    let mut near: Vec<_> = geometry
        .places
        .iter()
        .map(|p| (p[0] - center[0]).hypot(p[1] - center[1]))
        .filter(|d| *d > 0.1)
        .collect();
    near.sort_by(f32::total_cmp);
    let scale = 116. / near.get(6).or(near.last()).copied().unwrap_or(100.);
    let at = |p: [f32; 2]| {
        (
            240. + (p[0] - center[0]) * scale,
            120. - (p[1] - center[1]) * scale,
        )
    };
    let mut map = Pixmap::new(480, 240)?;
    let mut paint = Paint::default();
    let transform = Transform::identity();
    for area in &geometry.areas {
        let mut path = PathBuilder::new();
        for (i, p) in area.outline.iter().enumerate() {
            let (x, y) = at(*p);
            if i == 0 {
                path.move_to(x, y);
            } else {
                path.line_to(x, y);
            }
        }
        path.close();
        if let Some(path) = path.finish() {
            paint.set_color_rgba8(44, 42, 52, 255);
            map.fill_path(&path, &paint, FillRule::Winding, transform, None);
            paint.set_color_rgba8(105, 99, 113, 255);
            map.stroke_path(&path, &paint, &Stroke::default(), transform, None);
        }
    }
    for route in &geometry.routes {
        let mut path = PathBuilder::new();
        let (x, y) = at(geometry.places[route.from]);
        path.move_to(x, y);
        let (x, y) = at(geometry.places[route.to]);
        path.line_to(x, y);
        if let Some(path) = path.finish() {
            paint.set_color_rgba8(143, 134, 155, 255);
            map.stroke_path(&path, &paint, &Stroke::default(), transform, None);
        }
    }
    for i in (0..geometry.places.len()).chain([index]) {
        let (x, y) = at(geometry.places[i]);
        if !(0. ..=480.).contains(&x) || !(0. ..=240.).contains(&y) {
            continue;
        }
        let [_, r, g, b] = tint(geometry.pack.places[i].icon).to_be_bytes();
        let chosen = i == index;
        if chosen {
            paint.set_color_rgba8(255, 255, 255, 255);
            map.fill_path(
                &PathBuilder::from_circle(x, y, 15.)?,
                &paint,
                FillRule::Winding,
                transform,
                None,
            );
        }
        paint.set_color_rgba8(r, g, b, 255);
        map.fill_path(
            &PathBuilder::from_circle(x, y, if chosen { 11. } else { 5. })?,
            &paint,
            FillRule::Winding,
            transform,
            None,
        );
    }
    image::RgbaImage::from_raw(480, 240, map.take())
}

#[cfg(test)]
mod tests {
    use super::{area_extent, pin_radius};

    #[test]
    fn area_extent_and_pin_radius() {
        assert_eq!(area_extent(&[]), 0.);
        assert_eq!(
            area_extent(&[[0., 0.], [10., 0.], [10., 5.], [0., 5.]]),
            50.
        );
        assert_eq!(pin_radius(0.), 7.);
        assert_eq!(pin_radius(100.), 13.);
    }
}
