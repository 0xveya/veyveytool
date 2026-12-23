//! What a save can be bound to: places, items, workspaces and presets.
use super::*;

pub(super) fn kind_of(target: &links::Target) -> String {
    match target {
        links::Target::Place { kind, .. } => kind.clone(),
        links::Target::Item { .. } => "item".into(),
    }
}

impl Desktop {
    pub(super) fn saves_editions(&self) -> Vec<GameEdition> {
        match self.saves_game() {
            Some(game) => vec![game.into()],
            None => map::scope_games(&Default::default(), self.context().game),
        }
    }

    /// Everything a save can be bound to: places and items of its game,
    /// workspaces, loadouts and grace presets.
    pub(super) fn link_items(&self) -> Vec<PickItem> {
        let editions = self.saves_editions();
        // What's selected now, whatever is by the time one is picked.
        let entries = self.edited();
        let item = |link: Link, detail: String, game: Option<Game>| PickItem {
            title: link.name.clone(),
            detail,
            action: Action::Saves(SavesAction::Edit(
                entries.clone(),
                Rc::new([Edit::Link(link, true)]),
            )),
            game,
        };
        let mut items: Vec<_> = links::catalog(&editions)
            .into_iter()
            .map(|target| {
                let game = target.game();
                let (kind, id) = match &target {
                    links::Target::Place { place, .. } => ("place", place.place_id.clone()),
                    // Catalog positions change between versions, names don't.
                    links::Target::Item { name, .. } => ("item", name.clone()),
                };
                item(
                    Link {
                        kind: kind.into(),
                        game: game_id(game).into(),
                        id,
                        name: target.name().to_owned(),
                    },
                    kind_of(&target),
                    Some(game),
                )
            })
            .collect();
        items.extend(self.workspaces.store.entries.iter().map(|workspace| {
            item(
                Link {
                    kind: "workspace".into(),
                    game: String::new(),
                    id: workspace.id.to_string(),
                    name: workspace.name.clone(),
                },
                "workspace".into(),
                workspace.game(),
            )
        }));
        if editions.contains(&GameEdition::EldenRing) {
            use veyveytool_core::library::presets::Kind;
            for (kind, id) in [(Kind::Loadout, "loadout"), (Kind::Graces, "graces")] {
                items.extend(
                    self.snapshot
                        .er_presets
                        .names(kind)
                        .into_iter()
                        .map(|name| {
                            item(
                                Link {
                                    kind: id.into(),
                                    game: game_id(Game::EldenRing).into(),
                                    id: name.clone(),
                                    name,
                                },
                                kind.noun().into(),
                                Some(Game::EldenRing),
                            )
                        }),
                );
            }
        }
        items
    }

    pub(super) fn open_save_link(
        &mut self,
        link: &Link,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let game = LINK_GAMES
            .into_iter()
            .find(|game| game_id(*game) == link.game);
        let gone = format!("{} doesn't exist anymore", link.name);
        match (&*link.kind, game) {
            ("place", Some(_)) => {
                self.open_link(&format!("place|{}|{}", link.game, link.id), window, cx);
            }
            ("item", Some(game)) => {
                let index = library::entries(game, Library::Items)
                    .into_iter()
                    .position(|item| item.name == link.id);
                match index {
                    Some(index) => {
                        self.open_link(&format!("item|{}|{index}", link.game), window, cx);
                    }
                    None => self.set_status(gone, true),
                }
            }
            ("workspace", _) => {
                match link
                    .id
                    .parse()
                    .ok()
                    .filter(|id| self.workspaces.store.get(*id).is_some())
                {
                    Some(id) => self.action(Action::OpenCustom(id), window, cx),
                    None => self.set_status(gone, true),
                }
            }
            ("loadout" | "graces", Some(game)) => {
                use veyveytool_core::library::presets::Kind;
                let (kind, section) = if link.kind == "loadout" {
                    (Kind::Loadout, Section::Items)
                } else {
                    (Kind::Graces, Section::Travel)
                };
                if !self.snapshot.er_presets.names(kind).contains(&link.id) {
                    return self.set_status(gone, true);
                }
                self.presets.er_preset.insert(kind, link.id.clone());
                self.go(Location {
                    tab: Tab::Practice,
                    context: FeatureContext { game, section },
                });
            }
            _ => self.set_status(format!("{} was made by a newer version", link.name), true),
        }
    }

    /// Choose a `[[link]]` for the open note.
    pub(super) fn pick_note_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.saves.note.as_ref().map(|note| note.entry) else {
            return;
        };
        let items = links::catalog(&self.saves_editions())
            .into_iter()
            .map(|target| PickItem {
                title: target.name().to_owned(),
                detail: kind_of(&target),
                action: Action::Saves(SavesAction::InsertNoteLink(
                    entry,
                    format!("[[{}]]", target.name()),
                )),
                game: Some(target.game()),
            })
            .collect();
        self.open_picker(items, "Link a place or item…", window, cx);
    }

    /// Put a link into the note it was chosen for, if that's still open.
    pub(super) fn insert_note_link(
        &mut self,
        entry: EntryId,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = self.saves.note.as_ref();
        let note = note.filter(|note| note.entry == entry);
        if let Some(state) = note.map(|note| note.state.clone()) {
            state.update(cx, |state, cx| {
                state.focus(window, cx);
                state.insert(format!("{text} "), window, cx);
            });
        }
    }
}
