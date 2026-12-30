//! Works out how close the attacks of a boss came to the player in recorded fights.
use super::{
    forms::{Wanted, enemy},
    *,
};
use anyhow::Context as _;
use std::collections::HashSet;
use veyveytool_core::fights::book::Entry;
use veyveytool_fights::{gaps::Passed, movement};
use veyveytool_inspector::simulation::{Boss, Fighters, Player};
use veyveytool_simulation::recorded;

/// The bodies of a boss and the player, read when the first fight needs them.
pub(in crate::app) struct Bodies {
    catalog: Arc<Catalog>,
    name: String,
    player: Option<Player>,
    /// By the NPC parameters. `None` for someone who isn't in the game's files.
    bosses: HashMap<u32, Option<Boss>>,
}

impl Bodies {
    /// Those of a boss with this name.
    pub(in crate::app) fn new(catalog: Arc<Catalog>, name: &str) -> Self {
        Self {
            catalog,
            name: name.to_owned(),
            player: None,
            bosses: HashMap::new(),
        }
    }

    /// A form of the boss with the player. `None` when it isn't in the game's files.
    pub(in crate::app) fn fighters(&mut self, param: u32) -> anyhow::Result<Option<Fighters<'_>>> {
        if self.player.is_none() {
            self.player = Some(self.catalog.simulated_player()?);
        }
        if let std::collections::hash_map::Entry::Vacant(new) = self.bosses.entry(param) {
            let wanted = Wanted {
                game: Game::EldenRing,
                name: &self.name,
                seen: true,
            };
            let boss = enemy(&self.catalog, wanted, param).map(|enemy| {
                let data = self.catalog.load_encounter(enemy.id)?;
                self.catalog.simulated_boss(&data)
            });
            new.insert(boss.transpose()?);
        }
        let boss = self.bosses[&param].as_ref();
        let both = boss.zip(self.player.as_ref());
        Ok(both.map(|(boss, player)| Fighters { boss, player }))
    }

    /// How close every swing in a fight came, by when it began. `file` has where everyone
    /// was.
    pub(in crate::app) fn measure(
        &mut self,
        entry: &Entry,
        file: &std::path::Path,
    ) -> anyhow::Result<Vec<Passed>> {
        let movement = std::fs::read(file).with_context(|| format!("Read {}", file.display()))?;
        let movement = movement::read(&movement)?;
        let mut passed = Vec::new();
        let bosses: HashSet<(u32, u32)> = entry.story.bosses().collect();
        for (thing, param) in bosses {
            if let Some(fighters) = self.fighters(param)? {
                passed.extend(recorded::passed(
                    &movement,
                    thing,
                    &fighters,
                    fighters.boss.at_rest(),
                    &entry.story.player,
                ));
            }
        }
        passed.sort_by_key(|one| (one.from, one.thing));
        Ok(passed)
    }
}

impl Desktop {
    /// What works out distances in fights against a boss with this name. `None` while the
    /// game's files are being read, or when they can't be.
    pub(in crate::app) fn boss_bodies(&self, name: &str) -> Option<Bodies> {
        match self.inspector.enemies.catalogs.get(&Title::EldenRing)? {
            Load::Ready(catalog) => Some(Bodies::new(catalog.clone(), name)),
            _ => None,
        }
    }
}
