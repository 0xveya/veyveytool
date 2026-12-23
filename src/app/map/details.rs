use super::*;

fn bonfire_progress_label(edition: GameEdition) -> &'static str {
    match edition {
        GameEdition::Bloodborne => "Lamps lit",
        GameEdition::EldenRing => "Graces found",
        _ => "Bonfires lit",
    }
}

fn unplaced_note_summary(
    note_label: &str,
    note_text: &str,
    goal: bool,
    has_manual: bool,
) -> (String, String) {
    let name = if note_label.is_empty() {
        "Unknown place".to_string()
    } else {
        note_label.to_string()
    };
    let detail = if note_text.trim().is_empty() {
        match (goal, has_manual) {
            (true, _) => "Goal".to_string(),
            (_, true) => "Marked".to_string(),
            _ => String::new(),
        }
    } else {
        note_text.lines().next().unwrap_or_default().to_string()
    };
    (name, detail)
}

fn format_position_note_header(
    note_label: &str,
    map_id: &str,
    coords: [f64; 3],
    note_text: &str,
) -> (String, String) {
    let title = if note_label.is_empty() {
        format!(
            "{map_id} ({:.1}, {:.1}, {:.1})",
            coords[0], coords[1], coords[2]
        )
    } else {
        note_label.to_string()
    };
    let preview = note_text.lines().next().unwrap_or_default();
    let subtitle = if preview.is_empty() {
        format!(
            "{map_id} · {:.1}, {:.1}, {:.1}",
            coords[0], coords[1], coords[2]
        )
    } else {
        format!("{map_id} · {preview}")
    };
    (title, subtitle)
}

fn automatic_observation_label(
    observed: Option<&ObservationState>,
    has_warp: bool,
    attached_here: bool,
) -> &'static str {
    match observed {
        Some(ObservationState::Known { state }) => state_label(*state),
        Some(ObservationState::Unknown { reason }) if reason.contains("No verified") => {
            "Not tracked for this game yet"
        }
        Some(ObservationState::Unknown { .. }) => "Unknown (read failed)",
        None if has_warp && attached_here => "Waiting for the game",
        None if has_warp => "Attach to read",
        None => "Not tracked",
    }
}

fn route_connection_for(route: &RouteLine, index: usize) -> Option<(usize, &'static str)> {
    let (other, arrow) = if route.from == Some(index) {
        (route.to, "→")
    } else if route.to == Some(index) {
        (route.from, if route.one_way { "←" } else { "→" })
    } else {
        return None;
    };
    other.map(|target| (target, arrow))
}

impl Desktop {
    /// The location pane body: the selected place, or an overview.
    pub(in crate::app) fn map_detail(
        &mut self,
        context: FeatureContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let game = context.game;
        let Some(geometry) = self.geometry(game) else {
            return muted("This map could not be loaded.").into_any_element();
        };
        let selected = self.map_view(game).selected;
        #[cfg(feature = "viewer3d")]
        let sel_3d = self.maps.map3d.selected.clone();
        let body = {
            #[cfg(feature = "viewer3d")]
            if let Some(sel) = sel_3d.as_ref() {
                self.map3d_selection_detail(game, sel, window, cx)
            } else {
                match selected.filter(|i| *i < geometry.pack.places.len()) {
                    Some(index) => self.place_detail(game, &geometry, index, window, cx),
                    None => self.map_overview(game, &geometry, cx),
                }
            }
            #[cfg(not(feature = "viewer3d"))]
            match selected.filter(|i| *i < geometry.pack.places.len()) {
                Some(index) => self.place_detail(game, &geometry, index, window, cx),
                None => self.map_overview(game, &geometry, cx),
            }
        };
        div()
            .id(SharedString::from(format!("map-detail-{game:?}")))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(body)
            .into_any_element()
    }

    pub(super) fn map_overview(
        &mut self,
        game: Game,
        geometry: &Geometry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edition = geometry.game;
        column()
            .gap_3()
            .p_3()
            .child(self.overview_status_section(edition))
            .child(self.overview_progress_stats(geometry))
            .children(self.overview_unplaced_notes(edition, geometry, cx))
            .children(self.overview_location_notes(game, edition, cx))
            .children(self.overview_goals_section(game, geometry, cx))
            .into_any_element()
    }

    fn overview_status_section(&self, edition: GameEdition) -> Div {
        let instance = self
            .maps
            .instances
            .active(edition)
            .map(|i| i.label())
            .unwrap_or_else(|| "Default".into());
        let status = if self
            .snapshot
            .map
            .as_ref()
            .is_some_and(|m| m.game == edition)
        {
            "Reading kills and lit checkpoints from the game"
        } else if self.snapshot.connection.is_some() {
            "Attached; waiting for the player to load"
        } else {
            "Not attached"
        };
        column()
            .gap_1()
            .when(instance != "Default", |col| {
                col.child(label(instance).font_weight(FontWeight::SEMIBOLD))
            })
            .child(muted(status))
    }

    fn overview_progress_stats(&self, geometry: &Geometry) -> Div {
        let edition = geometry.game;
        let count = |kind: &str| {
            geometry
                .pack
                .places
                .iter()
                .filter(|p| p.kind == kind)
                .count()
        };
        let done = |kind: &str| {
            (0..geometry.pack.places.len())
                .filter(|i| {
                    geometry.pack.places[*i].kind == kind && is_done(self.effective(geometry, *i))
                })
                .count()
        };
        let mut stats = column().gap_1();
        for (kind, icon_kind, name) in [
            ("boss", MarkerIcon::Boss, "Bosses killed"),
            (
                "bonfire",
                MarkerIcon::for_place(edition, "bonfire"),
                bonfire_progress_label(edition),
            ),
            ("item", MarkerIcon::Item, "Items collected"),
        ] {
            let total = count(kind);
            if total == 0 {
                continue;
            }
            stats = stats.child(
                row()
                    .h(px(32.))
                    .gap_2()
                    .child(marker(icon_kind, 16.))
                    .child(label(name).flex_1())
                    .child(muted(format!("{} / {total}", done(kind)))),
            );
        }
        stats
    }

    /// Notes whose place a map update removed: kept, listed, removable.
    fn overview_unplaced_notes(
        &self,
        edition: GameEdition,
        geometry: &Geometry,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let active = self.maps.instances.active(edition)?;
        let unplaced = self.maps.instances.unplaced(active.id, &geometry.targets);
        if unplaced.is_empty() {
            return None;
        }
        let mut section = column().gap_1().child(card_title("Not on the map"));
        for index in unplaced {
            let note = &active.notes[index];
            let (name, detail) =
                unplaced_note_summary(&note.label, &note.note, note.goal, note.manual.is_some());
            section = section.child(
                row()
                    .gap_2()
                    .min_h(px(32.))
                    .child(
                        column()
                            .flex_1()
                            .child(label(name).truncate())
                            .when(!detail.is_empty(), |c| c.child(muted(detail).truncate())),
                    )
                    .child(
                        self.icon_button(
                            format!("unplaced-{}-{index}", active.id),
                            "close",
                            "Remove this note (its place is no longer on the map)",
                            Action::Map(MapAction::RemoveNote(active.id, index)),
                            true,
                            cx,
                        )
                        .small(),
                    ),
            );
        }
        Some(section)
    }

    /// Location-referenced notes pinned to native map coordinates.
    fn overview_location_notes(
        &self,
        game: Game,
        edition: GameEdition,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let active = self.maps.instances.active(edition)?;
        let loc_notes: Vec<(String, [f64; 3], String, String)> = active
            .notes
            .iter()
            .filter_map(|n| {
                let AnnotationTarget::Position { position } = &n.target else {
                    return None;
                };
                let (title, subtitle) = format_position_note_header(
                    &n.label,
                    &position.space_id,
                    position.coordinates,
                    &n.note,
                );
                Some((
                    position.space_id.clone(),
                    position.coordinates,
                    title,
                    subtitle,
                ))
            })
            .collect();
        if loc_notes.is_empty() {
            return None;
        }
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let mut section = column().gap_1().child(card_title("Location notes"));
        for (i, (map_id, coords, title, subtitle)) in loc_notes.into_iter().enumerate() {
            #[cfg(feature = "viewer3d")]
            let open_action = Action::Map3d(super::super::map3d::Map3dAction::OpenAt(
                game,
                map_id.clone(),
                [coords[0] as f32, coords[1] as f32, coords[2] as f32],
                Some(super::super::map3d::Map3dSelection::Note {
                    map_id: map_id.clone(),
                    coordinates: coords,
                    label: title.clone(),
                }),
            ));
            #[cfg(feature = "viewer3d")]
            let warp_target = super::super::map3d::parse_map_id_bytes(&map_id)
                .and_then(|bytes| maps::warp::point_for_map(edition, bytes, coords, 0.0));
            #[cfg(not(feature = "viewer3d"))]
            let warp_target: Option<WarpTarget> = None;
            let row_item = row()
                .gap_1()
                .items_center()
                .child({
                    #[cfg(feature = "viewer3d")]
                    {
                        self.button(format!("loc-note-{game:?}-{i}"), "", open_action, true, cx)
                            .ghost()
                            .small()
                            .flex_1()
                            .child(
                                column()
                                    .w_full()
                                    .min_w_0()
                                    .child(label(title).truncate())
                                    .child(muted(subtitle).truncate()),
                            )
                    }
                    #[cfg(not(feature = "viewer3d"))]
                    {
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(label(title).truncate())
                            .child(muted(subtitle).truncate())
                    }
                })
                .children(warp_target.map(|target| {
                    self.icon_button(
                        format!("loc-note-warp-{game:?}-{i}"),
                        "travel",
                        "Warp to this location",
                        Action::Map(MapAction::WarpTarget(game, target)),
                        attached_here && self.ready(),
                        cx,
                    )
                    .small()
                }));
            section = section.child(row_item);
        }
        Some(section)
    }

    fn overview_goals_section(
        &self,
        game: Game,
        geometry: &Geometry,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let goals: Vec<usize> = (0..geometry.pack.places.len())
            .filter(|i| self.manual(geometry, *i).1)
            .collect();
        if goals.is_empty() {
            return None;
        }
        let mut goal_list = column().gap_1().child(card_title("Goals"));
        for index in goals {
            let place = &geometry.pack.places[index];
            let finished = is_done(self.effective(geometry, index));
            goal_list = goal_list.child(
                Button::new(SharedString::from(format!("goal-{game:?}-{index}")))
                    .ghost()
                    .small()
                    .w_full()
                    .justify_start()
                    .child(
                        row().w_full().gap_2().child(marker(place.icon, 14.)).child(
                            label(place.name.clone())
                                .when(finished, |s| s.line_through().text_color(rgb(MUTED))),
                        ),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.map_action(MapAction::Select(game, Some(index), true), window, cx)
                    })),
            );
        }
        Some(goal_list)
    }

    pub(super) fn place_detail(
        &mut self,
        game: Game,
        geometry: &Rc<Geometry>,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = &geometry.pack.places[index];
        let area = geometry
            .areas
            .iter()
            .find(|a| a.id == place.area_id)
            .map_or(place.area_id.clone(), |a| a.name.clone());
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let mut body = column().gap_3().p_3().child(
            row().gap_2().child(marker(place.icon, 22.)).child(
                column()
                    .min_w_0()
                    .child(
                        label(place.name.clone())
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(muted(format!("{} · {area}", place.kind))),
            ),
        );
        body = body.child(self.place_progress_controls(game, geometry, index, attached_here, cx));
        #[cfg(feature = "viewer3d")]
        if let Some(anchor) = self.place_3d_anchor_row(game, geometry, index, cx) {
            body = body.child(anchor);
        }
        if let Some(warp_btn) = self.place_warp_button(game, geometry, index, attached_here, cx) {
            body = body.child(warp_btn);
        }
        if let Some(notes) = self.place_notes_section(game, geometry, index, window, cx) {
            body = body.child(notes);
        }
        if let Some(connected) = self.place_connected_section(game, geometry, index, cx) {
            body = body.child(connected);
        }
        self.start_saves(cx);
        if let Some(backlinks) = self.place_backlinks_section(game, geometry, index, cx) {
            body = body.child(backlinks);
        }
        body.into_any_element()
    }

    /// Progress: automatic evidence and the manual mark stay separate.
    fn place_progress_controls(
        &self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        attached_here: bool,
        cx: &Context<Self>,
    ) -> Div {
        let place = &geometry.pack.places[index];
        let (manual, goal) = self.manual(geometry, index);
        let observed = self.observed(geometry, index);
        let done = done_state(&place.kind);
        let automatic = automatic_observation_label(observed, place.warp.is_some(), attached_here);
        let marked = manual == Some(done);
        column()
            .gap_1()
            .child(
                row()
                    .h(px(ROW_HEIGHT))
                    .gap_2()
                    .child(label("From the game").flex_1())
                    .child(muted(automatic)),
            )
            .child(
                row()
                    .h(px(ROW_HEIGHT))
                    .gap_2()
                    .child(label(done_label(&place.kind)).flex_1())
                    .child(
                        Switch::new(SharedString::from(format!("map-mark-{game:?}-{index}")))
                            .accessibility_label(format!("Mark {}", done_label(&place.kind)))
                            .checked(marked)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.map_action(
                                    MapAction::Mark(game, index, (!marked).then_some(done)),
                                    window,
                                    cx,
                                )
                            })),
                    ),
            )
            .child(
                row()
                    .h(px(ROW_HEIGHT))
                    .gap_2()
                    .child(label("Goal").flex_1())
                    .child(
                        Switch::new(SharedString::from(format!("map-goal-{game:?}-{index}")))
                            .accessibility_label("Goal")
                            .checked(goal)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.map_action(MapAction::Goal(game, index), window, cx)
                            })),
                    ),
            )
    }

    #[cfg(feature = "viewer3d")]
    fn place_3d_anchor_row(
        &mut self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (_, dest) = geometry.anchors.iter().find(|(i, _)| *i == index)?;
        let (Some(map_bytes), Some(coords)) = (dest.map, dest.coordinates) else {
            return None;
        };
        let map_id = super::super::map3d::format_map_id(map_bytes);
        let p = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
        let in_3d = self.map_view(game).view_3d;
        Some(
            row()
                .h(px(ROW_HEIGHT))
                .gap_2()
                .items_center()
                .child(
                    muted(format!(
                        "{map_id} · {:.1}, {:.1}, {:.1}",
                        coords[0], coords[1], coords[2]
                    ))
                    .flex_1()
                    .truncate(),
                )
                .child(
                    self.button(
                        format!("map-open-3d-{game:?}-{index}"),
                        if in_3d { "Focus 3D" } else { "View in 3D" },
                        Action::Map3d(super::super::map3d::Map3dAction::OpenAt(
                            game, map_id, p, None,
                        )),
                        true,
                        cx,
                    )
                    .small()
                    .ghost(),
                ),
        )
    }

    fn place_warp_button(
        &self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        attached_here: bool,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let place = &geometry.pack.places[index];
        let warp = geometry.warp(index).is_some();
        if !warp && place.kind != "boss" {
            return None;
        }
        let ready = warp && attached_here && self.ready();
        Some(
            self.button(
                format!("map-warp-{game:?}-{index}"),
                "Warp here",
                Action::Map(MapAction::Warp(game, index)),
                ready,
                cx,
            )
            .primary()
            .icon(icon("travel"))
            .w_full()
            .tooltip(if !warp {
                "Travel has no warp to this boss"
            } else if ready {
                "Uses the travel warp for this location"
            } else {
                "Attach to the game to warp"
            })
            .into_any_element(),
        )
    }

    /// Notes for this place in the active instance, with `[[links]]`.
    fn place_notes_section(
        &mut self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let target = Self::annotation(geometry, index)?;
        let edition = geometry.game;
        let instance_id = self.maps.instances.active_mut(edition).id;
        // Aliases of one destination share a note, so they share an editor.
        let key = format!("{instance_id}|{target:?}");
        if !self.maps.notes.contains_key(&key) {
            let text = self
                .maps
                .instances
                .active(edition)
                .and_then(|i| i.note(&target))
                .map(|n| n.note.clone())
                .unwrap_or_default();
            let state = cx.new(|cx| {
                let mut state = gpui::component::input::TextareaState::new(window, cx)
                    .placeholder("Notes for this place. Link others with [[Name]].");
                state.set_value(text, window, cx);
                state
            });
            let note_target = target.clone();
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.maps
                        .instances
                        .active_mut(edition)
                        .edit(&note_target, |n| n.note = value);
                    this.schedule_instances_save(cx);
                    this.refresh_note_tokens(state, &[edition], cx);
                }
            });
            self.refresh_note_tokens(&state, &[edition], cx);
            self.maps.notes.insert(
                key.clone(),
                NotesEntry {
                    state,
                    _subscription: subscription,
                },
            );
        }
        let state = self.maps.notes[&key].state.clone();
        Some(
            column()
                .gap_1()
                .child(
                    row()
                        .child(card_title("Notes").flex_1())
                        .child(self.icon_button(
                            format!("map-link-{game:?}-{index}"),
                            "add",
                            "Insert a [[link]] to a place or item",
                            Action::PickLink(LinkTarget::Place(game, index)),
                            true,
                            cx,
                        )),
                )
                .child(self.note_editor(&state, cx).h(px(120.))),
        )
    }

    /// Connected places, in route direction.
    fn place_connected_section(
        &self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let mut connected = column().gap_1();
        let mut any = false;
        for route in &geometry.routes {
            let Some((other, arrow)) = route_connection_for(route, index) else {
                continue;
            };
            any = true;
            let target = &geometry.pack.places[other];
            connected = connected.child(
                Button::new(SharedString::from(format!(
                    "map-route-{game:?}-{index}-{other}"
                )))
                .ghost()
                .small()
                .w_full()
                .justify_start()
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(muted(arrow))
                        .child(marker(target.icon, 14.))
                        .child(label(target.name.clone()).truncate())
                        .when(route.one_way, |s| s.child(muted("one-way"))),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.map_action(MapAction::Select(game, Some(other), true), window, cx)
                })),
            );
        }
        any.then(|| {
            column()
                .gap_1()
                .child(card_title("Connected"))
                .child(connected)
        })
    }

    fn place_backlinks_section(
        &mut self,
        game: Game,
        geometry: &Geometry,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let backlinks = self.backlinks(geometry, index);
        if backlinks.is_empty() {
            return None;
        }
        let mut list = column().gap_1().child(card_title("Mentioned in"));
        for (i, (text, action)) in backlinks.into_iter().enumerate() {
            list = list.child(
                self.button(
                    format!("map-backlink-{game:?}-{index}-{i}"),
                    "",
                    action,
                    true,
                    cx,
                )
                .ghost()
                .small()
                .w_full()
                .child(
                    row()
                        .w_full()
                        .gap_2()
                        .child(icon("events").size(px(14.)))
                        .child(label(text).truncate()),
                ),
            );
        }
        Some(list)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GameEdition, ObservationState, ProgressState, RouteLine, automatic_observation_label,
        bonfire_progress_label, format_position_note_header, route_connection_for,
        unplaced_note_summary,
    };

    #[test]
    fn bonfire_progress_label_matches_game_terminology() {
        assert_eq!(bonfire_progress_label(GameEdition::Bloodborne), "Lamps lit");
        assert_eq!(
            bonfire_progress_label(GameEdition::EldenRing),
            "Graces found"
        );
        assert_eq!(
            bonfire_progress_label(GameEdition::DarkSoulsRemastered),
            "Bonfires lit"
        );
    }

    #[test]
    fn unplaced_note_summary_formats_fallbacks_and_first_line() {
        assert_eq!(
            unplaced_note_summary("", "First line\nSecond line", false, false),
            ("Unknown place".into(), "First line".into())
        );
        assert_eq!(
            unplaced_note_summary("Old Boss", "   ", true, true),
            ("Old Boss".into(), "Goal".into())
        );
        assert_eq!(
            unplaced_note_summary("Old Item", "", false, true),
            ("Old Item".into(), "Marked".into())
        );
        assert_eq!(
            unplaced_note_summary("Empty", "", false, false),
            ("Empty".into(), String::new())
        );
    }

    #[test]
    fn format_position_note_header_uses_label_and_preview_fallbacks() {
        assert_eq!(
            format_position_note_header("", "m10_01_00_00", [1.25, -2.5, 3.0], ""),
            (
                "m10_01_00_00 (1.2, -2.5, 3.0)".into(),
                "m10_01_00_00 · 1.2, -2.5, 3.0".into()
            )
        );
        assert_eq!(
            format_position_note_header(
                "Skip ledge",
                "m10_01_00_00",
                [1.0, 2.0, 3.0],
                "Roll left\nWatch archer"
            ),
            ("Skip ledge".into(), "m10_01_00_00 · Roll left".into())
        );
    }

    #[test]
    fn automatic_observation_label_covers_all_states() {
        assert_eq!(
            automatic_observation_label(
                Some(&ObservationState::Known {
                    state: ProgressState::Dead
                }),
                true,
                true
            ),
            "Killed"
        );
        assert_eq!(
            automatic_observation_label(
                Some(&ObservationState::Unknown {
                    reason: "No verified flag".into()
                }),
                true,
                true
            ),
            "Not tracked for this game yet"
        );
        assert_eq!(
            automatic_observation_label(
                Some(&ObservationState::Unknown {
                    reason: "pointer null".into()
                }),
                true,
                true
            ),
            "Unknown (read failed)"
        );
        assert_eq!(
            automatic_observation_label(None, true, true),
            "Waiting for the game"
        );
        assert_eq!(
            automatic_observation_label(None, true, false),
            "Attach to read"
        );
        assert_eq!(
            automatic_observation_label(None, false, false),
            "Not tracked"
        );
    }

    #[test]
    fn route_connection_for_handles_forward_reverse_and_one_way() {
        let two_way = RouteLine {
            points: Vec::new(),
            one_way: false,
            from: Some(1),
            to: Some(2),
        };
        assert_eq!(route_connection_for(&two_way, 1), Some((2, "→")));
        assert_eq!(route_connection_for(&two_way, 2), Some((1, "→")));
        assert_eq!(route_connection_for(&two_way, 3), None);

        let one_way = RouteLine {
            points: Vec::new(),
            one_way: true,
            from: Some(1),
            to: Some(2),
        };
        assert_eq!(route_connection_for(&one_way, 1), Some((2, "→")));
        assert_eq!(route_connection_for(&one_way, 2), Some((1, "←")));
    }
}
