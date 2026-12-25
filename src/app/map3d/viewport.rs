//! The 3D map pane: finds the scene to show and stacks the rendered map, its
//! markers, controls and overlays.
use super::super::viewports::Viewport;
use super::*;
use veyveytool_core::maps::tracking::PlayerPosition;
use veyveytool_inspector::map3d::MapLoadStats;

/// The scene the viewport shows this frame.
struct ShownScene {
    id: u64,
    scene: Arc<MapScene>,
    picker_overlay: Option<AnyElement>,
}

/// What is in the map.
fn map_contents(stats: &MapLoadStats) -> String {
    format!("{} enemies · {} triggers", stats.enemies, stats.regions)
}

/// How long it took to load and draw.
fn map_timings(load_stats: &MapLoadStats, full_res: bool, render_stats: MapRenderStats) -> String {
    format!(
        "Loaded in {:.0} ms (reading {:.0}, unpacking {:.0}{}) · drawn in {:.1} ms",
        load_stats.total_ms,
        load_stats.io_ms,
        load_stats.parse_ms,
        if full_res {
            format!(", textures {:.0}", load_stats.texture_ms)
        } else {
            String::new()
        },
        render_stats.frame_ms,
    )
}

/// The attached player's coordinates while they stand in the shown map.
fn live_player_coords(
    player: &Option<veyveytool_core::maps::tracking::PlayerPosition>,
    map: Option<[u8; 4]>,
) -> Option<[f32; 3]> {
    let p = player.as_ref()?;
    let target = map?;
    (p.map == target || (p.map[0] == target[0] && p.map[1] == target[1])).then_some(p.coords)
}

/// The only text of a viewport that has no map to show.
fn centered_message(text: impl Into<SharedString>) -> Div {
    column()
        .size_full()
        .items_center()
        .justify_center()
        .child(muted(text))
}

impl Desktop {
    pub(in crate::app) fn map3d_canvas(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Err(elsewhere) = self.claim_view(Viewport::Map3d(game), window, cx) {
            return elsewhere;
        }
        let attached_player =
            if self.snapshot.game == Some(game) && self.snapshot.connection.is_some() {
                self.snapshot.player
            } else {
                None
            };
        let ShownScene {
            id,
            scene,
            picker_overlay,
        } = match self.resolve_map3d_scene(game, attached_player, window, cx) {
            Ok(shown) => shown,
            Err(message) => return message,
        };

        self.map3d_tick_edge_pan(window);

        let live_player = live_player_coords(&attached_player, parse_map_id(&scene.map_id));
        let camera_scene = self.map3d_camera_scene(game, live_player);
        let pins = self.map3d_pins(game, &scene, live_player, camera_scene.as_ref(), cx);
        let map = &self.maps.map3d;
        let render = map.renderer.status();
        let contents = map_contents(&scene.stats);
        let timings = map_timings(&scene.stats, map.display.full_res(), render.stats);
        let edge_hovered = map.hover.region.is_some();
        let focus_handle = self.maps.map3d.focus_handle(cx);

        let viewport = div()
            .id("map3d-viewport")
            .track_focus(&focus_handle)
            .relative()
            .size_full()
            .bg(rgb(SURFACE))
            .overflow_hidden()
            .when(edge_hovered, |el| el.cursor_pointer());
        Self::attach_map3d_input(viewport, game, &scene, cx)
            .child(self.maps.map3d.render_canvas(id, scene.clone()))
            .children(self.map3d_region_highlight(game, &scene))
            .children(pins)
            .children(
                camera_scene
                    .as_ref()
                    .and_then(|scene| self.map3d_camera_controls(scene, cx)),
            )
            .child(self.map3d_viewport_toolbar(game, cx))
            .child(self.map3d_navigation_gizmo(game, attached_player.is_some(), cx))
            .children(self.map3d_cut_bar(game, cx))
            .child(
                div()
                    .id("map3d-contents")
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .px_2()
                    .py_1()
                    .rounded(dp(4.))
                    .bg(rgba(0x111114cc))
                    .tooltip(move |window, cx| {
                        gpui::component::tooltip::Tooltip::new(timings.clone()).build(window, cx)
                    })
                    .child(muted(contents).text_size(dp(11.))),
            )
            .children(self.map3d_render_error_overlay(render.error, render.has_image, cx))
            .children(self.map3d_region_hover_callout(&scene))
            .children(self.map3d_help_overlay(cx))
            .children(picker_overlay)
            .into_any_element()
    }

    /// Loads the selected map and places the camera in it. Until there is one
    /// to show, fails with the message to show instead.
    fn resolve_map3d_scene(
        &mut self,
        game: Game,
        attached_player: Option<PlayerPosition>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<ShownScene, AnyElement> {
        let message = |text: String| Err(centered_message(text).into_any_element());
        let Some(title) = game_to_title(game) else {
            return message("3D map view is not available for this game.".into());
        };
        self.ensure_catalog_for(title, cx);
        self.ensure_map3d_navigation(cx);
        let Some(catalog) = self.inspector_catalog_arc(title) else {
            return message(
                self.inspector_catalog_error(title)
                    .unwrap_or_else(|| format!("Reading {}…", title.label())),
            );
        };
        let maps = catalog.maps();
        if maps.is_empty() {
            return message("No MSB maps found in this game installation.".into());
        }
        let map_id = self
            .maps
            .map3d
            .selected_or_initial_map(title, &maps, attached_player);
        let picker_overlay = self.map3d_picker_overlay(title, &maps, &map_id, window, cx);
        let Some((id, scene)) = self.ensure_map3d_scene(title, &map_id, cx) else {
            let map = &self.maps.map3d;
            let key = (title, map_id.clone(), map.display.full_res());
            let status = match map.scenes.loads.get(&key) {
                Some(SceneLoad::Failed(err)) => format!("Failed to load {map_id}: {err}"),
                _ => format!("Unpacking {map_id}…"),
            };
            return Err(div()
                .relative()
                .size_full()
                .child(centered_message(status))
                .children(picker_overlay)
                .into_any_element());
        };
        self.maps.map3d.enter_scene(title, &map_id, &scene);
        Ok(ShownScene {
            id,
            scene,
            picker_overlay,
        })
    }
}

impl Map3dState {
    /// The game's selected map. The first time, that is the player's map with
    /// the camera on them, or the first map.
    fn selected_or_initial_map(
        &mut self,
        title: Title,
        maps: &[MapInfo],
        player: Option<PlayerPosition>,
    ) -> String {
        if let Some(existing) = self.selected_map.get(&title) {
            return existing.clone();
        }
        let players_map =
            player.and_then(|p| Some((resolve_player_map_id(maps, p.map)?, p.coords)));
        let initial = match players_map {
            Some((map_id, coords)) => {
                self.pending_focus = Some(PendingFocus {
                    title,
                    map_id: map_id.clone(),
                    target: Vec3::from_array(coords),
                    player: true,
                });
                map_id
            }
            None => maps[0].id.clone(),
        };
        self.selected_map.insert(title, initial.clone());
        initial
    }
}

#[cfg(test)]
mod tests {
    use super::{Map3dState, MapInfo, PlayerPosition, Title, live_player_coords};

    fn maps() -> [MapInfo; 2] {
        ["m10_00_00_00", "m10_01_00_00"].map(|id| MapInfo {
            id: id.into(),
            name: None,
            path: String::new(),
        })
    }

    fn player(map: [u8; 4]) -> Option<PlayerPosition> {
        Some(PlayerPosition {
            map,
            coords: [1.0, 2.0, 3.0],
        })
    }

    #[test]
    fn first_visit_opens_the_players_map_and_later_ones_keep_the_choice() {
        let title = Title::DarkSoulsRemastered;
        let mut state = Map3dState::default();
        let first = state.selected_or_initial_map(title, &maps(), player([10, 1, 0, 0]));
        assert_eq!(first, "m10_01_00_00");
        assert!(state.pending_focus.take().is_some_and(|f| f.player));
        let again = state.selected_or_initial_map(title, &maps(), player([10, 0, 0, 0]));
        assert_eq!(again, "m10_01_00_00");
        assert!(state.pending_focus.is_none());
    }

    #[test]
    fn a_player_in_an_unknown_map_opens_the_first_one_unfocused() {
        let mut state = Map3dState::default();
        let map = state.selected_or_initial_map(Title::EldenRing, &maps(), player([60, 9, 9, 0]));
        assert_eq!(map, "m10_00_00_00");
        assert!(state.pending_focus.is_none());
    }

    #[test]
    fn the_player_shows_only_in_their_own_area_and_block() {
        let shown = Some([10, 1, 0, 0]);
        assert!(live_player_coords(&player([10, 1, 0, 0]), shown).is_some());
        assert!(live_player_coords(&player([10, 1, 2, 3]), shown).is_some());
        assert!(live_player_coords(&player([10, 2, 0, 0]), shown).is_none());
        assert!(live_player_coords(&player([10, 1, 0, 0]), None).is_none());
        assert!(live_player_coords(&None, shown).is_none());
    }
}
