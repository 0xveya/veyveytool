use super::*;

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
        let instance = self
            .maps
            .instances
            .active(edition)
            .map(|i| i.label())
            .unwrap_or_else(|| "Default".into());
        let count = |kind: &str| {
            geometry
                .pack
                .places
                .iter()
                .filter(|p| p.kind == kind)
                .count()
        };
        let done = |this: &Self, kind: &str| {
            (0..geometry.pack.places.len())
                .filter(|i| {
                    geometry.pack.places[*i].kind == kind && is_done(this.effective(geometry, *i))
                })
                .count()
        };
        let mut list = column().gap_3().p_3();
        list = list.child(
            column()
                .gap_1()
                .when(instance != "Default", |col| {
                    col.child(label(instance).font_weight(FontWeight::SEMIBOLD))
                })
                .child(muted(
                    if self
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
                    },
                )),
        );
        let mut stats = column().gap_1();
        for (kind, icon_kind, name) in [
            ("boss", MarkerIcon::Boss, "Bosses killed"),
            (
                "bonfire",
                MarkerIcon::for_place(edition, "bonfire"),
                match edition {
                    GameEdition::Bloodborne => "Lamps lit",
                    GameEdition::EldenRing => "Graces found",
                    _ => "Bonfires lit",
                },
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
                    .child(muted(format!("{} / {total}", done(self, kind)))),
            );
        }
        list = list.child(stats);
        // Notes whose place a map update removed: kept, listed, removable.
        if let Some(active) = self.maps.instances.active(edition).map(|i| i.id) {
            let unplaced = self.maps.instances.unplaced(active, &geometry.targets);
            if !unplaced.is_empty() {
                let notes = &self
                    .maps
                    .instances
                    .entries
                    .iter()
                    .find(|i| i.id == active)
                    .map(|i| i.notes.clone())
                    .unwrap_or_default();
                let mut section = column().gap_1().child(card_title("Not on the map"));
                for index in unplaced {
                    let note = &notes[index];
                    let name = if note.label.is_empty() {
                        "Unknown place".to_string()
                    } else {
                        note.label.clone()
                    };
                    let detail = if note.note.trim().is_empty() {
                        match (note.goal, note.manual) {
                            (true, _) => "Goal".to_string(),
                            (_, Some(_)) => "Marked".to_string(),
                            _ => String::new(),
                        }
                    } else {
                        note.note.lines().next().unwrap_or_default().to_string()
                    };
                    section = section.child(
                        row()
                            .gap_2()
                            .min_h(px(32.))
                            .child(
                                column()
                                    .flex_1()
                                    .child(label(name).truncate())
                                    .when(!detail.is_empty(), |c| {
                                        c.child(muted(detail).truncate())
                                    }),
                            )
                            .child(
                                self.icon_button(
                                    format!("unplaced-{active}-{index}"),
                                    "close",
                                    "Remove this note (its place is no longer on the map)",
                                    Action::Map(MapAction::RemoveNote(active, index)),
                                    true,
                                    cx,
                                )
                                .small(),
                            ),
                    );
                }
                list = list.child(section);
            }
        }
        // Location-referenced notes pinned to native map coordinates.
        if let Some(active) = self.maps.instances.active(edition) {
            let loc_notes: Vec<(String, [f64; 3], String, String)> = active
                .notes
                .iter()
                .filter_map(|n| {
                    let AnnotationTarget::Position { position } = &n.target else {
                        return None;
                    };
                    let title = if n.label.is_empty() {
                        format!(
                            "{} ({:.1}, {:.1}, {:.1})",
                            position.space_id,
                            position.coordinates[0],
                            position.coordinates[1],
                            position.coordinates[2]
                        )
                    } else {
                        n.label.clone()
                    };
                    let preview = n.note.lines().next().unwrap_or_default().to_string();
                    Some((
                        position.space_id.clone(),
                        position.coordinates,
                        title,
                        preview,
                    ))
                })
                .collect();
            if !loc_notes.is_empty() {
                let mut section = column().gap_1().child(card_title("Location notes"));
                for (i, (map_id, coords, title, preview)) in loc_notes.into_iter().enumerate() {
                    let subtitle = if preview.is_empty() {
                        format!(
                            "{map_id} · {:.1}, {:.1}, {:.1}",
                            coords[0], coords[1], coords[2]
                        )
                    } else {
                        format!("{map_id} · {preview}")
                    };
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
                    let attached_here =
                        self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
                    let row_item = row()
                        .gap_1()
                        .items_center()
                        .child({
                            #[cfg(feature = "viewer3d")]
                            {
                                self.button(
                                    format!("loc-note-{game:?}-{i}"),
                                    "",
                                    open_action,
                                    true,
                                    cx,
                                )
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
                list = list.child(section);
            }
        }
        let goals: Vec<usize> = (0..geometry.pack.places.len())
            .filter(|i| self.manual(geometry, *i).1)
            .collect();
        if !goals.is_empty() {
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
            list = list.child(goal_list);
        }
        list.into_any_element()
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
        let edition = geometry.game;
        let area = geometry
            .areas
            .iter()
            .find(|a| a.id == place.area_id)
            .map_or(place.area_id.clone(), |a| a.name.clone());
        let (manual, goal) = self.manual(geometry, index);
        let observed = self.observed(geometry, index).cloned();
        let done = done_state(&place.kind);
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let mut body = column().gap_3().p_3();
        body = body.child(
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
        // Progress: automatic evidence and the manual mark stay separate.
        let automatic = match &observed {
            Some(ObservationState::Known { state }) => state_label(*state).to_string(),
            Some(ObservationState::Unknown { reason }) if reason.contains("No verified") => {
                "Not tracked for this game yet".into()
            }
            Some(ObservationState::Unknown { .. }) => "Unknown (read failed)".into(),
            None if place.warp.is_some() && attached_here => "Waiting for the game".into(),
            None if place.warp.is_some() => "Attach to read".into(),
            None => "Not tracked".into(),
        };
        let marked = manual == Some(done);
        body = body.child(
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
                ),
        );
        let warp = geometry.warp(index).is_some();
        #[cfg(feature = "viewer3d")]
        if let Some((_, dest)) = geometry.anchors.iter().find(|(i, _)| *i == index)
            && let (Some(map_bytes), Some(coords)) = (dest.map, dest.coordinates)
        {
            let map_id = super::super::map3d::format_map_id(map_bytes);
            let p = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
            let in_3d = self.map_view(game).view_3d;
            body = body.child(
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
            );
        }
        if warp || place.kind == "boss" {
            let ready = warp && attached_here && self.ready();
            body = body.child(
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
                }),
            );
        }
        // Notes for this place in the active instance, with [[links]].
        if let Some(target) = Self::annotation(geometry, index) {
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
                let subscription =
                    cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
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
            body = body.child(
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
            );
        }
        // Connected places, in route direction.
        let mut connected = column().gap_1();
        let mut any = false;
        for route in &geometry.routes {
            let (other, arrow) = if route.from == Some(index) {
                (route.to, "→")
            } else if route.to == Some(index) {
                (route.from, if route.one_way { "←" } else { "→" })
            } else {
                continue;
            };
            let Some(other) = other else { continue };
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
        if any {
            body = body.child(
                column()
                    .gap_1()
                    .child(card_title("Connected"))
                    .child(connected),
            );
        }
        self.start_saves(cx);
        let backlinks = self.backlinks(geometry, index);
        if !backlinks.is_empty() {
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
            body = body.child(list);
        }
        body.into_any_element()
    }
}
