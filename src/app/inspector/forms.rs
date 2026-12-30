//! What the Boss stats page needs to know about a boss from the game's files.
use super::attacks::act_keys;
use super::state::{Counted, KEPT};
use super::*;
use fights::Shows;
use std::collections::HashSet;
use veyveytool_core::fights::{
    attacks::Form,
    book::{BossAct, Met},
};
use veyveytool_fights::attacks::{Chase, Moves, Window as Stretch};
#[cfg(feature = "viewer3d")]
use veyveytool_inspector::model;
use veyveytool_inspector::{Chase as Turning, Enemy};
#[cfg(feature = "viewer3d")]
use veyveytool_thumbnails::Moment;

/// The boss of the page.
#[derive(Clone, Copy)]
pub(in crate::app) struct Wanted<'a> {
    pub game: Game,
    pub name: &'a str,
    /// Whether the NPC parameters were seen in a fight. Those of bosses that
    /// weren't fought come from a table that has some of another boss.
    pub seen: bool,
}

/// An attack of a boss, ready to be played.
#[cfg(feature = "viewer3d")]
#[derive(Clone)]
pub(in crate::app) struct Motion {
    pub catalog: Arc<Catalog>,
    pub data: Arc<EnemyData>,
    pub model: Arc<model::Model>,
    /// The animation, and the one whose motion it plays.
    pub id: u64,
    pub motion: u64,
    pub animation: Arc<model::Animation>,
    /// Where the body is when it begins.
    pub rest: model::Vec3,
}

pub(super) fn enemy<'a>(catalog: &'a Catalog, wanted: Wanted, param: u32) -> Option<&'a Enemy> {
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
                is_melee: window.is_melee,
            });
            Some((i32::try_from(id).ok()?, windows.collect()))
        }))
        .with_chases(catalog.chases(data).into_iter().filter_map(|(id, chase)| {
            let Turning { turns, lunges } = chase;
            Some((i32::try_from(id).ok()?, Chase { turns, lunges }))
        }))
    });
    let mut acts = BTreeMap::new();
    for act in data.scripts.iter().flat_map(|script| &script.acts) {
        let mut met = HashSet::new();
        let attacks: Vec<i32> = act
            .attacks
            .iter()
            .filter_map(|attack| i32::try_from(attack.animation).ok())
            .filter(|animation| {
                let is_link = moves
                    .as_ref()
                    .is_some_and(|one: &Moves| one.is_link(*animation));
                veyveytool_fights::uses::attack(*animation).is_some() && !is_link
            })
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

    /// The names given to single attacks of a form of the boss.
    pub(in crate::app) fn boss_attack_names(
        &self,
        wanted: Wanted,
        param: u32,
    ) -> HashMap<i32, String> {
        let Some((title, data)) = self.boss_data(wanted, param) else {
            return HashMap::new();
        };
        let scripts = (0..data.scripts.len()).rev();
        let scripts = scripts.map(|place| labels::scope(title, data, place, None).script);
        let mut names = HashMap::new();
        for script in scripts {
            let given = self.inspector.labels.book.entries.iter().filter(|entry| {
                entry.key.kind == veyveytool_labels::Kind::Attack
                    && entry.key.game == title.short()
                    && entry.key.script == script
            });
            // The first script counts when they differ.
            names.extend(
                given.filter_map(|entry| Some((entry.key.raw.parse().ok()?, entry.name.clone()))),
            );
        }
        names
    }

    /// What names one of its attacks, in the row with this name.
    pub(in crate::app) fn name_boss_attack(
        &self,
        wanted: Wanted,
        param: u32,
        attack: i32,
        row: String,
    ) -> Option<InspectorAction> {
        let (title, data) = self.boss_data(wanted, param)?;
        let keys = self.attack_keys(title, data, u32::try_from(attack).ok()?);
        let rename = labels::Edit::RenameIn(keys, row);
        Some(InspectorAction::Label(rename))
    }

    /// What shows an act of a form of the boss with these attacks.
    pub(in crate::app) fn boss_link(
        &self,
        wanted: Wanted,
        param: u32,
        act: u8,
        attacks: &[i32],
    ) -> Option<InspectorAction> {
        let (title, data) = self.boss_data(wanted, param)?;
        let attacks = attacks.iter().filter_map(|id| u64::try_from(*id).ok());
        let show = EncounterAction::Show(data.enemy.id, u32::from(act), attacks.collect());
        Some(show.of(title))
    }

    /// How often the acts of an enemy were met in recorded fights. Counts them again
    /// when there are new ones.
    pub(super) fn met_acts(
        &mut self,
        title: Title,
        data: &EnemyData,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Met>> {
        let param = u32::try_from(data.enemy.npc_param?).ok()?;
        let game = game_of(title).filter(|game| *game == Game::EldenRing)?;
        let id = data.enemy.id;
        let changes = self.fights_changes();
        let known = self.inspector.enemies.met.get(&(title, id));
        let met = known.and_then(|counted| counted.met.clone());
        if known.is_some_and(|counted| counted.changes == changes) {
            return met;
        }
        let counting = Counted {
            changes,
            met: met.clone(),
        };
        self.inspector.enemies.met.insert((title, id), counting);
        let count = self.count_acts(game, param, data.enemy.names.clone(), cx);
        cx.spawn(async move |this, cx| {
            let counted = count.await;
            let _ = this.update(cx, |this, cx| match counted {
                Ok(met) => {
                    let met = met.map(Arc::new);
                    let counted = Counted { changes, met };
                    this.inspector.enemies.met.insert((title, id), counted);
                    cx.notify();
                }
                Err(error) => this.set_status(format!("Count recorded acts: {error:#}"), true),
            });
        })
        .detach();
        met
    }

    /// How often an act of an enemy was met, and what shows it on the Boss stats
    /// page. `None` until that is counted.
    pub(super) fn act_stats(
        &self,
        title: Title,
        data: &EnemyData,
        act: u32,
    ) -> Option<(usize, Action)> {
        let counted = self.inspector.enemies.met.get(&(title, data.enemy.id))?;
        let met = counted.met.as_deref()?;
        let count = met.acts.get(&u8::try_from(act).ok()?);
        Some((
            count.copied().unwrap_or(0),
            Self::stats_link(met, data, Some(act)),
        ))
    }

    /// What shows an enemy, at one of its acts, on the Boss stats page.
    pub(super) fn stats_link(met: &Met, data: &EnemyData, act: Option<u32>) -> Action {
        let act = act.and_then(|act| {
            Some(BossAct {
                param: u32::try_from(data.enemy.npc_param?).ok()?,
                act: u8::try_from(act).ok()?,
            })
        });
        Action::Fights(fights::Edit::ShowBoss(met.boss.clone(), act))
    }

    /// What it takes to play an attack of a form of the boss. `None` when the game's files
    /// don't have it.
    #[cfg(feature = "viewer3d")]
    pub(in crate::app) fn boss_motion(
        &mut self,
        wanted: Wanted,
        param: u32,
        attack: i32,
        cx: &mut Context<Self>,
    ) -> Option<Load<Motion>> {
        let (title, data) = self.boss_data(wanted, param)?;
        let data = data.clone();
        let id = u64::try_from(attack).ok()?;
        self.ensure_viewer_settings(cx);
        if !self.inspector.view3d.has_settings() {
            return Some(Load::Loading);
        }
        let chr = data.enemy.chr;
        self.ensure_model(title, chr, cx);
        let model = match self.inspector.view3d.model(title, chr)? {
            Load::Ready(model) => model.clone(),
            Load::Failed(error) => return Some(Load::Failed(error.clone())),
            Load::Loading => return Some(Load::Loading),
        };
        let motion = data.motion(id);
        if !model.has_animation(motion) {
            return None;
        }
        self.animation_3d(title, chr, &model, motion, cx);
        let Some(Load::Ready(catalog)) = self.inspector.enemies.catalogs.get(&title) else {
            return None;
        };
        let (animation, rest) = match self.inspector.view3d.animation(title, chr, motion)? {
            Load::Ready(ready) => ready,
            Load::Failed(error) => return Some(Load::Failed(error)),
            Load::Loading => return Some(Load::Loading),
        };
        Some(Load::Ready(Motion {
            catalog: catalog.clone(),
            data,
            model,
            id,
            motion,
            animation,
            rest,
        }))
    }

    /// The boss during an attack, small enough for a row of a list.
    pub(in crate::app) fn boss_picture(
        &self,
        wanted: Wanted,
        param: u32,
        animation: Option<i32>,
        shows: Shows,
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
            Some(match shows {
                Shows::WindUp => self.attack_preview(title, data, &animations, Moment::WindUp),
                Shows::Swing => self.attack_preview(title, data, &animations, Moment::Swing),
            })
        }
        #[cfg(not(feature = "viewer3d"))]
        {
            let _ = (wanted, param, animation, shows);
            None
        }
    }
}
