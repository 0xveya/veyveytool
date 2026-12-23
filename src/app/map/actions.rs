use super::*;

impl Desktop {
    pub(super) fn save_instances(&mut self, cx: &mut Context<Self>) {
        self.save_now(super::super::saver::SaveTarget::MapInstances, cx);
    }

    /// Save typed map notes once typing pauses.
    pub(in crate::app) fn schedule_instances_save(&mut self, cx: &mut Context<Self>) {
        self.schedule_save(super::super::saver::SaveTarget::MapInstances, cx);
    }

    pub(super) fn execute_map_warp(
        &mut self,
        game: Game,
        edition: GameEdition,
        target: WarpTarget,
        cx: &mut Context<Self>,
    ) {
        match self
            .snapshot
            .pid
            .filter(|_| self.snapshot.game == Some(game))
        {
            Some(pid) => {
                let request = Request::MapWarp(maps::warp::WarpRequest {
                    game: edition,
                    expected_pid: pid,
                    target,
                });
                if self.mock.is_some() {
                    self.request(request);
                } else {
                    // Bring the game forward first (off the UI thread):
                    // you are going there, and DS2 only runs the warp
                    // while its window is in front.
                    self.feedback.status = "Warping…".into();
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .spawn(async move {
                                let _ = veyveytool_core::agent::focus_game(game);
                            })
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            this.request(request);
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
            None => self.feedback.status = format!("Attach to {game} to warp"),
        }
    }

    pub(in crate::app) fn map_action(
        &mut self,
        action: MapAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            MapAction::Select(game, index, center) => {
                let geometry = self.geometry(game);
                #[cfg(feature = "viewer3d")]
                {
                    self.maps.map3d.selected = None;
                }
                let view = self.map_view(game);
                view.selected = index;
                #[cfg(feature = "viewer3d")]
                let in_3d = view.view_3d;
                if center
                    && let (Some(index), Some(geometry)) = (index, geometry)
                    && let Some(target) = geometry.places.get(index)
                {
                    let view = self.map_view(game);
                    if let Some(area) = &view.area
                        && geometry.pack.places[index].area_id != *area
                    {
                        view.area = None;
                    }
                    view.glide = Some((view.center, std::time::Instant::now(), *target));
                    view.auto = false;
                    if view.scale < 3. {
                        view.scale = view.scale.max(3.);
                    }
                    #[cfg(feature = "viewer3d")]
                    if in_3d
                        && let Some((_, dest)) = geometry.anchors.iter().find(|(i, _)| *i == index)
                        && let (Some(map_bytes), Some(coords)) = (dest.map, dest.coordinates)
                    {
                        let map_id = super::super::map3d::format_map_id(map_bytes);
                        let p = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
                        self.map3d_action(
                            super::super::map3d::Map3dAction::OpenAt(game, map_id, p, None),
                            cx,
                        );
                    }
                }
            }
            MapAction::Zoom(game, factor) => {
                let view = self.map_view(game);
                view.auto = false;
                view.scale = (view.scale * factor).clamp(0.05, 60.);
            }
            MapAction::Fit(game) => {
                let view = self.map_view(game);
                view.scale = 0.;
                view.auto = true;
            }
            MapAction::Category(game, name) => {
                let view = self.map_view(game);
                if !view.hidden.remove(name) {
                    view.hidden.insert(name);
                }
            }
            MapAction::ShowAll(game) => self.map_view(game).hidden.clear(),
            MapAction::Only(game, name) => {
                let view = self.map_view(game);
                view.hidden = MarkerIcon::ALL
                    .iter()
                    .map(|i| icon_name(*i))
                    .filter(|n| *n != name)
                    .collect();
            }
            MapAction::Area(game, area) => {
                let view = self.map_view(game);
                view.area = area;
                view.scale = 0.;
                view.auto = true;
            }
            MapAction::Marks(game, marks) => self.map_view(game).marks = marks,
            MapAction::Trail(game) => {
                let view = self.map_view(game);
                view.show_trail = !view.show_trail;
            }
            MapAction::ClearTrail(game) => self.map_view(game).trail.clear(),
            MapAction::FindMe(game) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                match self.player_on_map(game, &geometry) {
                    Some((at, _)) => {
                        let view = self.map_view(game);
                        view.auto = false;
                        view.glide = Some((view.center, std::time::Instant::now(), at));
                        view.scale = view.scale.max(4.);
                    }
                    None => {
                        self.feedback.status =
                            "The player position is not available on this map yet".into()
                    }
                }
            }
            MapAction::Routes(game) => {
                let view = self.map_view(game);
                view.all_routes = !view.all_routes;
            }
            MapAction::Find(game) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let mut order: Vec<usize> = (0..geometry.pack.places.len()).collect();
                // Warpable bonfires and bosses first, landmarks last.
                order.sort_by_key(|i| {
                    let place = &geometry.pack.places[*i];
                    (
                        place.warp.is_none(),
                        !matches!(place.kind.as_str(), "bonfire" | "boss"),
                        place.kind == "landmark",
                    )
                });
                let items = order
                    .into_iter()
                    .map(|index| (index, &geometry.pack.places[index]))
                    .map(|(index, place)| {
                        let area = geometry
                            .areas
                            .iter()
                            .find(|a| a.id == place.area_id)
                            .map_or(place.area_id.as_str(), |a| a.name.as_str());
                        PickItem {
                            title: place.name.clone(),
                            detail: format!("{} · {area}", place.kind),
                            action: Action::Map(MapAction::Select(game, Some(index), true)),
                            game: Some(game),
                        }
                    })
                    .collect();
                self.open_picker(items, "Find a bonfire, boss, item or place…", window, cx);
            }
            MapAction::Warp(game, index) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let Some(target) = geometry.warp(index) else {
                    return;
                };
                self.execute_map_warp(game, geometry.game, target, cx);
            }
            MapAction::WarpTarget(game, target) => {
                self.execute_map_warp(game, GameEdition::from(game), target, cx);
            }
            MapAction::Mark(game, index, state) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                if let Some(target) = Self::annotation(&geometry, index) {
                    self.maps
                        .instances
                        .active_mut(geometry.game)
                        .edit(&target, |n| n.manual = state);
                    self.save_instances(cx);
                }
            }
            MapAction::Goal(game, index) => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                if let Some(target) = Self::annotation(&geometry, index) {
                    self.maps
                        .instances
                        .active_mut(geometry.game)
                        .edit(&target, |n| n.goal = !n.goal);
                    self.save_instances(cx);
                }
            }
            MapAction::Instance(game, id) => {
                self.maps.instances.select(game.into(), id);
                self.maps.notes.clear();
                self.save_instances(cx);
            }
            MapAction::NewInstance(game) => {
                let edition: GameEdition = game.into();
                let count = self.maps.instances.for_game(edition).count();
                let scope =
                    veyveytool_core::scope::Scope::for_game(veyveytool_core::route::game_id(game));
                let id =
                    self.maps
                        .instances
                        .create(edition, format!("Instance {}", count + 1), scope);
                self.maps.notes.clear();
                self.save_instances(cx);
                self.begin_scope_edit(ScopeTarget::MapInstance(id));
            }
            MapAction::RemoveNote(id, index) => {
                if let Some(instance) = self.maps.instances.entries.iter_mut().find(|i| i.id == id)
                    && index < instance.notes.len()
                {
                    instance.notes.remove(index);
                    self.save_instances(cx);
                }
            }
            MapAction::DeleteInstance(id) => {
                self.maps.instances.remove(id);
                self.maps.notes.clear();
                self.save_instances(cx);
            }
        }
        cx.notify();
    }
}
