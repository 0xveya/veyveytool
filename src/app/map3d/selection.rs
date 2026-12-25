//! The detail panel for what is selected in the 3D map: its facts, a warp and
//! a note kept at its position.
use super::*;
use veyveytool_core::maps::{Accuracy, AnnotationTarget, GameEdition, Position, warp::WarpTarget};
use veyveytool_inspector::map3d::{MapEnemy, MapRegion};

/// A trigger's name, or its kind and index when it has none.
pub(super) fn region_title(region: &MapRegion, index: usize) -> String {
    if region.name.is_empty() {
        format!("{} #{index}", region.kind.label())
    } else {
        region.name.clone()
    }
}

#[derive(Debug, PartialEq)]
struct Fact {
    label: &'static str,
    value: SharedString,
    copyable: bool,
}

/// What only triggers have.
struct RegionFacts {
    kind: &'static str,
    rows: Vec<Fact>,
}

/// What the panel says about a selection, whatever its kind.
struct SelectionDetail {
    heading: SharedString,
    subtitle: SharedString,
    map_id: String,
    coordinates: [f64; 3],
    yaw_rad: f64,
    accent: u32,
    /// Name given to a note written here.
    note_label: String,
    region: Option<RegionFacts>,
}

impl SelectionDetail {
    fn enemy(map_id: &str, enemy: &MapEnemy) -> Self {
        let kind = if enemy.is_boss { "Boss" } else { "Enemy" };
        Self {
            heading: enemy.display_name.clone().into(),
            subtitle: format!("{kind} · {} · {} · {map_id}", enemy.model_name, enemy.name).into(),
            map_id: map_id.to_owned(),
            coordinates: enemy.position.to_array().map(f64::from),
            yaw_rad: f64::from(enemy.rotation_deg.y).to_radians(),
            accent: if enemy.is_boss { 0xf5b83d } else { 0xe5534b },
            note_label: format!("{} ({})", enemy.display_name, enemy.model_name),
            region: None,
        }
    }

    fn region(map_id: &str, index: usize, region: &MapRegion) -> Self {
        let name = region_title(region, index);
        let kind = region.kind.label();
        Self {
            subtitle: match region.msb_type {
                Some(msb_type) => format!("{kind} ({msb_type}) · {map_id}"),
                None => format!("{kind} · {map_id}"),
            }
            .into(),
            map_id: map_id.to_owned(),
            coordinates: region.position.to_array().map(f64::from),
            yaw_rad: f64::from(region.rotation_deg.y).to_radians(),
            accent: region.kind.rgb_hex(),
            note_label: name.clone(),
            region: Some(RegionFacts {
                kind,
                rows: region_rows(region, &name),
            }),
            heading: name.into(),
        }
    }

    fn note(map_id: &str, coordinates: [f64; 3], label: &str) -> Self {
        Self {
            heading: label.to_owned().into(),
            subtitle: format!("Location note · {map_id}").into(),
            map_id: map_id.to_owned(),
            coordinates,
            yaw_rad: 0.0,
            accent: 0xf0c27a,
            note_label: label.to_owned(),
            region: None,
        }
    }

    fn warp_target(&self, edition: GameEdition) -> Option<WarpTarget> {
        let map = parse_map_id(&self.map_id)?;
        veyveytool_core::maps::warp::point_for_map(edition, map, self.coordinates, self.yaw_rad)
    }
}

/// Shape, plus the ID, MSB name and rotation where they add something.
fn region_rows(region: &MapRegion, shown_name: &str) -> Vec<Fact> {
    let mut rows = vec![Fact {
        label: "Shape",
        value: region.shape_label().into(),
        copyable: false,
    }];
    if let Some(id) = region.entity_id {
        rows.push(Fact {
            label: "Entity ID",
            value: id.to_string().into(),
            copyable: true,
        });
    }
    if !region.raw_name.is_empty() && region.raw_name != shown_name {
        rows.push(Fact {
            label: "MSB name",
            value: region.raw_name.clone().into(),
            copyable: true,
        });
    }
    let rotation = region.rotation_deg;
    if rotation.length_squared() > 0.01 {
        rows.push(Fact {
            label: "Rotation",
            value: format!("{:.1}°, {:.1}°, {:.1}°", rotation.x, rotation.y, rotation.z).into(),
            copyable: false,
        });
    }
    rows
}

impl Map3dState {
    /// Looks the selection up in its loaded scene, or says why it can't be.
    fn selection_detail(
        &self,
        title: Option<Title>,
        selection: &Map3dSelection,
    ) -> Result<SelectionDetail, &'static str> {
        let scene = |map_id: &str| {
            title
                .and_then(|title| {
                    self.scenes
                        .loaded(title, map_id, self.display.full_res())
                        .next()
                })
                .ok_or("Map scene not loaded")
        };
        match selection {
            Map3dSelection::Enemy { map_id, index } => scene(map_id)?
                .enemies
                .get(*index)
                .map(|enemy| SelectionDetail::enemy(map_id, enemy))
                .ok_or("Enemy not found"),
            Map3dSelection::Region { map_id, index } => scene(map_id)?
                .regions
                .get(*index)
                .map(|region| SelectionDetail::region(map_id, *index, region))
                .ok_or("Trigger not found"),
            Map3dSelection::Note {
                map_id,
                coordinates,
                label,
            } => Ok(SelectionDetail::note(map_id, *coordinates, label)),
        }
    }
}

fn detail_header(detail: &SelectionDetail) -> Div {
    let accent = detail.accent;
    row()
        .gap_2()
        .items_center()
        .child(div().size(dp(12.)).rounded_full().bg(rgb(accent)))
        .child(
            column()
                .min_w_0()
                .flex_1()
                .child(
                    label(detail.heading.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .child(muted(detail.subtitle.clone()).truncate()),
        )
        .children(detail.region.as_ref().map(|region| {
            div()
                .px(dp(6.))
                .py(dp(2.))
                .rounded(dp(4.))
                .bg(rgba((accent << 8) | 0x26))
                .text_size(dp(11.))
                .text_color(rgb(accent))
                .whitespace_nowrap()
                .child(region.kind)
        }))
}

impl Desktop {
    /// Detail panel for a selected 3D enemy, trigger/region, or pinned location note.
    pub(in crate::app) fn map3d_selection_detail(
        &mut self,
        game: Game,
        selection: &Map3dSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let detail = match self
            .maps
            .map3d
            .selection_detail(game_to_title(game), selection)
        {
            Ok(detail) => detail,
            Err(message) => return column().p_3().child(muted(message)).into_any_element(),
        };
        column()
            .gap_3()
            .p_3()
            .child(detail_header(&detail))
            .children(self.map3d_detail_facts(&detail, cx))
            .child(self.map3d_detail_actions(game, &detail, cx))
            .child(self.map3d_note(GameEdition::from(game), &detail, window, cx))
            .into_any_element()
    }

    /// The coordinates and a trigger's own facts, one row each.
    fn map3d_detail_facts(&self, detail: &SelectionDetail, cx: &Context<Self>) -> Vec<Div> {
        let copy_button = |id: SharedString, text: &str, tooltip: &'static str| {
            self.button(
                id,
                "",
                Action::Go(Destination::Copy(text.to_owned())),
                true,
                cx,
            )
            .xsmall()
            .ghost()
            .icon(icon("copy"))
            .tooltip(tooltip)
        };
        let fact_row = |name: &'static str, value: Div| {
            row()
                .h(dp(ROW_HEIGHT))
                .gap_2()
                .items_center()
                .child(label(name).flex_1())
                .child(value)
        };
        let [x, y, z] = detail.coordinates;
        let coordinates = format!("{x:.1}, {y:.1}, {z:.1}");
        let mut rows =
            vec![
                fact_row("Coordinates", muted(coordinates.clone())).child(copy_button(
                    "map3d-copy-coords".into(),
                    &coordinates,
                    "Copy coordinates",
                )),
            ];
        let facts = detail.region.iter().flat_map(|region| &region.rows);
        rows.extend(facts.enumerate().map(|(i, fact)| {
            fact_row(fact.label, muted(fact.value.clone()).truncate()).children(fact.copyable.then(
                || {
                    let id = format!("map3d-reg-copy-{i}").into();
                    copy_button(id, &fact.value, "Copy value")
                },
            ))
        }));
        rows
    }

    fn map3d_detail_actions(
        &self,
        game: Game,
        detail: &SelectionDetail,
        cx: &Context<Self>,
    ) -> Div {
        let [x, y, z] = detail.coordinates;
        let warp = if let Some(target) = detail.warp_target(GameEdition::from(game)) {
            let attached_here =
                self.snapshot.connection.is_some() && self.snapshot.game == Some(game);
            let ready = attached_here && self.ready();
            self.button(
                format!("map3d-warp-{}-{x:.1}-{z:.1}", detail.map_id),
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
            })
        } else {
            Button::new("map3d-warp-unavailable")
                .label("Warp unavailable")
                .disabled(true)
                .flex_1()
                .tooltip("No coordinate warp anchor is registered for this map")
        };
        row().gap_2().child(warp).child(
            self.button(
                "map3d-focus-selected",
                "Focus",
                Action::Map3d(Map3dAction::FocusPoint([x as f32, y as f32, z as f32])),
                true,
                cx,
            )
            .ghost(),
        )
    }

    /// Persistent location-referenced note in the active MapInstance (`data.sqlite`).
    fn map3d_note(
        &mut self,
        edition: GameEdition,
        detail: &SelectionDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = AnnotationTarget::Position {
            position: Position {
                space_id: detail.map_id.clone(),
                coordinates: detail.coordinates,
                accuracy: Accuracy::FilePlacement,
            },
        };
        let instance_id = self.maps.instances.active_mut(edition).id;
        let key = format!("{instance_id}|{target:?}");
        let state = match self.maps.notes.get(&key) {
            Some(entry) => entry.state.clone(),
            None => {
                let entry = self.open_map3d_note(edition, target, &detail.note_label, window, cx);
                let state = entry.state.clone();
                self.maps.notes.insert(key, entry);
                state
            }
        };
        column()
            .gap_1()
            .child(super::super::widgets::card_title("Location note"))
            .child(self.note_editor(&state, EditorSize::Height(140.), window, cx))
    }

    /// An editor on the note at `target`, saving as it is typed. A new note
    /// is named `label`.
    fn open_map3d_note(
        &mut self,
        edition: GameEdition,
        target: AnnotationTarget,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NotesEntry {
        let text = self
            .maps
            .instances
            .active(edition)
            .and_then(|i| i.note(&target))
            .map(|n| n.note.clone())
            .unwrap_or_default();
        let state = cx.new(|cx| {
            let mut state =
                gpui::component::input::TextareaState::new(window, cx).placeholder("Notes");
            state.set_value(text, window, cx);
            state
        });
        let notes = self.maps.instances.active_mut(edition).id;
        self.refresh_note(&state, About::place(edition, notes, target.clone()), cx);
        let label = label.to_owned();
        let subscription = cx.subscribe_in(&state, window, move |this, state, event, _, cx| {
            if let InputEvent::Change = event {
                let value = state.read(cx).value().to_string();
                this.maps.instances.active_mut(edition).edit(&target, |n| {
                    n.note = value;
                    if n.label.is_empty() {
                        n.label = label.clone();
                    }
                });
                this.schedule_instances_save(cx);
                this.refresh_note(state, About::place(edition, notes, target.clone()), cx);
            }
        });
        NotesEntry {
            state,
            _subscription: subscription,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Map3dSelection, Map3dState, MapRegion, RegionKind, SelectionDetail, Title, Vec3,
        region_rows, region_title,
    };
    use veyveytool_inspector::map3d::RegionShape;

    fn region() -> MapRegion {
        MapRegion {
            name: String::new(),
            raw_name: String::new(),
            kind: RegionKind::Boss,
            msb_type: None,
            entity_id: None,
            position: Vec3::new(1.0, 2.0, 3.0),
            rotation_deg: Vec3::ZERO,
            shape: RegionShape::Point,
        }
    }

    #[test]
    fn unnamed_triggers_are_told_apart_by_index() {
        let mut r = region();
        assert_eq!(
            region_title(&r, 7),
            format!("{} #7", RegionKind::Boss.label())
        );
        r.name = "Fog gate".into();
        assert_eq!(region_title(&r, 7), "Fog gate");
    }

    #[test]
    fn trigger_rows_leave_out_what_is_missing_or_repeated() {
        let labels = |r: &MapRegion, name| -> Vec<&str> {
            region_rows(r, name).iter().map(|row| row.label).collect()
        };
        let mut r = region();
        assert_eq!(labels(&r, "Fog"), ["Shape"]);
        r.entity_id = Some(5);
        r.raw_name = "Fog".into();
        assert_eq!(labels(&r, "Fog"), ["Shape", "Entity ID"]);
        assert_eq!(labels(&r, "Fog gate"), ["Shape", "Entity ID", "MSB name"]);
        r.rotation_deg.y = 90.0;
        let rows = region_rows(&r, "Fog");
        assert_eq!(rows[2].value, "0.0°, 90.0°, 0.0°");
        assert!(rows[1].copyable && !rows[2].copyable);
    }

    #[test]
    fn a_trigger_faces_where_its_rotation_points() {
        let mut r = region();
        r.rotation_deg.y = 180.0;
        r.msb_type = Some("Event");
        let detail = SelectionDetail::region("m10_00_00_00", 0, &r);
        assert!((detail.yaw_rad - std::f64::consts::PI).abs() < 1e-9);
        assert_eq!(detail.coordinates, [1.0, 2.0, 3.0]);
        assert!(detail.subtitle.ends_with("(Event) · m10_00_00_00"));
    }

    #[test]
    fn notes_need_no_scene_but_enemies_do() {
        let state = Map3dState::default();
        let title = Some(Title::EldenRing);
        let map_id = String::from("m60_40_40_00");
        let enemy = Map3dSelection::Enemy {
            map_id: map_id.clone(),
            index: 0,
        };
        assert_eq!(
            state.selection_detail(title, &enemy).err(),
            Some("Map scene not loaded")
        );
        let note = Map3dSelection::Note {
            map_id,
            coordinates: [0.0; 3],
            label: "Camp".into(),
        };
        assert!(
            state
                .selection_detail(title, &note)
                .is_ok_and(|d| d.heading == "Camp")
        );
    }
}
