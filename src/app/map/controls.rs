use super::*;

fn categories_button_label(shown: usize, total: usize) -> String {
    if shown == total {
        "All categories".to_string()
    } else {
        format!("{shown} of {total} categories")
    }
}

fn sorted_unique_areas<'a>(
    areas: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<(String, String)> {
    let mut area_names: Vec<(String, String)> = areas
        .into_iter()
        .map(|(id, name)| (id.to_owned(), name.to_owned()))
        .collect();
    area_names.sort_by(|a, b| a.1.cmp(&b.1));
    area_names.dedup_by(|a, b| a.0 == b.0);
    area_names
}

fn selected_area_label(area: Option<&str>, area_names: &[(String, String)]) -> String {
    area.and_then(|id| area_names.iter().find(|(a, _)| a == id))
        .map_or("Whole world".to_string(), |(_, n)| n.clone())
}

impl Desktop {
    /// Map toolbar controls shown in the Practice toolbar for the Map feature.
    pub(in crate::app) fn map_toolbar(&mut self, game: Game, cx: &mut Context<Self>) -> Div {
        #[cfg(feature = "viewer3d")]
        if self.map_view(game).in_3d(game) {
            return self.map3d_toolbar(game, cx);
        }
        let Some(geometry) = self.geometry(game) else {
            return row();
        };
        let view = self
            .maps
            .views
            .entry(veyveytool_core::route::game_id(game))
            .or_default();
        let hidden = view.hidden.clone();
        let marks = view.marks;
        let area = view.area.clone();
        let all_routes = view.all_routes;
        let show_trail = view.show_trail;
        let edition = geometry.game;

        let bar = row().gap_2().flex_wrap();
        #[cfg(feature = "viewer3d")]
        let bar = bar.when(super::super::map3d::game_to_title(game).is_some(), |r| {
            r.child(self.map_2d_3d_toggle(game, cx))
        });
        let bar = bar.child(self.icon_button(
            "map-find",
            "search",
            "Find a place · Link places in notes with [[Name]]",
            Action::Map(MapAction::Find(game)),
            true,
            cx,
        ));
        let bar = if maps::library::HAS_LAYOUTS {
            bar.child(self.map_categories_menu(game, &geometry, hidden, cx))
                .child(self.map_areas_menu(game, &geometry, area, cx))
                .child(self.map_marks_segments(game, marks, cx))
                .child(
                    self.button(
                        "map-routes",
                        "Routes",
                        Action::Map(MapAction::Routes(game)),
                        true,
                        cx,
                    )
                    .small()
                    .ghost()
                    .selected(all_routes)
                    .tooltip("Show every route, or only the selected place's"),
                )
                .child(self.map_trail_menu(game, show_trail, cx))
        } else {
            bar
        };
        bar.child(self.map_instance_menu(game, edition, cx))
    }

    #[cfg(feature = "viewer3d")]
    fn map_2d_3d_toggle(&self, game: Game, cx: &Context<Self>) -> Div {
        row()
            .gap_1()
            .child(
                Button::new("map-toggle-2d-active")
                    .small()
                    .ghost()
                    .selected(true)
                    .label("2D"),
            )
            .child(
                self.button(
                    "map-toggle-3d",
                    "3D",
                    Action::Map3d(super::super::map3d::Map3dAction::Toggle3d(game)),
                    true,
                    cx,
                )
                .small()
                .ghost(),
            )
    }

    fn map_categories_menu(
        &self,
        game: Game,
        geometry: &Geometry,
        hidden: BTreeSet<&'static str>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let present: Vec<MarkerIcon> = MarkerIcon::ALL
            .into_iter()
            .filter(|i| geometry.pack.places.iter().any(|p| p.icon == *i))
            .collect();
        let shown = present
            .iter()
            .filter(|i| !hidden.contains(icon_name(**i)))
            .count();
        let edition = geometry.game;
        let desktop = cx.entity();
        Button::new("map-categories")
            .small()
            .ghost()
            .label(categories_button_label(shown, present.len()))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.item(Desktop::menu_action(
                    &desktop,
                    "Show all",
                    Action::Map(MapAction::ShowAll(game)),
                ));
                menu = menu.separator();
                for icon in &present {
                    let name = icon_name(*icon);
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            icon_label(*icon, edition),
                            Action::Map(MapAction::Category(game, name)),
                        )
                        .checked(!hidden.contains(name)),
                    );
                }
                menu = menu.separator();
                for icon in &present {
                    menu = menu.item(Desktop::menu_action(
                        &desktop,
                        format!("Only {}", icon_label(*icon, edition).to_lowercase()),
                        Action::Map(MapAction::Only(game, icon_name(*icon))),
                    ));
                }
                menu.min_w(px(220.))
            })
            .into_any_element()
    }

    fn map_areas_menu(
        &self,
        game: Game,
        geometry: &Geometry,
        area: Option<String>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let area_names = sorted_unique_areas(
            geometry
                .areas
                .iter()
                .map(|a| (a.id.as_str(), a.name.as_str())),
        );
        let area_label = selected_area_label(area.as_deref(), &area_names);
        let desktop = cx.entity();
        Button::new("map-area")
            .small()
            .ghost()
            .label(area_label)
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.item(
                    Desktop::menu_action(
                        &desktop,
                        "Whole world",
                        Action::Map(MapAction::Area(game, None)),
                    )
                    .checked(area.is_none()),
                );
                menu = menu.separator();
                for (id, name) in &area_names {
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            name.clone(),
                            Action::Map(MapAction::Area(game, Some(id.clone()))),
                        )
                        .checked(area.as_ref() == Some(id)),
                    );
                }
                menu.max_h(px(420.)).min_w(px(220.))
            })
            .into_any_element()
    }

    fn map_marks_segments(&self, game: Game, marks: Marks, cx: &Context<Self>) -> Div {
        let mut segments = row().gap_1();
        for option in Marks::ALL {
            segments = segments.child(
                self.button(
                    format!("map-marks-{option:?}"),
                    option.label(),
                    Action::Map(MapAction::Marks(game, option)),
                    true,
                    cx,
                )
                .small()
                .ghost()
                .selected(marks == option),
            );
        }
        segments
    }

    fn map_trail_menu(&self, game: Game, show_trail: bool, cx: &Context<Self>) -> AnyElement {
        let desktop = cx.entity();
        Button::new("map-trail")
            .small()
            .ghost()
            .label("Trail")
            .selected(show_trail)
            .tooltip("Show where you walked this session")
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                menu.item(Desktop::menu_action(
                    &desktop,
                    "Show or hide trail",
                    Action::Map(MapAction::Trail(game)),
                ))
                .item(Desktop::menu_action(
                    &desktop,
                    "Clear trail",
                    Action::Map(MapAction::ClearTrail(game)),
                ))
            })
            .into_any_element()
    }

    fn map_instance_menu(
        &self,
        game: Game,
        edition: GameEdition,
        cx: &Context<Self>,
    ) -> AnyElement {
        let instances: Vec<(u64, String)> = self
            .maps
            .instances
            .for_game(edition)
            .map(|i| (i.id, i.label()))
            .collect();
        let active = self
            .maps
            .instances
            .active(edition)
            .map(|i| (i.id, i.name.clone()));
        let active_id = active.as_ref().map(|a| a.0);
        let desktop = cx.entity();
        Button::new("map-instance")
            .small()
            .ghost()
            .icon(icon("dashboard").size(px(14.)))
            .label(active.map_or("Default".to_string(), |a| a.1))
            .tooltip("Map instance: marks, goals and notes for a run or category")
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (id, label) in &instances {
                    menu = menu.item(
                        Desktop::menu_action(
                            &desktop,
                            label.clone(),
                            Action::Map(MapAction::Instance(game, *id)),
                        )
                        .checked(Some(*id) == active_id),
                    );
                }
                if !instances.is_empty() {
                    menu = menu.separator();
                }
                menu = menu.item(
                    Desktop::menu_action(
                        &desktop,
                        "New instance for a run…",
                        Action::Map(MapAction::NewInstance(game)),
                    )
                    .icon(icon("add")),
                );
                if let Some(id) = active_id {
                    menu = menu
                        .item(Desktop::menu_action(
                            &desktop,
                            "Run, category and tags…",
                            Action::EditScope(ScopeTarget::MapInstance(id)),
                        ))
                        .item(Desktop::menu_action(
                            &desktop,
                            "Delete this instance",
                            Action::Map(MapAction::DeleteInstance(id)),
                        ));
                }
                menu.min_w(px(240.))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{categories_button_label, selected_area_label, sorted_unique_areas};

    #[test]
    fn categories_button_label_formats_all_and_partial() {
        assert_eq!(categories_button_label(5, 5), "All categories");
        assert_eq!(categories_button_label(3, 5), "3 of 5 categories");
    }

    #[test]
    fn sorted_unique_areas_sorts_by_name_and_dedups_by_id() {
        let areas = sorted_unique_areas([
            ("burg", "Undead Burg"),
            ("anor", "Anor Londo"),
            ("anor", "Anor Londo"),
        ]);
        assert_eq!(
            areas,
            vec![
                ("anor".into(), "Anor Londo".into()),
                ("burg".into(), "Undead Burg".into()),
            ]
        );
    }

    #[test]
    fn selected_area_label_resolves_name_or_defaults_to_whole_world() {
        let areas = vec![("burg".into(), "Undead Burg".into())];
        assert_eq!(selected_area_label(None, &areas), "Whole world");
        assert_eq!(selected_area_label(Some("burg"), &areas), "Undead Burg");
        assert_eq!(selected_area_label(Some("missing"), &areas), "Whole world");
    }
}
