//! The battle scripts of a boss, for telling what it could have done in recorded fights.
use super::{
    forms::{Wanted, enemy},
    *,
};
use std::collections::hash_map::Entry;
use veyveytool_core::fights::choices::Mind;
use veyveytool_fights::uses;
use veyveytool_inspector::Fight;

/// The scripts of the forms of a boss, each read when it is needed first.
pub(in crate::app) struct Minds {
    catalog: Arc<Catalog>,
    game: Game,
    name: String,
    /// By the NPC parameters. `None` for someone without a script that can be read.
    read: HashMap<u32, Option<Mind>>,
}

impl Minds {
    /// Reads those of these forms.
    pub(in crate::app) fn read(&mut self, params: &[u32]) -> anyhow::Result<()> {
        for &param in params {
            let Entry::Vacant(new) = self.read.entry(param) else {
                continue;
            };
            let wanted = Wanted {
                game: self.game,
                name: &self.name,
                seen: true,
            };
            let mind = enemy(&self.catalog, wanted, param).map(|enemy| {
                let data = self.catalog.load_encounter(enemy.id)?;
                let scripts = data.scripts.iter();
                let mut scripts = scripts.map(|script| Fight::new(&script.functions));
                let harmless = self.catalog.can_hit(&data).into_iter().flatten();
                let harmless = harmless.filter(|(_, can_hit)| !can_hit);
                let harmless = harmless.filter_map(|(id, _)| i32::try_from(id).ok());
                let links = harmless.filter(|id| uses::can_be_link(*id));
                anyhow::Ok(scripts.find(Fight::has_activate).map(|script| Mind {
                    script,
                    radius: data.radius,
                    effects: data.effects.iter().copied().collect(),
                    links: links.collect(),
                }))
            });
            new.insert(mind.transpose()?.flatten());
        }
        Ok(())
    }

    pub(in crate::app) fn of(&self, param: u32) -> Option<&Mind> {
        self.read.get(&param)?.as_ref()
    }
}

impl Desktop {
    /// What reads the scripts of a boss. `None` while the game's files are being read, or
    /// when they can't be.
    pub(in crate::app) fn boss_minds(&self, wanted: Wanted) -> Option<Minds> {
        match self
            .inspector
            .enemies
            .catalogs
            .get(&title_of(wanted.game)?)?
        {
            Load::Ready(catalog) => Some(Minds {
                catalog: catalog.clone(),
                game: wanted.game,
                name: wanted.name.to_owned(),
                read: HashMap::new(),
            }),
            _ => None,
        }
    }
}
