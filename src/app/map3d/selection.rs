use super::*;

impl Desktop {
    /// Detail panel for a selected 3D enemy, trigger/region, or pinned location note.
    pub(in crate::app) fn map3d_selection_detail(
        &mut self,
        game: Game,
        selection: &Map3dSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let edition = veyveytool_core::maps::GameEdition::from(game);
        let title = game_to_title(game);
        let full_res = matches!(self.maps.map3d.detail, MapDetail::FullRes { .. });

        let lookup_scene = |map_id: &str| -> Option<Arc<MapScene>> {
            let t = title?;
            for res_flag in [full_res, !full_res] {
                if let Some(SceneLoad::Ready(_, s)) =
                    self.maps
                        .map3d
                        .scenes
                        .get(&(t, map_id.to_owned(), res_flag))
                {
                    return Some(s.clone());
                }
            }
            None
        };

        let (heading, subtitle, map_id, coords, yaw_rad, accent_color, note_label, region_meta) =
            match selection {
                Map3dSelection::Enemy { map_id, index } => {
                    let Some(scene) = lookup_scene(map_id) else {
                        return column()
                            .p_3()
                            .child(muted("Map scene not loaded"))
                            .into_any_element();
                    };
                    let Some(enemy) = scene.enemies.get(*index) else {
                        return column()
                            .p_3()
                            .child(muted("Enemy not found"))
                            .into_any_element();
                    };
                    let kind = if enemy.is_boss { "Boss" } else { "Enemy" };
                    let sub = format!("{kind} · {} · {} · {map_id}", enemy.model_name, enemy.name);
                    let c = [
                        f64::from(enemy.position.x),
                        f64::from(enemy.position.y),
                        f64::from(enemy.position.z),
                    ];
                    let lbl = format!("{} ({})", enemy.display_name, enemy.model_name);
                    (
                        enemy.display_name.clone(),
                        sub,
                        map_id.clone(),
                        c,
                        f64::from(enemy.rotation_deg.y).to_radians(),
                        if enemy.is_boss { 0xf5b83d } else { 0xe5534b },
                        lbl,
                        None,
                    )
                }
                Map3dSelection::Region { map_id, index } => {
                    let Some(scene) = lookup_scene(map_id) else {
                        return column()
                            .p_3()
                            .child(muted("Map scene not loaded"))
                            .into_any_element();
                    };
                    let Some(reg) = scene.regions.get(*index) else {
                        return column()
                            .p_3()
                            .child(muted("Trigger not found"))
                            .into_any_element();
                    };
                    let shape_desc = reg.shape_label();
                    let name = if reg.name.is_empty() {
                        format!("{} #{index}", reg.kind.label())
                    } else {
                        reg.name.clone()
                    };
                    let sub = match reg.msb_type {
                        Some(msb_ty) => format!("{} ({msb_ty}) · {map_id}", reg.kind.label()),
                        None => format!("{} · {map_id}", reg.kind.label()),
                    };
                    let c = [
                        f64::from(reg.position.x),
                        f64::from(reg.position.y),
                        f64::from(reg.position.z),
                    ];
                    let mut rows: Vec<(String, String, Option<String>)> =
                        vec![("Shape".into(), shape_desc, None)];
                    if let Some(eid) = reg.entity_id {
                        let s = eid.to_string();
                        rows.push(("Entity ID".into(), s.clone(), Some(s)));
                    }
                    if !reg.raw_name.is_empty() && reg.raw_name != name {
                        rows.push((
                            "MSB name".into(),
                            reg.raw_name.clone(),
                            Some(reg.raw_name.clone()),
                        ));
                    }
                    if reg.rotation_deg.length_squared() > 0.01 {
                        rows.push((
                            "Rotation".into(),
                            format!(
                                "{:.1}°, {:.1}°, {:.1}°",
                                reg.rotation_deg.x, reg.rotation_deg.y, reg.rotation_deg.z
                            ),
                            None,
                        ));
                    }
                    (
                        name.clone(),
                        sub,
                        map_id.clone(),
                        c,
                        f64::from(reg.rotation_deg.y).to_radians(),
                        reg.kind.rgb_hex(),
                        name,
                        Some((reg.kind.label(), rows)),
                    )
                }
                Map3dSelection::Note {
                    map_id,
                    coordinates,
                    label,
                } => (
                    label.clone(),
                    format!("Location note · {map_id}"),
                    map_id.clone(),
                    *coordinates,
                    0.0,
                    0xf0c27a,
                    label.clone(),
                    None,
                ),
            };

        let coords_f32 = [coords[0] as f32, coords[1] as f32, coords[2] as f32];
        let attached_here = self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
        let warp_target = parse_map_id_bytes(&map_id).and_then(|bytes| {
            veyveytool_core::maps::warp::point_for_map(edition, bytes, coords, yaw_rad)
        });

        let mut body = column().gap_3().p_3();
        body = body.child(
            row()
                .gap_2()
                .items_center()
                .child(div().size(px(12.)).rounded_full().bg(rgb(accent_color)))
                .child(
                    column()
                        .min_w_0()
                        .flex_1()
                        .child(label(heading).font_weight(FontWeight::SEMIBOLD).truncate())
                        .child(muted(subtitle).truncate()),
                )
                .children(region_meta.as_ref().map(|(kind_lbl, _)| {
                    div()
                        .px(px(6.))
                        .py(px(2.))
                        .rounded(px(4.))
                        .bg(rgba((accent_color << 8) | 0x26))
                        .text_size(px(11.))
                        .text_color(rgb(accent_color))
                        .whitespace_nowrap()
                        .child(*kind_lbl)
                })),
        );
        let coords_text = format!("{:.1}, {:.1}, {:.1}", coords[0], coords[1], coords[2]);
        body = body.child(
            row()
                .h(px(ROW_HEIGHT))
                .gap_2()
                .items_center()
                .child(label("Coordinates").flex_1())
                .child(muted(coords_text.clone()))
                .child(
                    self.button(
                        "map3d-copy-coords",
                        "",
                        Action::Go(Destination::Copy(coords_text)),
                        true,
                        cx,
                    )
                    .xsmall()
                    .ghost()
                    .icon(icon("copy"))
                    .tooltip("Copy coordinates"),
                ),
        );
        if let Some((_, rows)) = region_meta {
            for (i, (k, v, copy_val)) in rows.into_iter().enumerate() {
                body = body.child(
                    row()
                        .h(px(ROW_HEIGHT))
                        .gap_2()
                        .items_center()
                        .child(label(k).flex_1())
                        .child(muted(v).truncate())
                        .children(copy_val.map(|val| {
                            self.button(
                                format!("map3d-reg-copy-{i}"),
                                "",
                                Action::Go(Destination::Copy(val)),
                                true,
                                cx,
                            )
                            .xsmall()
                            .ghost()
                            .icon(icon("copy"))
                            .tooltip("Copy value")
                        })),
                );
            }
        }

        let mut actions = row().gap_2();
        if let Some(target) = warp_target {
            let ready = attached_here && self.ready();
            actions = actions.child(
                self.button(
                    format!("map3d-warp-{map_id}-{:.1}-{:.1}", coords[0], coords[2]),
                    "Warp here",
                    Action::Map(super::super::map::MapAction::WarpTarget(game, target)),
                    ready,
                    cx,
                )
                .primary()
                .icon(icon("travel"))
                .flex_1()
                .tooltip(if ready {
                    "Warp directly to these native map coordinates"
                } else {
                    "Attach to the game to warp"
                }),
            );
        } else {
            actions = actions.child(
                Button::new("map3d-warp-unavailable")
                    .label("Warp unavailable")
                    .disabled(true)
                    .flex_1()
                    .tooltip("No coordinate warp anchor is registered for this map"),
            );
        }
        actions = actions.child(
            self.button(
                "map3d-focus-selected",
                "Focus",
                Action::Map3d(Map3dAction::FocusPoint(coords_f32)),
                true,
                cx,
            )
            .ghost(),
        );
        body = body.child(actions);

        // Persistent location-referenced note in the active MapInstance (`data.sqlite`).
        let target = veyveytool_core::maps::AnnotationTarget::Position {
            position: veyveytool_core::maps::Position {
                space_id: map_id.clone(),
                coordinates: coords,
                accuracy: veyveytool_core::maps::Accuracy::FilePlacement,
            },
        };
        let instance_id = self.maps.instances.active_mut(edition).id;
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
                    .placeholder("Notes for this location. Link places with [[Name]].");
                state.set_value(text, window, cx);
                state
            });
            let note_target = target.clone();
            let save_label = note_label.clone();
            let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
                if let InputEvent::Change = event {
                    let value = state.read(cx).value().to_string();
                    this.maps
                        .instances
                        .active_mut(edition)
                        .edit(&note_target, |n| {
                            n.note = value;
                            if n.label.is_empty() {
                                n.label = save_label.clone();
                            }
                        });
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
                .child(super::super::widgets::card_title("Location note"))
                .child(self.note_editor(&state, cx).h(px(140.))),
        );

        body.into_any_element()
    }
}
