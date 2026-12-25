use super::*;

impl Desktop {
    /// Open a `[[link]]` from a note: a place opens the map on it, an item
    /// opens Practice → Items.
    pub(in crate::app) fn open_link(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut parts = id.splitn(3, '|');
        let (Some(kind), Some(game), Some(rest)) = (parts.next(), parts.next(), parts.next())
        else {
            return;
        };
        let Some(game) = veyveytool_core::custom::GAMES
            .into_iter()
            .find(|g| veyveytool_core::route::game_id(*g) == game)
        else {
            return;
        };
        if game != self.context().game && self.snapshot.connection.is_some() {
            self.feedback.status = format!("Detach to open {game}");
            cx.notify();
            return;
        }
        match kind {
            "place" => {
                let Some(geometry) = self.geometry(game) else {
                    return;
                };
                let index = geometry.pack.places.iter().position(|p| p.id == rest);
                self.action(Action::Go(Destination::Game(game)), window, cx);
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext {
                        game,
                        section: Section::Map,
                    },
                });
                self.map_action(MapAction::Select(game, index, true), window, cx);
            }
            "item" => {
                if let Ok(index) = rest.parse::<usize>() {
                    self.go(Location {
                        tab: Tab::Practice,
                        context: FeatureContext {
                            game,
                            section: Section::Items,
                        },
                    });
                    self.workspace.feature_mut().reveal(Library::Items, index);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    /// Resolve note links with a cache (fuzzy item matching is not free).
    pub(in crate::app) fn resolve_links(
        &mut self,
        games: &[GameEdition],
        text: &str,
    ) -> Vec<(std::ops::Range<usize>, links::Target)> {
        let key_games: String = games.iter().map(|g| format!("{g:?}")).collect();
        links::parse(text)
            .into_iter()
            .filter_map(|(range, inner)| {
                let key = format!("{key_games}|{inner}");
                let target = self
                    .maps
                    .links
                    .entry(key)
                    .or_insert_with(|| links::resolve(games, inner))
                    .clone()?;
                Some((range, target))
            })
            .collect()
    }

    /// Turn every resolved `[[link]]` in a note into a clickable token.
    pub(in crate::app) fn refresh_note_tokens(
        &mut self,
        state: &Entity<gpui::component::input::TextareaState>,
        games: &[GameEdition],
        cx: &mut Context<Self>,
    ) {
        use gpui::base::input::{InlineToken, InputContent};
        let text = state.read(cx).value().to_string();
        let mut content = InputContent::new(text.clone());
        for (range, target) in self.resolve_links(games, &text) {
            let token = InlineToken::new(link_id(&target), text[range.clone()].to_owned())
                .with_label(target.name().to_owned());
            if let Ok(next) = content.clone().with_token(range, token) {
                content = next;
            }
        }
        state.update(cx, |state, cx| {
            // A token may not cut through the caret while typing; retry later.
            let _ = state.set_tokens(content, cx);
        });
    }

    /// Notes that link to `place` (workspace notes and other map notes).
    pub(super) fn backlinks(&mut self, geometry: &Geometry, index: usize) -> Vec<(String, Action)> {
        let Some(place) = geometry.pack.places.get(index) else {
            return Vec::new();
        };
        let game = geometry.game.backend();
        let mut found = self.saves.linked_to_place(game, &place.id);
        found.extend(self.splits_at_place(game, &place.id, &place.name));
        let workspaces: Vec<(u64, String, String, Vec<GameEdition>)> = self
            .workspaces
            .store
            .entries
            .iter()
            .filter(|w| w.notes.contains("[["))
            .map(|w| {
                let games = scope_games(&w.scope(), game);
                (w.id, w.name.clone(), w.notes.clone(), games)
            })
            .collect();
        for (id, name, notes, games) in workspaces {
            if self
                .resolve_links(&games, &notes)
                .iter()
                .any(|(_, t)| matches!(t, links::Target::Place { place: r, .. } if r.place_id == place.id))
            {
                found.push((format!("Workspace · {name}"), Action::OpenCustom(id)));
            }
        }
        let notes: Vec<(AnnotationTarget, String)> = self
            .maps
            .instances
            .active(geometry.game)
            .map(|i| {
                i.notes
                    .iter()
                    .filter(|n| n.note.contains("[["))
                    .map(|n| (n.target.clone(), n.note.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (target, note) in notes {
            if self
                .resolve_links(&[geometry.game], &note)
                .iter()
                .any(|(_, t)| matches!(t, links::Target::Place { place: r, .. } if r.place_id == place.id))
            {
                let from = geometry
                    .pack
                    .places
                    .iter()
                    .position(|p| geometry.pack.annotation_target(p) == target);
                if let Some(from) = from.filter(|f| *f != index) {
                    found.push((
                        format!("Note on {}", geometry.pack.places[from].name),
                        Action::Map(MapAction::Select(game, Some(from), true)),
                    ));
                }
            }
        }
        found
    }

    /// A notes text area whose `[[links]]` render as clickable chips.
    pub(in crate::app) fn note_editor(
        &self,
        state: &Entity<gpui::component::input::TextareaState>,
        cx: &Context<Self>,
    ) -> gpui::component::input::Textarea {
        let desktop = cx.entity().downgrade();
        gpui::component::input::Textarea::new(state)
            .token(|token, _, _| {
                let id = token.token().id().to_string();
                let icon = link_icon(&id);
                gpui::component::input::InputToken::new(token)
                    .icon(gpui::component::Icon::default().path(format!("map-icons/{icon}.svg")))
                    .text_color(rgb(0xf0c27a))
            })
            .on_token_click(move |event, window, cx| {
                let id = event.token().id().to_string();
                if let Some(desktop) = desktop.upgrade() {
                    desktop.update(cx, |this, cx| this.open_link(&id, window, cx));
                }
            })
    }

    /// Fuzzy picker of places and items that inserts a `[[link]]`.
    pub(in crate::app) fn pick_link(
        &mut self,
        target: LinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let games = match target {
            LinkTarget::Place(game, _) => vec![GameEdition::from(game)],
            LinkTarget::Workspace(id) => self
                .workspaces
                .store
                .get(id)
                .map(|w| scope_games(&w.scope(), self.context().game))
                .unwrap_or_default(),
        };
        let multi = games.len() > 1;
        let items = links::catalog(&games)
            .into_iter()
            .map(|t| {
                let prefix = if multi {
                    format!("{}: ", veyveytool_core::custom::game_label(t.game()))
                } else {
                    String::new()
                };
                PickItem {
                    title: t.name().to_owned(),
                    detail: match &t {
                        links::Target::Place { kind, .. } => kind.clone(),
                        links::Target::Item { .. } => "item".into(),
                    },
                    action: Action::InsertLink(target, format!("[[{prefix}{}]]", t.name())),
                    game: Some(t.game()),
                }
            })
            .collect();
        self.open_picker(items, "Link a place or item…", window, cx);
    }

    pub(in crate::app) fn insert_link(
        &mut self,
        target: LinkTarget,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = match target {
            LinkTarget::Workspace(id) => self.workspaces.notes.get(&id).map(|n| n.state.clone()),
            LinkTarget::Place(game, index) => {
                let edition = GameEdition::from(game);
                let instance = self.maps.instances.active_mut(edition).id;
                self.geometry(game)
                    .and_then(|g| Self::annotation(&g, index))
                    .and_then(|target| self.maps.notes.get(&format!("{instance}|{target:?}")))
                    .map(|n| n.state.clone())
            }
        };
        if let Some(state) = state {
            state.update(cx, |state, cx| {
                let value = state.value().to_string();
                let joined = if value.is_empty() || value.ends_with(char::is_whitespace) {
                    format!("{value}{text} ")
                } else {
                    format!("{value} {text} ")
                };
                state.set_value(joined, window, cx);
            });
            // set_value does not emit Change; store and tokenize explicitly.
            let value = state.read(cx).value().to_string();
            match target {
                LinkTarget::Workspace(id) => {
                    if let Some(workspace) = self.workspaces.store.get_mut(id) {
                        workspace.notes = value;
                    }
                    self.schedule_custom_save(cx);
                    let games = self
                        .workspaces
                        .store
                        .get(id)
                        .map(|w| scope_games(&w.scope(), self.context().game))
                        .unwrap_or_default();
                    self.refresh_note_tokens(&state, &games, cx);
                }
                LinkTarget::Place(game, index) => {
                    if let Some(geometry) = self.geometry(game)
                        && let Some(annotation) = Self::annotation(&geometry, index)
                    {
                        self.maps
                            .instances
                            .active_mut(geometry.game)
                            .edit(&annotation, |n| n.note = value);
                        self.schedule_instances_save(cx);
                        self.refresh_note_tokens(&state, &[geometry.game], cx);
                    }
                }
            }
            state.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }
}
