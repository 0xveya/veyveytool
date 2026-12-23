use super::*;

impl Desktop {
    /// The canonical annotation target of a place (shared across aliases).
    pub(super) fn annotation(geometry: &Geometry, index: usize) -> Option<AnnotationTarget> {
        let place = geometry.pack.places.get(index)?;
        geometry.pack.annotation_target(&place.id).ok()
    }

    pub(in crate::app) fn manual(
        &self,
        geometry: &Geometry,
        index: usize,
    ) -> (Option<ProgressState>, bool) {
        let Some(target) = Self::annotation(geometry, index) else {
            return (None, false);
        };
        self.maps
            .instances
            .active(geometry.game)
            .and_then(|i| i.note(&target))
            .map_or((None, false), |n| (n.manual, n.goal))
    }

    /// The automatic observation for a place, when the worker reports one.
    pub(super) fn observed(&self, geometry: &Geometry, index: usize) -> Option<&ObservationState> {
        let place = geometry.pack.places.get(index)?;
        let map = self.snapshot.map.as_ref()?;
        if map.game != geometry.game {
            return None;
        }
        map.observations
            .iter()
            .find(|o| o.place.place_id == place.id && o.place.pack_id == geometry.pack.id)
            .map(|o| &o.state)
    }

    pub(in crate::app) fn effective(
        &self,
        geometry: &Geometry,
        index: usize,
    ) -> Option<ProgressState> {
        let (manual, _) = self.manual(geometry, index);
        manual.or(match self.observed(geometry, index) {
            Some(ObservationState::Known { state }) => Some(*state),
            _ => None,
        })
    }

    pub(in crate::app) fn select_first_map_match(
        &mut self,
        game: Game,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.map_view(game);
        if let Some(geometry) = self.geometry(game)
            && let Some(index) = self.visible_places(game, &geometry).first().copied()
        {
            self.map_action(MapAction::Select(game, Some(index), true), window, cx);
        }
    }

    /// Indices of the places that pass the current filters.
    pub(in crate::app) fn visible_places(&self, game: Game, geometry: &Geometry) -> Vec<usize> {
        let view = self.maps.views.get(veyveytool_core::route::game_id(game));
        let query = self
            .workspace
            .features
            .iter()
            .find(|f| f.context.game == game && f.context.section == Section::Map)
            .map(|f| f.filter.trim().to_owned())
            .unwrap_or_default();
        geometry
            .pack
            .places
            .iter()
            .enumerate()
            .filter(|(index, place)| {
                let Some(view) = view else { return true };
                if view.hidden.contains(icon_name(place.icon)) {
                    return false;
                }
                if view.area.as_ref().is_some_and(|a| *a != place.area_id) {
                    return false;
                }
                if !query.is_empty() && !search::fuzzy_matches(&place.name, &query) {
                    return false;
                }
                // Landmarks crowd the overview; show them once zoomed in.
                if place.icon == MarkerIcon::Landmark
                    && query.is_empty()
                    && view.area.is_none()
                    && view.scale > 0.
                    && view.scale < 2.2
                    && view.selected != Some(*index)
                {
                    return false;
                }
                match view.marks {
                    Marks::All => true,
                    Marks::Open => !is_done(self.effective(geometry, *index)),
                    Marks::Done => is_done(self.effective(geometry, *index)),
                    Marks::Goals => self.manual(geometry, *index).1,
                }
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// Ask the worker to observe every linked place while attached, so kills,
    /// lit bonfires and unlocked graces show up on their own.
    pub(in crate::app) fn sync_map_watch(&mut self) {
        let attached = self
            .snapshot
            .game
            .zip(self.snapshot.pid)
            .filter(|_| self.snapshot.connection.is_some());
        if attached == self.maps.watched || self.mock.is_some() {
            return;
        }
        self.maps.watched = attached;
        let Some((game, pid)) = attached else {
            return;
        };
        let Some(geometry) = self.geometry(game) else {
            return;
        };
        let ids: Vec<&str> = geometry
            .pack
            .places
            .iter()
            .filter(|p| matches!(p.warp, Some(WarpTarget::Catalog { .. })))
            .map(|p| p.id.as_str())
            .take(maps::tracking::MAX_WATCHES)
            .collect();
        match geometry.pack.tracking_watches(ids) {
            Ok(watches) if !watches.is_empty() => {
                // Background subscription: not a user action, so it does not
                // block the UI with a pending state.
                if let Err(error) =
                    self.client
                        .send(Request::WatchMap(maps::tracking::WatchRequest {
                            game: geometry.game,
                            expected_pid: pid,
                            watches,
                        }))
                {
                    self.set_status(format!("Observe map: {error:#}"), true);
                }
            }
            Ok(_) => {}
            Err(error) => self.set_status(format!("Observe map: {error:#}"), true),
        }
    }

    /// What a control of the attached game shows.
    pub(in crate::app) fn game_value(
        &self,
        game: Game,
        section: Section,
        name: &str,
    ) -> Option<String> {
        let (_, values) = (self.snapshot.values.iter()).find(|(of, _)| *of == section)?;
        let control = catalog::controls(game, section)
            .iter()
            .position(|control| control.to_string() == name)?;
        values.get(control)?.clone()
    }

    /// The names of the areas of a game's map.
    pub(in crate::app) fn areas(&mut self, game: Game) -> Vec<String> {
        let geometry = self.geometry(game);
        (geometry.iter())
            .flat_map(|geometry| geometry.areas.iter().map(|area| area.name.clone()))
            .collect()
    }

    /// The name of the area a map place is in.
    pub(in crate::app) fn area_of_place(&mut self, game: Game, place: &str) -> Option<String> {
        let geometry = self.geometry(game)?;
        let place = geometry
            .pack
            .places
            .iter()
            .find(|other| other.id == place)?;
        let area = (geometry.areas.iter()).find(|area| area.id == place.area_id)?;
        Some(area.name.clone())
    }

    /// The player's estimated schematic position for `game`, if known.
    pub(super) fn player_on_map(
        &self,
        game: Game,
        geometry: &Geometry,
    ) -> Option<([f32; 2], usize)> {
        if self.snapshot.game != Some(game) || self.snapshot.connection.is_none() {
            return None;
        }
        geometry.locate(self.snapshot.player.as_ref()?)
    }

    /// The id and name of the map place the player is at.
    pub(in crate::app) fn place_of_player(&mut self, game: Game) -> Option<(String, String)> {
        let geometry = self.geometry(game)?;
        if self.snapshot.game != Some(game) || self.snapshot.connection.is_none() {
            return None;
        }
        let checkpoint = self
            .game_value(game, Section::Utility, "Last Bonfire")
            .map(|bonfire| format!("location:{bonfire}:checkpoint"));
        let index = geometry.place_at(self.snapshot.player.as_ref()?, checkpoint.as_deref())?;
        let place = geometry.pack.places.get(index)?;
        Some((place.id.clone(), place.name.clone()))
    }

    /// Extend the walked trail with the latest position estimate.
    pub(in crate::app) fn track_player(&mut self) {
        let Some(game) = self.snapshot.game else {
            return;
        };
        if !self
            .maps
            .geometry
            .contains_key(veyveytool_core::route::game_id(game))
        {
            return;
        }
        let Some(geometry) = self.geometry(game) else {
            return;
        };
        let Some((at, _)) = self.player_on_map(game, &geometry) else {
            return;
        };
        let view = self.map_view(game);
        let moved = view
            .trail
            .last()
            .is_none_or(|last| (last[0] - at[0]).abs() + (last[1] - at[1]).abs() > 0.4);
        if moved {
            view.trail.push(at);
            if view.trail.len() > 4000 {
                view.trail.drain(..1000);
            }
        }
    }
}
