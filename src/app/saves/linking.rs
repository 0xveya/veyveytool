//! What a save can be bound to: places, items, workspaces and presets.
use super::*;
use veyveytool_core::library::presets::{Kind, Shelf};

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

    pub(super) fn about_save(&self, entry: EntryId) -> About {
        About {
            key: NoteKey::Save(entry),
            games: self.saves_editions(),
        }
    }

    /// Everything a save can be bound to, as rows that bind what's selected
    /// now, whatever is by the time one is picked.
    pub(super) fn link_items(&self) -> Vec<PickItem> {
        let entries = self.edited();
        (self.link_targets(&self.saves_editions()).into_iter())
            .map(|(link, detail, game)| PickItem {
                title: link.name.clone(),
                detail,
                action: Action::Saves(SavesAction::Edit(
                    entries.clone(),
                    Rc::new([Edit::Link(link, true)]),
                )),
                game,
            })
            .collect()
    }

    /// Places and items of these games, workspaces, loadouts and presets,
    /// each with what kind of thing it is.
    pub(in crate::app) fn link_targets(
        &self,
        editions: &[GameEdition],
    ) -> Vec<(Link, String, Option<Game>)> {
        let mut found: Vec<_> = links::catalog(editions)
            .into_iter()
            .map(|target| {
                let game = target.game();
                let (kind, id) = match &target {
                    links::Target::Place { place, .. } => ("place", place.place_id.clone()),
                    // Catalog positions change between versions, names don't.
                    links::Target::Item { name, .. } => ("item", name.clone()),
                };
                let link = Link {
                    kind: kind.into(),
                    game: game_id(game).into(),
                    id,
                    name: target.name().to_owned(),
                };
                (link, kind_of(&target), Some(game))
            })
            .collect();
        found.extend(self.workspaces.store.entries.iter().map(|workspace| {
            let link = Link {
                kind: "workspace".into(),
                game: String::new(),
                id: workspace.id.to_string(),
                name: workspace.name.clone(),
            };
            (link, "workspace".into(), workspace.game())
        }));
        let games = (LINK_GAMES.into_iter()).filter(|game| editions.contains(&(*game).into()));
        for game in games {
            for (kind, id) in [(Kind::Loadout, "loadout"), (Kind::Graces, "graces")] {
                let shelf = Shelf { game, kind };
                found.extend(self.preset_names(shelf).into_iter().map(|name| {
                    let link = Link {
                        kind: id.into(),
                        game: game_id(game).into(),
                        id: name.clone(),
                        name,
                    };
                    (link, shelf.noun().into(), Some(game))
                }));
            }
        }
        found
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
                let (kind, section) = if link.kind == "loadout" {
                    (Kind::Loadout, Section::Items)
                } else {
                    (Kind::Graces, Section::Travel)
                };
                let shelf = Shelf { game, kind };
                if !self.preset_names(shelf).contains(&link.id) {
                    return self.set_status(gone, true);
                }
                self.choose_preset(shelf, link.id.clone());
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
