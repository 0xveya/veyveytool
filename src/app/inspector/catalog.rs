#[cfg(feature = "viewer3d")]
mod gallery;
mod list;
mod picker;
use super::*;
pub(super) use picker::{Place, Search};

impl Desktop {
    pub(in crate::app) fn inspector_title(&self, context: FeatureContext) -> Option<Title> {
        let title = title_of(context.game)?;
        self.inspector
            .installations
            .config
            .active
            .get(title.short())
            .copied()
            .or(Some(title))
    }

    /// Whether the page is there to pick an enemy.
    pub(in crate::app) fn picks_enemy(&self, context: FeatureContext) -> bool {
        context.section == Section::Inspector
            && !self.panes.arranging
            && (self.inspector_title(context))
                .is_some_and(|title| !self.inspector.enemies.selected.contains_key(&title))
    }

    pub(in crate::app) fn ensure_catalog(&mut self, title: Title, cx: &mut Context<Self>) {
        if self.inspector.enemies.catalogs.contains_key(&title) {
            return;
        }
        self.ensure_installations(cx);
        if !self.inspector.installations.ready {
            return;
        }
        let Some(install) = self.chosen_installation(title) else {
            let diagnostics = self.inspector.installations.found.diagnostics.join("\n");
            self.inspector.enemies.catalogs.insert(
                title,
                Load::Failed(format!(
                    "Choose the {} folder in Settings → Games.{}{}",
                    title.label(),
                    if diagnostics.is_empty() { "" } else { "\n" },
                    diagnostics
                )),
            );
            return;
        };
        self.inspector.enemies.catalogs.insert(title, Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_inspector::validate(title, &install.root)?;
                    Catalog::open_as(title, &install.root)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                match result {
                    Ok(catalog) => {
                        let catalog = Arc::new(catalog);
                        let shared = catalog.clone();
                        cx.background_spawn(async move { shared.warm_up() })
                            .detach();
                        if let Some(pending) = this.inspector.enemies.pending.take() {
                            // `c5320@3003`: the enemy, then an animation to play.
                            let (query, animation) = match pending.split_once('@') {
                                Some((q, a)) => (q.to_owned(), a.parse::<u64>().ok()),
                                None => (pending, None),
                            };
                            match catalog.find(&query) {
                                Some(enemy) => {
                                    let chr = enemy.id;
                                    this.inspector
                                        .enemies
                                        .catalogs
                                        .insert(title, Load::Ready(catalog));
                                    // The one the boss was opened for.
                                    let note = this.inspector.notes.open;
                                    this.select_enemy(title, chr, cx);
                                    this.inspector.notes.open = note;
                                    if let Some(id) = animation {
                                        this.inspector.encounters[title].playback.start(id);
                                    }
                                    cx.notify();
                                    return;
                                }
                                None => {
                                    this.feedback.status = format!("No enemy matches {query:?}")
                                }
                            }
                        }
                        this.inspector
                            .enemies
                            .catalogs
                            .insert(title, Load::Ready(catalog));
                    }
                    Err(error) => {
                        this.inspector
                            .enemies
                            .catalogs
                            .insert(title, Load::Failed(format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn encounter_for_battle(&self, title: Title, battle: u32) -> Option<u32> {
        if let Some(data) = self.current(title)
            && data.enemy.battle_ids.contains(&battle)
        {
            return Some(data.enemy.id);
        }
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return None;
        };
        catalog
            .enemies
            .iter()
            .find(|enemy| enemy.battle_ids.contains(&battle))
            .map(|enemy| enemy.id)
    }

    pub(super) fn select_model(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        let id = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.enemy(chr).map(|enemy| enemy.id),
            // Chosen once the list is there.
            _ => {
                self.inspector.enemies.pending = Some(format!("c{chr:04}"));
                None
            }
        };
        if let Some(id) = id {
            self.select_enemy(title, id, cx);
        }
    }

    pub(super) fn select_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        #[cfg(feature = "viewer3d")]
        {
            self.inspector.view3d.clear_export();
        }
        self.inspector.enemies.open = None;
        self.inspector.enemies.selected.insert(title, chr);
        self.inspector.clear_encounter(title);
        self.inspector.encounters[title].ai.script = 0;
        self.inspector.encounters[title].ai.function = None;
        self.inspector.encounters[title].tree.focus = None;
        self.inspector.encounters[title].tree.combo.clear();
        self.inspector.encounters[title].player.boss_hp = 1.;
        self.inspector.encounters[title].playback.playhead = 0.;
        self.inspector.notes.open = None;
        self.ensure_enemy(title, chr, cx);
    }

    pub(in crate::app) fn ensure_enemy(&mut self, title: Title, chr: u32, cx: &mut Context<Self>) {
        self.inspector.enemies.used((title, chr));
        if self.inspector.enemies.data.contains_key(&(title, chr)) {
            return;
        }
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            self.ensure_catalog(title, cx);
            return;
        };
        let catalog = catalog.clone();
        self.inspector
            .enemies
            .data
            .insert((title, chr), Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { catalog.load_encounter(chr) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation != generation {
                    return;
                }
                this.inspector.enemies.data.insert(
                    (title, chr),
                    match result {
                        Ok(data) => Load::Ready(Arc::new(data)),
                        Err(error) => Load::Failed(format!("{error:#}")),
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    /// Changes when the names of a boss' attacks may have.
    pub(in crate::app) fn known_attacks(&self) -> [usize; 2] {
        let titles = Title::ALL.into_iter();
        let loaded = titles.filter(|title| self.current(*title).is_some());
        // Some names come with the model.
        [loaded.count(), self.inspector.enemies.travels.len()]
    }

    pub(super) fn current(&self, title: Title) -> Option<Arc<EnemyData>> {
        let chr = self.inspector.enemies.selected.get(&title)?;
        match self.inspector.enemies.data.get(&(title, *chr))? {
            Load::Ready(data) => Some(data.clone()),
            _ => None,
        }
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn ensure_catalog_for(&mut self, title: Title, cx: &mut Context<Self>) {
        self.ensure_catalog(title, cx);
    }

    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn inspector_catalog_arc(&self, title: Title) -> Option<Arc<Catalog>> {
        match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => Some(catalog.clone()),
            _ => None,
        }
    }

    /// Why the game's files can't be read, once that is known.
    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn inspector_catalog_error(&self, title: Title) -> Option<String> {
        match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Failed(why)) => Some(why.clone()),
            _ => None,
        }
    }

    pub(super) fn ensure_pinned(&mut self, title: Title, cx: &mut Context<Self>) {
        if !self.inspector.enemies.pinned_loaded.insert(title) {
            return;
        }
        let game_id = title.short().to_owned();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    veyveytool_storage::global()
                        .and_then(|s| s.pinned_entities(&game_id))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.inspector
                    .enemies
                    .pinned
                    .entry(title)
                    .or_default()
                    .extend(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn placeholder(&self, title: Title) -> Option<AnyElement> {
        let chr = match self.inspector.enemies.selected.get(&title) {
            Some(chr) => *chr,
            None => {
                return Some(
                    column()
                        .p_4()
                        .child(muted("Pick a boss or enemy"))
                        .into_any_element(),
                );
            }
        };
        match self.inspector.enemies.data.get(&(title, chr)) {
            Some(Load::Ready(_)) => None,
            Some(Load::Failed(error)) => Some(
                column()
                    .p_4()
                    .child(muted(error.clone()))
                    .into_any_element(),
            ),
            _ => Some(
                column()
                    .p_4()
                    .child(muted("Loading encounter…"))
                    .into_any_element(),
            ),
        }
    }
}
