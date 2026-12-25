//! What the Boss stats page needs to know about a boss from the game's files.
use super::attacks::act_keys;
use super::state::KEPT;
use super::*;
use std::collections::HashSet;
use veyveytool_core::fights::attacks::Form;
use veyveytool_fights::attacks::{Moves, Window as Stretch};
use veyveytool_inspector::Enemy;

/// The boss of the page.
#[derive(Clone, Copy)]
pub(in crate::app) struct Wanted<'a> {
    pub game: Game,
    pub name: &'a str,
    /// Whether the NPC parameters were seen in a fight. Those of bosses that
    /// weren't fought come from a table that has some of another boss.
    pub seen: bool,
}

fn enemy<'a>(catalog: &'a Catalog, wanted: Wanted, param: u32) -> Option<&'a Enemy> {
    let has_param = |enemy: &&Enemy| enemy.npc_param == i32::try_from(param).ok();
    let has_name = |enemy: &&Enemy| enemy.names.iter().any(|name| name == wanted.name);
    let find = |fits: &dyn Fn(&&Enemy) -> bool| catalog.enemies.iter().find(fits);
    find(&|enemy| has_param(enemy) && has_name(enemy))
        .or_else(|| {
            let by_name = || find(&|enemy| enemy.boss && has_name(enemy));
            (!wanted.seen).then(by_name).flatten()
        })
        .or_else(|| find(&has_param))
}

// Both count in the same steps, so what one worked out fits the other.
const _: () = assert!(veyveytool_inspector::REACH_RATE == veyveytool_fights::attacks::REACH_RATE);

fn form(catalog: &Catalog, data: &EnemyData) -> Form {
    let moves = catalog.hit_windows(data).map(|animations| {
        Moves::new(animations.into_iter().filter_map(|(id, windows)| {
            let windows = windows.into_iter().map(|window| Stretch {
                from: window.from,
                until: window.until,
                attacks: window
                    .attacks
                    .iter()
                    .filter_map(|attack| u32::try_from(*attack).ok())
                    .collect(),
                reach: window.reach,
            });
            Some((i32::try_from(id).ok()?, windows.collect()))
        }))
        .with_ends(
            data.next_acts()
                .filter_map(|(id, from)| Some((i32::try_from(id).ok()?, from))),
        )
    });
    let mut acts = BTreeMap::new();
    for act in data.scripts.iter().flat_map(|script| &script.acts) {
        let mut met = HashSet::new();
        let attacks: Vec<i32> = act
            .attacks
            .iter()
            .filter_map(|attack| i32::try_from(attack.animation).ok())
            .filter(|animation| veyveytool_fights::uses::attack(*animation).is_some())
            .filter(|animation| met.insert(*animation))
            .collect();
        // The boss's own script comes before those it shares with others.
        if let Ok(number) = u8::try_from(act.number)
            && !attacks.is_empty()
        {
            acts.entry(number).or_insert(attacks);
        }
    }
    Form {
        name: Some(data.enemy.name()),
        moves,
        acts,
    }
}

impl Desktop {
    /// The forms of a boss with these NPC parameters, as far as the game's files
    /// have them. `None` while they are being read. There can be pictures of the
    /// `shown` one.
    pub(in crate::app) fn boss_forms(
        &mut self,
        wanted: Wanted,
        params: &[u32],
        shown: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Option<HashMap<u32, Arc<Form>>> {
        let Some(title) = title_of(wanted.game) else {
            return Some(HashMap::new());
        };
        #[cfg(feature = "viewer3d")]
        self.ensure_thumbnails(cx);
        self.ensure_catalog(title, cx);
        let catalog = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => catalog.clone(),
            Some(Load::Failed(_)) => return Some(HashMap::new()),
            Some(Load::Loading) | None => return None,
        };
        let id_of = |param| enemy(&catalog, wanted, param).map(|enemy| enemy.id);
        let mut forms = HashMap::new();
        let mut complete = true;
        let mut reading = HashSet::new();
        for &param in params {
            let Some(id) = id_of(param) else {
                continue;
            };
            match self.inspector.enemies.forms.get(&(title, id)) {
                Some(Load::Ready(form)) => {
                    forms.insert(param, form.clone());
                    continue;
                }
                Some(Load::Failed(_)) => continue,
                Some(Load::Loading) => {
                    complete = false;
                    continue;
                }
                None => {}
            }
            // More of them would push each other, or the enemy another pane shows,
            // out of those that are kept.
            if reading.len() == KEPT - 1 && !reading.contains(&id) {
                complete = false;
                continue;
            }
            reading.insert(id);
            self.ensure_enemy(title, id, cx);
            match self.inspector.enemies.data.get(&(title, id)) {
                Some(Load::Ready(data)) => {
                    let data = data.clone();
                    self.read_form(title, id, catalog.clone(), data, cx);
                    complete = false;
                }
                Some(Load::Failed(error)) => {
                    let failed = Load::Failed(error.clone());
                    self.inspector.enemies.forms.insert((title, id), failed);
                }
                Some(Load::Loading) | None => complete = false,
            }
        }
        if complete && let Some(id) = shown.and_then(id_of) {
            self.ensure_enemy(title, id, cx);
        }
        complete.then_some(forms)
    }

    fn read_form(
        &mut self,
        title: Title,
        id: u32,
        catalog: Arc<Catalog>,
        data: Arc<EnemyData>,
        cx: &mut Context<Self>,
    ) {
        self.inspector
            .enemies
            .forms
            .insert((title, id), Load::Loading);
        let generation = self.inspector.generation;
        cx.spawn(async move |this, cx| {
            let form = cx
                .background_executor()
                .spawn(async move { form(&catalog, &data) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.inspector.generation == generation {
                    let form = Load::Ready(Arc::new(form));
                    this.inspector.enemies.forms.insert((title, id), form);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn boss_enemy(&self, wanted: Wanted, param: u32) -> Option<(Title, &Enemy)> {
        let title = title_of(wanted.game)?;
        match self.inspector.enemies.catalogs.get(&title)? {
            Load::Ready(catalog) => Some((title, enemy(catalog, wanted, param)?)),
            _ => None,
        }
    }

    /// What was read of a form of the boss, while it is in memory.
    #[cfg(feature = "viewer3d")]
    fn boss_data(&self, wanted: Wanted, param: u32) -> Option<(Title, &Arc<EnemyData>)> {
        let (title, enemy) = self.boss_enemy(wanted, param)?;
        match self.inspector.enemies.data.get(&(title, enemy.id))? {
            Load::Ready(data) => Some((title, data)),
            _ => None,
        }
    }

    /// What names given to the acts of a form of the boss are kept under.
    pub(in crate::app) fn boss_act_keys(&self, wanted: Wanted, param: u32) -> Vec<String> {
        match self.boss_enemy(wanted, param) {
            Some((_, enemy)) => act_keys(wanted.game, enemy),
            None => self.inspector_act_keys(wanted.game, wanted.name),
        }
    }

    /// The boss some seconds into an animation, small enough for a row of a list.
    pub(in crate::app) fn boss_picture(
        &self,
        wanted: Wanted,
        param: u32,
        animation: Option<i32>,
        seconds: Option<f32>,
    ) -> Option<Stateful<Div>> {
        #[cfg(feature = "viewer3d")]
        {
            let (title, data) = self.boss_data(wanted, param)?;
            let animation = animation?;
            // Another phase often only has some animations of its own.
            let same = veyveytool_fights::uses::attack(animation);
            let animations: Vec<u64> = [Some(animation), same]
                .into_iter()
                .filter_map(|id| u64::try_from(id?).ok())
                .collect();
            Some(self.moment_preview(title, data, &animations, seconds))
        }
        #[cfg(not(feature = "viewer3d"))]
        {
            let _ = (wanted, param, animation, seconds);
            None
        }
    }
}
