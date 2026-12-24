//! What each 3D map button, menu item and key does.
use super::*;

/// A note on a game-space point, rounded to 10 cm like its label.
fn note_at(map_id: String, point: Vec3) -> Map3dSelection {
    let coordinates = point
        .to_array()
        .map(|v| (f64::from(v) * 10.0).round() / 10.0);
    let label = format!(
        "{map_id} ({:.1}, {:.1}, {:.1})",
        coordinates[0], coordinates[1], coordinates[2]
    );
    Map3dSelection::Note {
        map_id,
        coordinates,
        label,
    }
}

impl Desktop {
    pub(in crate::app) fn map3d_action(&mut self, action: Map3dAction, cx: &mut Context<Self>) {
        let map = &mut self.maps.map3d;
        match action {
            Map3dAction::LookThrough(key) => self.map3d_look_through(key),
            Map3dAction::RetryRender => map.renderer.retry(),
            Map3dAction::Toggle3d(game) => {
                let view = self.map_view(game);
                view.view_3d = !view.view_3d;
                // From the flat map to the place that's selected there.
                if view.view_3d
                    && let Some(title) = game_to_title(game)
                    && let Some((map, point)) = self.map3d_selected_place(game)
                {
                    let map_id = veyveytool_core::maps::warp::format_map_id(map);
                    self.maps.map3d.go_to(title, map_id, point, false);
                }
            }
            Map3dAction::SelectMap(title, id) => map.select_map(title, id),
            Map3dAction::ToggleMapPicker => map.toggle_picker(),
            Map3dAction::CloseMapPicker => map.picker.open = false,
            Map3dAction::ToggleHelp => map.toggle_help(),
            Map3dAction::CloseHelp => map.show_help = false,
            Map3dAction::SetDetail(detail) => map.display.set_detail(detail),
            Map3dAction::SetShading(shading) => map.display.set_shading(shading),
            Map3dAction::ToggleLayer(flag) => map.toggle_layer(flag),
            Map3dAction::ToggleMarkers => map.display.markers = !map.display.markers,
            Map3dAction::ToggleLabels => map.display.labels = !map.display.labels,
            Map3dAction::ToggleGizmo => map.display.gizmo = !map.display.gizmo,
            Map3dAction::ToggleCutTop(game) => self.map3d_toggle_ceiling(game),
            Map3dAction::ToggleCutBottom(game) => self.map3d_toggle_floor(game),
            Map3dAction::NudgeCutTop(game, delta) => {
                let bounds = self.map3d_y_bounds(game);
                self.maps.map3d.cuts.nudge_top(delta, bounds);
            }
            Map3dAction::NudgeCutBottom(game, delta) => {
                let bounds = self.map3d_y_bounds(game);
                self.maps.map3d.cuts.nudge_bottom(delta, bounds);
            }
            Map3dAction::ResetCuts => map.cuts = HeightCuts::default(),
            Map3dAction::ToggleOrtho => map.camera.ortho = !map.camera.ortho,
            Map3dAction::FitCamera => map.fit_camera(),
            Map3dAction::FocusPoint(point) => map.focus_point(Vec3::from_array(point)),
            Map3dAction::FrameSelected(game) => match self.map3d_selection_point(game) {
                Some(point) => self.maps.map3d.focus_point(point),
                None => self.maps.map3d.fit_camera(),
            },
            Map3dAction::SetZoomSpeed(speed) => {
                map.nav.zoom_speed = speed;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::ToggleInvertZoom => {
                map.nav.invert_zoom = !map.nav.invert_zoom;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::ToggleZoomToMouse => {
                map.nav.zoom_to_mouse = !map.nav.zoom_to_mouse;
                self.save_map3d_navigation(cx);
            }
            Map3dAction::Select(game, selection) => self.map3d_select(game, selection),
            Map3dAction::JumpToPlayer(game) => self.map3d_jump_to_player(game),
            Map3dAction::OpenAt(game, map_id, coords, selection) => {
                self.map_view(game).view_3d = true;
                if let Some(title) = game_to_title(game) {
                    let target = Vec3::from_array(coords);
                    self.maps.map3d.go_to(title, map_id, target, false);
                }
                if selection.is_some() {
                    self.map3d_select(game, selection);
                }
            }
            Map3dAction::PinNoteAtCamera(game) => {
                if let Some(title) = game_to_title(game)
                    && let Some(map_id) = map.selected_map.get(&title).cloned()
                {
                    let note = note_at(map_id, game_to_view(map.camera.target));
                    self.map3d_select(game, Some(note));
                }
            }
        }
        cx.notify();
    }

    /// A 3D selection replaces the place selected on the schematic map.
    fn map3d_select(&mut self, game: Game, selection: Option<Map3dSelection>) {
        self.map_view(game).selected = None;
        self.maps.map3d.selected = selection.map(|selection| (game, selection));
    }

    fn map3d_toggle_ceiling(&mut self, game: Game) {
        if self.maps.map3d.cuts.top.take().is_some() {
            return;
        }
        let bounds = self.map3d_y_bounds(game);
        let player_y = (self.snapshot.game == Some(game))
            .then_some(self.snapshot.player.as_ref())
            .flatten()
            .map(|player| player.coords[1]);
        let map = &mut self.maps.map3d;
        let y = cuts::first_ceiling(player_y, map.camera.target.y, bounds);
        map.cuts.set_top(y, bounds);
    }

    fn map3d_toggle_floor(&mut self, game: Game) {
        if self.maps.map3d.cuts.bottom.take().is_some() {
            return;
        }
        let (lo, hi) = self.map3d_y_bounds(game);
        let y = lo + (hi - lo) * 0.25;
        self.maps.map3d.cuts.set_bottom(y, (lo, hi));
    }

    fn map3d_jump_to_player(&mut self, game: Game) {
        if self.snapshot.game == Some(game)
            && self.snapshot.connection.is_some()
            && let Some(player) = self.snapshot.player
            && let Some(title) = game_to_title(game)
        {
            let maps = self
                .inspector_catalog_arc(title)
                .map(|c| c.maps())
                .unwrap_or_default();
            let map_id = resolve_player_map_id(&maps, player.map)
                .unwrap_or_else(|| format_map_id(player.map));
            let target = Vec3::from_array(player.coords);
            self.maps.map3d.go_to(title, map_id, target, true);
        } else {
            self.feedback.status = "Player position is not available yet".into();
        }
    }

    /// Playable vertical (Y) bounds of the currently loaded 3D map scene.
    fn map3d_y_bounds(&self, game: Game) -> (f32, f32) {
        let Some(title) = game_to_title(game) else {
            return (-50.0, 50.0);
        };
        let map = &self.maps.map3d;
        let map_id = map.selected_map.get(&title).or_else(|| {
            map.camera_for
                .as_ref()
                .filter(|(t, _)| *t == title)
                .map(|(_, id)| id)
        });
        map_id
            .and_then(|id| {
                map.scenes
                    .loaded(title, id, map.display.full_res())
                    .map(|scene| scene.framing_bounds())
                    .find(|(lo, hi)| lo.y.is_finite() && hi.y.is_finite() && hi.y > lo.y)
            })
            .map_or_else(
                || {
                    let y = map.camera.target.y;
                    (y - 30.0, y + 30.0)
                },
                |(lo, hi)| (lo.y, hi.y),
            )
    }

    /// Game-space position of the selected 3D enemy, trigger, note or map place.
    fn map3d_selection_point(&mut self, game: Game) -> Option<Vec3> {
        let title = game_to_title(game)?;
        let map = &self.maps.map3d;
        let scene = |map_id: &str| {
            map.scenes
                .loaded(title, map_id, map.display.full_res())
                .next()
        };
        match map.selected(game) {
            Some(Map3dSelection::Enemy { map_id, index }) => {
                Some(scene(map_id)?.enemies.get(*index)?.position)
            }
            Some(Map3dSelection::Region { map_id, index }) => {
                Some(scene(map_id)?.regions.get(*index)?.position)
            }
            Some(Map3dSelection::Note { coordinates, .. }) => {
                Some(Vec3::from_array(coordinates.map(|v| v as f32)))
            }
            None => Some(self.map3d_selected_place(game)?.1),
        }
    }

    /// The map and position of the place selected on the schematic map.
    fn map3d_selected_place(&mut self, game: Game) -> Option<([u8; 4], Vec3)> {
        let index = self
            .maps
            .views
            .get(veyveytool_core::route::game_id(game))?
            .selected?;
        let geometry = self.geometry(game)?;
        let (_, dest) = geometry.anchors.iter().find(|(i, _)| *i == index)?;
        let point = Vec3::from_array(dest.coordinates?.map(|v| v as f32));
        Some((dest.map?, point))
    }
}

#[cfg(test)]
mod tests {
    use super::{Map3dSelection, Vec3, note_at};

    #[test]
    fn a_pinned_note_is_stored_where_its_label_says() {
        let note = note_at("m10_01_00_00".into(), Vec3::new(1.26, -0.04, 300.0));
        assert_eq!(
            note,
            Map3dSelection::Note {
                map_id: "m10_01_00_00".into(),
                coordinates: [1.3, 0.0, 300.0],
                label: "m10_01_00_00 (1.3, -0.0, 300.0)".into(),
            }
        );
    }
}
