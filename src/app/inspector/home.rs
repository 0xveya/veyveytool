//! What Home shows of the bosses: their list, pictures, pins and notes.
use super::*;

/// A boss of a game whose files could be read.
pub(in crate::app) struct Boss {
    pub(in crate::app) key: String,
    pub(in crate::app) name: String,
    pub(in crate::app) is_pinned: bool,
}

/// What there is to know about the bosses of a game.
pub(in crate::app) enum Bosses {
    Loading,
    Known(Vec<Boss>),
    /// The game isn't on this computer, or can't be read.
    Unknown,
}

impl Desktop {
    fn home_title(&self, game: Game) -> Option<Title> {
        self.inspector_title(FeatureContext {
            game,
            section: Section::Inspector,
        })
    }

    fn home_enemy(&self, title: Title, key: &str) -> Option<(&Arc<Catalog>, u32)> {
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return None;
        };
        let enemy = catalog.enemies.iter().find(|enemy| enemy.key() == key)?;
        Some((catalog, enemy.id))
    }

    /// Reads what the list of bosses needs, in the background.
    pub(in crate::app) fn ensure_bosses(&mut self, game: Game, cx: &mut Context<Self>) {
        let Some(title) = self.home_title(game) else {
            return;
        };
        self.ensure_catalog(title, cx);
        self.ensure_pinned(title, cx);
        self.ensure_notes(cx);
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
    }

    /// The bosses of a game, each name once.
    pub(in crate::app) fn bosses(&self, game: Game) -> Bosses {
        let Some(title) = self.home_title(game) else {
            return Bosses::Unknown;
        };
        let catalog = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog,
            Some(Load::Failed(_)) => return Bosses::Unknown,
            Some(Load::Loading) | None => return Bosses::Loading,
        };
        let pinned = self.inspector.enemies.pinned.get(&title);
        let mut bosses: Vec<Boss> = Vec::new();
        for enemy in catalog.enemies.iter().filter(|enemy| enemy.boss) {
            let (key, name) = (enemy.key(), enemy.name());
            let is_pinned = pinned.is_some_and(|pinned| pinned.contains(&key));
            match bosses.iter_mut().find(|boss| boss.name == name) {
                // The pinned one stands for those with its name.
                Some(boss) if is_pinned && !boss.is_pinned => {
                    boss.key = key;
                    boss.is_pinned = true;
                }
                Some(_) => {}
                None => bosses.push(Boss {
                    key,
                    name,
                    is_pinned,
                }),
            }
        }
        Bosses::Known(bosses)
    }

    /// How a boss looks, to be given a size.
    pub(in crate::app) fn boss_portrait(&self, game: Game, key: &str) -> Option<Stateful<Div>> {
        #[cfg(feature = "viewer3d")]
        {
            let (catalog, id) = self.home_enemy(self.home_title(game)?, key)?;
            // The pictures have a background of their own, which goes on
            // beside them.
            let [r, g, b] = veyveytool_thumbnails::BACKGROUND.map(u32::from);
            let picture = self.portrait(catalog, catalog.encounter(id)?);
            Some(picture.bg(rgb((r << 16) | (g << 8) | b)))
        }
        #[cfg(not(feature = "viewer3d"))]
        {
            let _ = (game, key);
            None
        }
    }

    pub(in crate::app) fn pin_boss(&self, game: Game, key: &str) -> Option<Action> {
        let title = self.home_title(game)?;
        let pin = EncounterAction::TogglePin(key.to_owned());
        Some(Action::Inspector(pin.of(title)))
    }

    /// The notes on a boss, with their titles.
    pub(in crate::app) fn boss_notes(&self, game: Game, key: &str) -> Vec<(NoteKey, String)> {
        let found = (self.home_title(game)).and_then(|title| {
            let (catalog, id) = self.home_enemy(title, key)?;
            Some((title, catalog.encounter(id)?.chr))
        });
        let Some((title, chr)) = found else {
            return Vec::new();
        };
        let notes = self.inspector.notes.book.notes.iter();
        notes
            .filter(|note| note.is_for(title.short(), chr, key))
            .map(|note| (NoteKey::Strategy(title, note.id), note.title.clone()))
            .collect()
    }

    /// Opens Bosses & AI on a boss.
    pub(in crate::app) fn show_boss(
        &mut self,
        game: Game,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(title) = self.home_title(game) else {
            return;
        };
        self.show_page(title, window, cx);
        match self.home_enemy(title, key).map(|(_, id)| id) {
            Some(id) if self.inspector.enemies.selected.get(&title) != Some(&id) => {
                self.select_enemy(title, id, cx);
            }
            Some(_) => {}
            // Chosen once the list is there, by its model.
            None => {
                let model = key.split(':').next().unwrap_or(key);
                let model = model.strip_prefix('c').and_then(|chr| chr.parse().ok());
                if let Some(model) = model {
                    self.select_model(title, model, cx);
                }
            }
        }
    }

    /// The boss or enemy that was open last: its game, key and name.
    pub(in crate::app) fn last_enemy(&self) -> Option<(Game, String, String)> {
        let (title, id) = *self.inspector.enemies.recent.first()?;
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return None;
        };
        let enemy = catalog.encounter(id)?;
        Some((game_of(title)?, enemy.key(), enemy.name()))
    }
}
