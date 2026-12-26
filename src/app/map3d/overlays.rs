//! What the viewport draws over the map itself: the outline and callout of a
//! trigger, and render errors.
use super::*;
use veyveytool_inspector::map3d::MapRegion;

/// A trigger outline drawn over the map.
struct RegionWire {
    segments: Vec<(Vec3, Vec3)>,
    color: u32,
    hovered: bool,
}

impl RegionWire {
    fn new(region: &MapRegion, hovered: bool) -> Self {
        Self {
            segments: region.wire_segments(),
            color: region.kind.rgb_hex(),
            hovered,
        }
    }

    fn paint(&self, camera: &Camera, bounds: Bounds<Pixels>, window: &mut Window) {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        if w <= 16.0 || h <= 16.0 {
            return;
        }
        let vp = camera.view_proj(w / h);
        for &(a, b) in &self.segments {
            let Some((p0, p1, _)) = project_segment(vp, [w, h], a, b) else {
                continue;
            };
            let from = bounds.origin + point(px(p0[0]), px(p0[1]));
            let to = bounds.origin + point(px(p1[0]), px(p1[1]));
            let mut stroke = |width: f32, color: Rgba| {
                let mut line = PathBuilder::stroke(px(width));
                line.move_to(from);
                line.line_to(to);
                if let Ok(path) = line.build() {
                    window.paint_path(path, color);
                }
            };
            if self.hovered {
                stroke(4.0, rgba((self.color << 8) | 0x66));
                stroke(2.2, rgb(0xffffff));
            } else {
                stroke(2.0, rgb(self.color));
            }
        }
    }
}

impl MapHover {
    /// The trigger under the cursor, by its outline or its pin.
    fn region_index(&self) -> Option<usize> {
        self.region.map(|(index, _)| index).or_else(|| {
            self.pin
                .as_deref()?
                .strip_prefix("map3d-reg-")?
                .parse()
                .ok()
        })
    }
}

/// Shape, MSB type and entity ID, as far as they are known.
fn region_facts(region: &MapRegion) -> String {
    let mut facts = region.shape_label();
    if let Some(msb_type) = region.msb_type {
        facts = format!("{msb_type} · {facts}");
    }
    if let Some(id) = region.entity_id {
        facts = format!("{facts} · ID {id}");
    }
    facts
}

/// Computes the clamped top-left position for the trigger hover callout.
fn region_callout_position(cursor: [f32; 2], viewport: [f32; 2]) -> (f32, f32) {
    let w = viewport[0].max(320.0);
    let h = viewport[1].max(200.0);
    let est_w = 240.0f32;
    let est_h = 46.0f32;
    let lx = (cursor[0] + 14.0).min((w - est_w - 8.0).max(8.0));
    let ly = (cursor[1] - 10.0).clamp(8.0, (h - est_h - 8.0).max(8.0));
    (lx, ly)
}

impl Desktop {
    /// Outlines of the selected and hovered triggers, the hovered one on top.
    pub(super) fn map3d_region_highlight(
        &self,
        game: Game,
        scene: &MapScene,
    ) -> Option<AnyElement> {
        let map = &self.maps.map3d;
        if !map.display.layers.has(MapLayers::REGIONS) {
            return None;
        }
        let hovered = map.hover.region_index();
        let selected = match map.selected(game) {
            Some(Map3dSelection::Region { map_id, index }) if *map_id == scene.map_id => {
                Some(*index)
            }
            _ => None,
        };
        let wires: Vec<RegionWire> = [
            (selected.filter(|_| selected != hovered), false),
            (hovered, true),
        ]
        .into_iter()
        .filter_map(|(index, hovered)| Some(RegionWire::new(scene.regions.get(index?)?, hovered)))
        .collect();
        if wires.is_empty() {
            return None;
        }
        let camera = map.camera;
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        move |bounds, _, _| bounds,
                        move |bounds, _, window, _| {
                            for wire in &wires {
                                wire.paint(&camera, bounds, window);
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    pub(super) fn map3d_region_hover_callout(&self, scene: &MapScene) -> Option<AnyElement> {
        if !self.maps.map3d.display.layers.has(MapLayers::REGIONS)
            || self.maps.map3d.picker.open
            || self.maps.map3d.show_help
        {
            return None;
        }
        let (idx, cursor_local) = self.maps.map3d.hover.region?;
        let reg = scene.regions.get(idx)?;
        let b = *self.maps.map3d.bounds.borrow();
        let (lx, ly) = region_callout_position(
            [f32::from(cursor_local.x), f32::from(cursor_local.y)],
            [f32::from(b.size.width), f32::from(b.size.height)],
        );
        let accent = reg.kind.rgb_hex();
        Some(
            div()
                .absolute()
                .left(px(lx))
                .top(px(ly))
                .max_w(px(280.))
                .px_2()
                .py(px(5.))
                .rounded(px(5.))
                .bg(SURFACE.alpha(0xee))
                .border_1()
                .border_color(rgb(accent))
                .shadow_md()
                .child(
                    row()
                        .gap(px(6.))
                        .items_center()
                        .child(div().size(px(8.)).rounded_full().bg(rgb(accent)))
                        .child(
                            label(region_title(reg, idx))
                                .text_size(px(11.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate(),
                        )
                        .child(
                            div()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(3.))
                                .bg(rgba((accent << 8) | 0x2a))
                                .text_size(px(10.))
                                .text_color(rgb(accent))
                                .whitespace_nowrap()
                                .child(reg.kind.label()),
                        ),
                )
                .child(muted(region_facts(reg)).text_size(px(10.5)).truncate())
                .into_any_element(),
        )
    }

    /// A render error: a banner over the last picture, or in its place.
    pub(super) fn map3d_render_error_overlay(
        &self,
        render_error: Option<String>,
        has_rendered_image: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let err = render_error?;
        let danger = Theme::global(cx).danger;
        let banner = row()
            .gap_2()
            .items_center()
            .max_w(px(560.))
            .px_3()
            .py_2()
            .rounded(px(6.))
            .bg(SURFACE.alpha(0xee))
            .border_1()
            .border_color(danger)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                label(format!("3D render failed: {err}"))
                    .text_size(px(12.))
                    .text_color(danger)
                    .flex_1(),
            )
            .child(
                self.button(
                    "map3d-retry-render",
                    "Retry",
                    Action::Map3d(Map3dAction::RetryRender),
                    true,
                    cx,
                )
                .xsmall(),
            );
        Some(if has_rendered_image {
            div()
                .absolute()
                .top(px(48.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(banner)
                .into_any_element()
        } else {
            column()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .child(banner)
                .into_any_element()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MapHover, MapRegion, RegionKind, Vec3, point, px, region_callout_position, region_facts,
    };
    use veyveytool_inspector::map3d::RegionShape;

    #[test]
    fn region_callout_stays_inside_viewport_edges() {
        let (x, y) = region_callout_position([795.0, 595.0], [800.0, 600.0]);
        assert!(x <= 800.0 - 240.0 - 8.0 + 0.01);
        assert!(y <= 600.0 - 46.0 - 8.0 + 0.01);
        let (x0, y0) = region_callout_position([0.0, 0.0], [800.0, 600.0]);
        assert!(x0 >= 8.0 && y0 >= 8.0);
    }

    #[test]
    fn hovering_an_outline_or_its_pin_highlights_the_trigger() {
        let mut hover = MapHover {
            pin: Some("map3d-reg-12".into()),
            region: None,
        };
        assert_eq!(hover.region_index(), Some(12));
        hover.region = Some((3, point(px(1.), px(1.))));
        assert_eq!(hover.region_index(), Some(3));
        let enemy = MapHover {
            pin: Some("map3d-enemy-12".into()),
            region: None,
        };
        assert_eq!(enemy.region_index(), None);
    }

    #[test]
    fn callout_lists_only_the_facts_a_trigger_has() {
        let mut region = MapRegion {
            name: String::new(),
            raw_name: String::new(),
            kind: RegionKind::Trigger,
            msb_type: None,
            entity_id: None,
            position: Vec3::ZERO,
            rotation_deg: Vec3::ZERO,
            shape: RegionShape::Point,
        };
        assert_eq!(region_facts(&region), "Point");
        region.msb_type = Some("Event");
        region.entity_id = Some(1_012_850);
        assert_eq!(region_facts(&region), "Event · Point · ID 1012850");
    }
}
