//! The enemy list of one game and per-enemy AI/animation loading.
use crate::{Source, Title, source, state_ai};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use veyveytool_esd::Esd;
use veyveytool_luadec::{Attack, FunctionView, lua};
use veyveytool_statecode::Code;
use veyveytool_tae::Tae;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Enemy {
    /// Catalog-local encounter identity. Never used as a model/cache key.
    pub id: u32,
    pub npc_param: Option<i32>,
    pub think_param: Option<i32>,
    pub behavior_variation: Option<i32>,
    /// Model id, e.g. 2240 for `c2240`.
    pub chr: u32,
    pub names: Vec<String>,
    /// Readable model name from the community tables, shown when the game
    /// has no name text for this enemy. Not part of [`Enemy::key`].
    #[serde(skip)]
    pub alias: Option<String>,
    pub boss: bool,
    /// Battle scripts bound by the encounter's think parameters.
    pub battle_ids: Vec<u32>,
}

impl Enemy {
    /// Portable identity for notes and authored act names, independent of list order.
    pub fn key(&self) -> String {
        match (self.npc_param, self.think_param) {
            (Some(npc), Some(think)) => format!(
                "{}:npc{npc}:think{think}:{}",
                self.model(),
                self.names.join("|")
            ),
            _ => format!("{}:{}", self.model(), self.names.join("|")),
        }
    }

    pub fn name(&self) -> String {
        self.alias
            .as_ref()
            .or(self.names.first())
            .cloned()
            .unwrap_or_else(|| self.model())
    }

    pub fn model(&self) -> String {
        format!("c{:04}", self.chr)
    }
    pub fn label(&self) -> String {
        match self.alias.as_ref().or(self.names.first()) {
            Some(name) => format!("{name} ({})", self.model()),
            None => self.model(),
        }
    }
}

/// An `ActNN` function of a battle script.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Act {
    pub number: u32,
    /// Index into [`Script::functions`].
    pub function: usize,
    pub attacks: Vec<Attack>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Script {
    pub battle_id: u32,
    /// Game path of the binder and the script's name inside it.
    pub binder: String,
    pub file: String,
    /// Whether it only says which mode of the fight is on.
    pub logic: bool,
    /// Who runs on it, if it is another one with the same animations.
    pub variant: Option<&'static str>,
    pub functions: Vec<FunctionView>,
    /// The same functions as they were written, unless they are states.
    #[serde(skip)]
    pub lua: Option<Arc<lua::Script>>,
    pub acts: Vec<Act>,
    /// Dark Souls II's AI as the state machine it is.
    #[serde(skip)]
    pub states: Option<Arc<Esd>>,
    /// Its states as code.
    #[serde(skip)]
    pub code: Option<Arc<Code>>,
    pub error: Option<String>,
}

impl Script {
    /// The act table setup (`..._Activate`), where act odds are chosen.
    pub fn activate(&self) -> Option<usize> {
        self.functions
            .iter()
            .position(|f| f.name.ends_with("_Activate") || f.name.ends_with(".Activate"))
    }

    /// The code of one function, or of the whole script without one.
    pub fn text(&self, function: Option<usize>) -> lua::Text {
        if let Some(lua) = &self.lua {
            return function.map_or_else(|| lua.whole(), |index| lua.text(index));
        }
        let Some(code) = &self.code else {
            return lua::Text::default();
        };
        function.map_or_else(|| code.whole(), |index| code.text(index))
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct EnemyData {
    pub enemy: Enemy,
    pub scripts: Vec<Script>,
    /// Which of the `scripts` a `GOAL_*` constant goes on in.
    #[serde(skip)]
    pub goal_scripts: BTreeMap<String, usize>,
    pub tae: Option<Tae>,
    /// Game path the animations came from.
    pub animations_from: Option<String>,
    /// The parts of the model this enemy shows, where they aren't the ones
    /// the model shows by itself: Morgott is Margit without the cloak.
    pub parts: Option<Vec<u8>>,
    /// Special effects it starts with.
    pub effects: Vec<i64>,
    /// How far its body reaches around its middle.
    pub radius: Option<f32>,
    /// How each attack hits.
    #[serde(skip)]
    pub blows: crate::blows::Blows,
    pub notes: Vec<String>,
}

impl EnemyData {
    /// In front of you at full health, as the fight starts.
    pub fn at_the_start(&self) -> crate::Situation {
        crate::Situation {
            effects: self.effects.iter().copied().collect(),
            radius: self.radius,
            ..Default::default()
        }
    }

    /// The motion file an animation plays, which is often another's.
    pub fn motion(&self, animation: u64) -> u64 {
        (self.tae.iter().flat_map(|tae| &tae.animations))
            .find(|a| a.id == animation)
            .map_or(animation, |a| a.motion)
    }

    /// Every attack the AI can queue, with the acts that use it.
    pub fn attacks(&self) -> BTreeMap<u32, Vec<(u32, u32)>> {
        let mut out: BTreeMap<u32, Vec<(u32, u32)>> = BTreeMap::new();
        for script in &self.scripts {
            for act in &script.acts {
                for attack in &act.attacks {
                    let users = out.entry(attack.animation).or_default();
                    if !users.contains(&(script.battle_id, act.number)) {
                        users.push((script.battle_id, act.number));
                    }
                }
            }
            // Scripts that queue attacks inline in their battle Activate
            // (Dark Souls' Sif) have no act functions: count those attacks
            // under act 0.
            if script.acts.iter().all(|a| a.attacks.is_empty()) {
                for f in &script.functions {
                    if !f.name.ends_with("Activate") {
                        continue;
                    }
                    for attack in &f.attacks {
                        let users = out.entry(attack.animation).or_default();
                        if !users.contains(&(script.battle_id, 0)) {
                            users.push((script.battle_id, 0));
                        }
                    }
                }
            }
        }
        out
    }
}

/// `Nata224000_Act01` / `Goal.Act01` -> 1.
pub fn act_number(function: &str) -> Option<u32> {
    let at = function.rfind("Act")?;
    if at > 0 && !matches!(function.as_bytes()[at - 1], b'_' | b'.') {
        return None;
    }
    function[at + 3..].parse().ok()
}

pub struct Catalog {
    pub title: Title,
    pub dir: PathBuf,
    source: Box<dyn Source>,
    pub enemies: Vec<Enemy>,
    /// Who is in the same boss fight: see [`Catalog::same_fight`].
    fights: BTreeMap<u32, BTreeSet<u32>>,
    pub diagnostics: Vec<String>,
    /// battle id -> (binder path, file name)
    scripts: BTreeMap<u32, (String, String)>,
    /// `GOAL_*` constant -> the file that registers it (sub-goals).
    goals: BTreeMap<String, (String, String)>,
    esd_models: BTreeSet<u32>,
    /// The state machines of each model of Dark Souls II.
    state_ai: state_ai::Models,
    /// Attack/behavior params, read once when a model first needs them.
    pub(crate) params: std::sync::OnceLock<
        std::result::Result<std::sync::Arc<veyveytool_params::GameParams>, String>,
    >,
    /// Elden Ring material definition -> albedo texture (from MATBINs).
    #[cfg(feature = "viewer3d")]
    pub(crate) matbins: std::sync::OnceLock<std::collections::HashMap<String, String>>,
    /// Elden Ring's effects that many enemies use.
    #[cfg(feature = "viewer3d")]
    pub(crate) common_effects: std::sync::OnceLock<crate::common_effects::CommonEffects>,
    /// MSB maps in the installation, listed once (the archive listing is slow).
    #[cfg(feature = "viewer3d")]
    pub(crate) maps: std::sync::OnceLock<std::sync::Arc<[crate::map3d::MapInfo]>>,
}

#[cfg(feature = "sqlite-cache")]
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedCatalog {
    version: u32,
    enemies: Vec<Enemy>,
    fights: BTreeMap<u32, BTreeSet<u32>>,
    diagnostics: Vec<String>,
    scripts: BTreeMap<u32, (String, String)>,
    goals: BTreeMap<String, (String, String)>,
    esd_models: BTreeSet<u32>,
    state_ai: state_ai::Models,
}

#[cfg(any(feature = "sqlite-cache", feature = "viewer3d"))]
const CATALOG_CACHE_VERSION: u32 = 3;

/// What a cache of the game in `dir` is valid for, and that folder.
#[cfg(any(feature = "sqlite-cache", feature = "viewer3d"))]
pub(crate) fn cache_key(title: Title, dir: &Path) -> Option<(String, String)> {
    if std::env::var_os("VEYVEYTOOL_NO_CATALOG_CACHE").is_some() {
        return None;
    }
    let canon = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let source = canon.to_string_lossy().into_owned();
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    mix(&mut h, &CATALOG_CACHE_VERSION.to_le_bytes());
    mix(&mut h, format!("{title:?}").as_bytes());
    mix(&mut h, source.as_bytes());

    // Fingerprint key game files/dirs (archives, regulation, loose mapstudio/script/param dirs).
    let probes = [
        "Data0.bhd",
        "Data1.bhd",
        "Data2.bhd",
        "Data3.bhd",
        "DLC.bhd",
        "DLC1.bhd",
        "DLC2.bhd",
        "GameDataEbl.bhd",
        "LqChrEbl.bhd",
        "regulation.bin",
        "Data0.bdt",
        "map/MapStudio",
        "script",
        "param/GameParam",
    ];
    for rel in probes {
        let p = canon.join(rel);
        if let Ok(meta) = std::fs::metadata(&p) {
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .unwrap_or_default();
            mix(&mut h, rel.as_bytes());
            mix(&mut h, &meta.len().to_le_bytes());
            mix(&mut h, &modified.as_secs().to_le_bytes());
        }
    }
    Some((format!("{h:016x}"), source))
}

impl Catalog {
    pub fn open(dir: &Path) -> Result<Self> {
        let title = Title::detect(dir)
            .with_context(|| format!("{} is not a supported game folder", dir.display()))?;
        Self::open_as(title, dir)
    }

    pub fn open_as(title: Title, dir: &Path) -> Result<Self> {
        let source = source::open(title, dir)?;
        #[cfg(feature = "sqlite-cache")]
        let cache_info = cache_key(title, dir);
        #[cfg(feature = "sqlite-cache")]
        if let Some((ref key, _)) = cache_info
            && let Ok(session) = veyveytool_storage::session()
            && let Ok(Some(bytes)) = session.cache_get("catalog", key)
            && let Ok(cached) = serde_json::from_slice::<CachedCatalog>(&bytes)
            && cached.version == CATALOG_CACHE_VERSION
        {
            let mut enemies = cached.enemies;
            fill_aliases(title, &mut enemies);
            return Ok(Self {
                title,
                dir: dir.to_path_buf(),
                source,
                enemies,
                fights: cached.fights,
                diagnostics: cached.diagnostics,
                scripts: cached.scripts,
                goals: cached.goals,
                esd_models: cached.esd_models,
                state_ai: cached.state_ai,
                params: Default::default(),
                #[cfg(feature = "viewer3d")]
                matbins: Default::default(),
                #[cfg(feature = "viewer3d")]
                common_effects: Default::default(),
                #[cfg(feature = "viewer3d")]
                maps: Default::default(),
            });
        }
        let params_cell: std::sync::OnceLock<
            std::result::Result<std::sync::Arc<veyveytool_params::GameParams>, String>,
        > = Default::default();
        // Run script indexing, MSB placements, ESD scanning, and regulation/GameParam loading in parallel!
        let (((scripts, goals), esd_models), ((placed, mut diagnostics), loaded_params)) =
            rayon::join(
                || {
                    rayon::join(
                        || index_scripts(&*source),
                        || {
                            source
                                .list("/ezstate/")
                                .iter()
                                .filter(|path| path.ends_with(".esd"))
                                .filter_map(|path| {
                                    path.rsplit('/')
                                        .next()?
                                        .strip_prefix("ai")?
                                        .get(..4)?
                                        .parse()
                                        .ok()
                                })
                                .collect()
                        },
                    )
                },
                || {
                    rayon::join(
                        || crate::encounters::maps(&*source, title),
                        || crate::params::load_params(title, dir, &*source),
                    )
                },
            );
        let _ = params_cell.set(loaded_params);
        let state_ai = match title {
            Title::DarkSouls2Scholar => state_ai::read(&*source),
            _ => Default::default(),
        };
        let mut catalog = Self {
            title,
            dir: dir.to_path_buf(),
            source,
            enemies: Vec::new(),
            fights: BTreeMap::new(),
            diagnostics: Vec::new(),
            scripts,
            goals,
            esd_models,
            state_ai,
            params: params_cell,
            #[cfg(feature = "viewer3d")]
            matbins: Default::default(),
            #[cfg(feature = "viewer3d")]
            common_effects: Default::default(),
            #[cfg(feature = "viewer3d")]
            maps: Default::default(),
        };
        let params = catalog.params();
        if params.is_none()
            && matches!(
                title,
                Title::DarkSoulsRemastered
                    | Title::DarkSoulsPtde
                    | Title::DarkSouls3
                    | Title::EldenRing
            )
        {
            diagnostics.push(format!(
                "NPC/AI bindings unavailable: {}",
                catalog.params_error().unwrap_or("parameters not available")
            ));
        }
        let roster = encounters(
            title,
            &*catalog.source,
            &catalog.scripts,
            params.as_deref(),
            &placed,
        );
        catalog.enemies = roster.enemies;
        catalog.fights = roster.fights;
        catalog.diagnostics = diagnostics;
        fill_aliases(title, &mut catalog.enemies);
        #[cfg(feature = "sqlite-cache")]
        if let Some((ref key, ref src)) = cache_info
            && let Ok(session) = veyveytool_storage::session()
        {
            let payload = CachedCatalog {
                version: CATALOG_CACHE_VERSION,
                enemies: catalog.enemies.clone(),
                fights: catalog.fights.clone(),
                diagnostics: catalog.diagnostics.clone(),
                scripts: catalog.scripts.clone(),
                goals: catalog.goals.clone(),
                esd_models: catalog.esd_models.clone(),
                state_ai: catalog.state_ai.clone(),
            };
            if let Ok(bytes) = serde_json::to_vec(&payload) {
                let _ = session.cache_put("catalog", key, src, &bytes);
            }
        }
        Ok(catalog)
    }

    pub fn source(&self) -> &dyn Source {
        &*self.source
    }

    pub fn enemy(&self, chr: u32) -> Option<&Enemy> {
        self.enemies.iter().find(|e| e.chr == chr)
    }

    pub fn encounter(&self, id: u32) -> Option<&Enemy> {
        self.enemies.iter().find(|enemy| enemy.id == id)
    }

    /// The others in its boss fight: at the same time, called by it, or in
    /// another phase.
    pub fn same_fight(&self, id: u32) -> Vec<&Enemy> {
        let others = self.fights.get(&id).into_iter().flatten();
        others.filter_map(|id| self.encounter(*id)).collect()
    }

    /// Whether this encounter has a readable AI source in the installation index.
    pub fn has_ai(&self, enemy: &Enemy) -> bool {
        if self.title == Title::DarkSouls2Scholar {
            let known = self.state_ai.get(&enemy.chr);
            known.is_some_and(|ai| !ai.battle.is_empty()) || self.esd_models.contains(&enemy.chr)
        } else {
            enemy
                .battle_ids
                .iter()
                .any(|id| self.scripts.contains_key(id))
        }
    }

    /// Search rows use the same name for ranking, display and selection.
    pub fn search(&self, query: &str) -> Vec<SearchMatch<'_>> {
        search(&self.enemies, query)
    }

    /// Find an encounter by model (`c2240`, `2240`) or ranked name.
    pub fn find(&self, query: &str) -> Option<&Enemy> {
        self.search(query).first().map(|hit| hit.enemy)
    }

    /// Load AI scripts and animations for one enemy.
    pub fn load(&self, chr: u32) -> Result<EnemyData> {
        let enemy = self
            .enemy(chr)
            .with_context(|| format!("c{chr:04} not found"))?;
        self.load_encounter(enemy.id)
    }

    pub fn load_encounter(&self, id: u32) -> Result<EnemyData> {
        let enemy = self
            .encounter(id)
            .cloned()
            .with_context(|| format!("encounter {id} not found"))?;
        let chr = enemy.chr;
        let mut notes = self.diagnostics.clone();
        // Threads of their own: what is only read once must not be waited for
        // in rayon's pool, which reads it.
        let (scripts, animations) = std::thread::scope(|threads| {
            threads.spawn(|| self.params());
            let animations = threads.spawn(|| self.animations_with_base(chr));
            let scripts = self.scripts_of(&enemy, &mut notes);
            let animations = animations
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            (scripts, animations)
        });
        let (scripts, goal_scripts) = scripts?;
        if enemy.battle_ids.is_empty() && scripts.is_empty() {
            notes.push("No battle script found for this encounter binding.".into());
        }
        let (tae, animations_from) = match animations {
            Ok(Some((mut tae, path))) => {
                let npc = enemy.npc_param.and_then(|npc| self.params()?.npc(npc));
                for offset in npc.iter().flat_map(|npc| npc.animation_offsets) {
                    if offset > 0 {
                        tae.shift(u64::from(offset));
                    }
                }
                (Some(tae), Some(path))
            }
            Ok(None) => {
                notes.push("No attacks found in its files.".into());
                (None, None)
            }
            Err(error) => {
                notes.push(format!("Animations: {error:#}"));
                (None, None)
            }
        };
        let effects = (self.params().zip(enemy.npc_param))
            .map(|(params, npc)| params.starting_effects(npc))
            .unwrap_or_default();
        let radius =
            (self.params().zip(enemy.npc_param)).and_then(|(params, npc)| params.hit_radius(npc));
        let parts = self.own_parts(&enemy);
        let mut data = EnemyData {
            enemy,
            blows: Default::default(),
            parts,
            effects,
            radius,
            scripts,
            goal_scripts,
            tae,
            animations_from,
            notes,
        };
        data.use_own_set();
        if self.title == Title::DarkSouls2Scholar {
            data.blows = data
                .tae
                .as_ref()
                .map(crate::blows::read_plain)
                .unwrap_or_default();
        } else if let Some((params, tae)) = self.params().zip(data.tae.as_ref()) {
            let own = data.enemy.behavior_variation;
            let variation = own.unwrap_or_else(|| params.behavior_variation(chr));
            data.blows = crate::blows::read(tae, &params, variation);
        }
        Ok(data)
    }

    /// The parts of its model an enemy shows, if not the usual ones.
    pub fn own_parts(&self, enemy: &Enemy) -> Option<Vec<u8>> {
        let params = self.params()?;
        let own = params.draw_mask_of(enemy.npc_param?)?;
        let usual = params.draw_mask(enemy.chr);
        (!own.is_empty() && Some(&own) != usual.as_ref()).then_some(own)
    }

    /// The AI scripts of an encounter with the ones they use, and which of them
    /// a `GOAL_*` constant goes on in.
    fn scripts_of(
        &self,
        enemy: &Enemy,
        notes: &mut Vec<String>,
    ) -> Result<(Vec<Script>, BTreeMap<String, usize>)> {
        let mut scripts = Vec::with_capacity(enemy.battle_ids.len());
        let mut binders: BTreeMap<String, Vec<veyveytool_formats::bnd::BinderFile>> =
            BTreeMap::new();
        for battle_id in &enemy.battle_ids {
            let Some((binder, file)) = self.scripts.get(battle_id).cloned() else {
                notes.push(format!(
                    "AI script {battle_id} is not present in this installation."
                ));
                continue;
            };
            if !binders.contains_key(&binder) {
                let files = self
                    .source
                    .read(&binder)
                    .and_then(|b| veyveytool_formats::bnd::read(&b))
                    .with_context(|| format!("read {binder}"))?;
                binders.insert(binder.clone(), files);
            }
            let data = binders[&binder]
                .iter()
                .find(|f| f.file_name() == file)
                .map(|f| f.data.clone())
                .unwrap_or_default();
            scripts.push(decompile(*battle_id, binder, file, &data));
        }
        // Follow sub-goals registered in other files (DS3/ER split battle
        // logic into name-based scripts such as Gunda_battle.lua).
        let mut goal_scripts = BTreeMap::new();
        let mut index = 0;
        while index < scripts.len() && scripts.len() < 12 {
            let battle_id = scripts[index].battle_id;
            let referenced = goal_refs(&scripts[index]);
            index += 1;
            for goal in referenced {
                let Some((binder, file)) = self.goals.get(&goal).cloned() else {
                    continue;
                };
                let mut known = scripts.iter();
                if let Some(at) = known.position(|s| s.binder == binder && s.file == file) {
                    if at + 1 != index {
                        goal_scripts.insert(goal, at);
                    }
                    continue;
                }
                if !binders.contains_key(&binder) {
                    let Ok(files) = self
                        .source
                        .read(&binder)
                        .and_then(|b| veyveytool_formats::bnd::read(&b))
                    else {
                        continue;
                    };
                    binders.insert(binder.clone(), files);
                }
                let Some(data) = binders[&binder]
                    .iter()
                    .find(|f| f.file_name() == file)
                    .map(|f| f.data.clone())
                else {
                    continue;
                };
                goal_scripts.insert(goal, scripts.len());
                scripts.push(decompile(battle_id, binder, file, &data));
            }
        }
        if self.title == Title::DarkSouls2Scholar {
            scripts.extend(self.state_scripts(enemy.chr));
        }
        Ok((scripts, goal_scripts))
    }

    /// The state machines of a Dark Souls II model, `/ezstate/ai333000.esd`:
    /// those it runs on, or all with its number if the game doesn't say.
    fn state_scripts(&self, chr: u32) -> Vec<Script> {
        let ai = self.state_ai.get(&chr).cloned().unwrap_or_default();
        let mut ids: Vec<(u32, bool)> = (ai.battle.iter().map(|id| (*id, false)))
            .chain(ai.logic.iter().map(|id| (*id, true)))
            .collect();
        if ids.is_empty() {
            let paths = self.source.list(&format!("/ezstate/ai{chr:04}"));
            let ids_of = paths.iter().filter_map(|path| {
                let id = path.strip_prefix("/ezstate/ai")?.strip_suffix(".esd")?;
                Some((id.parse().ok()?, false))
            });
            ids.extend(ids_of);
        }
        let mut scripts = Vec::with_capacity(ids.len());
        for (id, logic) in ids {
            let file = format!("ai{id:06}.esd");
            let path = format!("/ezstate/{file}");
            // One is named though it was never made.
            let Ok(data) = self.source.read(&path) else {
                continue;
            };
            let variant = ai.variants.get(&id);
            let variant = variant.and_then(|model| self.title.character_name(*model));
            let mut script = Script {
                battle_id: id,
                binder: path,
                file,
                logic,
                variant: variant.filter(|name| self.title.character_name(chr) != Some(*name)),
                functions: Vec::new(),
                lua: None,
                acts: Vec::new(),
                states: None,
                code: None,
                error: None,
            };
            match veyveytool_esd::parse(&data) {
                Ok(esd) => {
                    let code = Code::new(&esd);
                    script.functions = veyveytool_esd::functions(&esd, &|_| false);
                    for (view, function) in script.functions.iter_mut().zip(&code.functions) {
                        view.params.clone_from(&function.params);
                    }
                    script.states = Some(Arc::new(esd));
                    script.code = Some(Arc::new(code));
                }
                Err(e) => script.error = Some(format!("{e:#}")),
            }
            scripts.push(script);
        }
        scripts
    }

    /// A model's animations, with its base model's for what a variant lacks,
    /// which can be all of them.
    fn animations_with_base(&self, chr: u32) -> Result<Option<(Tae, String)>> {
        let own = self.animations(chr)?;
        // Dark Souls II's variants have files of their own.
        let base = (self.title != Title::DarkSouls2Scholar)
            .then(|| base_model(chr))
            .flatten()
            .and_then(|base| self.animations(base).ok()?);
        Ok(match (own, base) {
            (Some((mut own, path)), Some((base, _))) => {
                own.fill_from(base);
                Some((own, path))
            }
            (own, base) => own.or(base),
        })
    }

    fn animations(&self, chr: u32) -> Result<Option<(Tae, String)>> {
        let model = format!("c{chr:04}");
        if self.title == Title::DarkSouls2Scholar {
            // SotFS keeps TAEs loose in the archive: /timeact/chr/c500000_pl.tae
            for path in self.source.list("/timeact/chr/") {
                let name = path.rsplit('/').next().unwrap_or("");
                if name.starts_with(&format!("c{chr:04}00"))
                    && name.ends_with(".tae")
                    && !name.contains("_s")
                {
                    let data = self.source.read(&path)?;
                    let mut tae = veyveytool_tae::parse(&data)?;
                    tae.flavor = veyveytool_tae::Flavor::Ds2;
                    return Ok(Some((tae, path)));
                }
            }
            return Ok(None);
        }
        let path = format!("/chr/{model}.anibnd.dcx");
        if !self.source.exists(&path) {
            return Ok(None);
        }
        let raw = self.source.read(&path)?;
        let best = veyveytool_formats::bnd::with_entries(&raw, |entries| {
            let mut best: Option<Tae> = None;
            for entry in entries {
                if !entry.ends_with_ascii_ci(b".tae") {
                    continue;
                }
                let data = entry.data_cow()?;
                let tae = veyveytool_tae::parse(&data)
                    .with_context(|| format!("parse {}", entry.name()))?;
                if best
                    .as_ref()
                    .is_none_or(|b| tae.animations.len() > b.animations.len())
                {
                    best = Some(tae);
                }
            }
            Ok(best)
        })?;
        Ok(best.map(|t| (t, path)))
    }
}

fn decompile(battle_id: u32, binder: String, file: String, data: &[u8]) -> Script {
    match veyveytool_luadec::decompile_chunk(data) {
        Ok(functions) => {
            let acts = functions
                .iter()
                .enumerate()
                .filter_map(|(index, f)| {
                    Some(Act {
                        number: act_number(&f.name)?,
                        function: index,
                        attacks: f.attacks.clone(),
                    })
                })
                .collect();
            Script {
                battle_id,
                binder,
                file,
                logic: false,
                variant: None,
                functions,
                lua: lua::read(data).ok().map(Arc::new),
                acts,
                states: None,
                code: None,
                error: None,
            }
        }
        Err(error) => Script {
            battle_id,
            binder,
            file,
            logic: false,
            variant: None,
            functions: Vec::new(),
            lua: None,
            acts: Vec::new(),
            states: None,
            code: None,
            error: Some(format!("{error:#}")),
        },
    }
}

/// The model a variant is based on (c2031 -> c2030).
pub(crate) fn base_model(chr: u32) -> Option<u32> {
    (!chr.is_multiple_of(10)).then(|| chr - chr % 10)
}

/// Model id of a character file path (`/chr/c2240.anibnd.dcx`,
/// `/timeact/chr/c500000_pl.tae`).
fn model_of(path: &str, title: Title) -> Option<u32> {
    let name = path.rsplit('/').next()?;
    let digits: String = name
        .strip_prefix('c')?
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    match (title, digits.len()) {
        (_, 4) if name.contains(".chrbnd") || name.contains(".anibnd") => digits.parse().ok(),
        (Title::DarkSouls2Scholar, 6) if name.ends_with(".tae") => digits[..4].parse().ok(),
        _ => None,
    }
}

type Located = (String, String);

/// `GOAL_*` names a script hands to `AddSubGoal`, other than common goals.
fn goal_refs(script: &Script) -> Vec<String> {
    let mut out = Vec::new();
    for function in &script.functions {
        for block in &function.graph.blocks {
            for stmt in &block.stmts {
                let mut rest = stmt.text.as_str();
                while let Some(at) = rest.find("GOAL_") {
                    let tail = &rest[at..];
                    let end = tail
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(tail.len());
                    let goal = &tail[..end];
                    if !goal.starts_with("GOAL_COMMON") && !out.iter().any(|g| g == goal) {
                        out.push(goal.to_owned());
                    }
                    rest = &tail[end..];
                }
            }
        }
    }
    out
}

/// battle id -> (binder, file) for every `XXXXXX_battle.lua` in the game's
/// script binders, and `GOAL_*` -> the file whose main chunk registers it.
fn index_scripts(source: &dyn Source) -> (BTreeMap<u32, Located>, BTreeMap<String, Located>) {
    use rayon::prelude::*;
    let binders: Vec<String> = source
        .list("/script/")
        .into_iter()
        .filter(|b| b.contains(".luabnd"))
        .collect();

    type BinderScripts = (Vec<(u32, Located)>, Vec<(String, Located)>);
    let per_binder: Vec<BinderScripts> = binders
        .into_par_iter()
        .filter_map(|binder| {
            let raw = source.read(&binder).ok()?;
            let mut local_out = Vec::new();
            let mut local_goals = Vec::new();
            let _ = veyveytool_formats::bnd::with_entries(&raw, |entries| {
                for entry in entries {
                    let full_name = entry.name();
                    let base = full_name.rsplit(['\\', '/']).next().unwrap_or(&full_name);
                    let mut name_owned: Option<String> = None;
                    if let Ok(data) = entry.data_cow()
                        && (memchr::memmem::find(&data, b"REGISTER_GOAL").is_some()
                            || memchr::memmem::find(&data, b"RegisterTableGoal").is_some())
                        && let Ok(strings) = veyveytool_luadec::chunk::main_string_constants(&data)
                        && strings
                            .iter()
                            .any(|s| s.starts_with("REGISTER_GOAL") || s == "RegisterTableGoal")
                    {
                        let n = name_owned.get_or_insert_with(|| base.to_owned()).clone();
                        for goal in strings
                            .into_iter()
                            .filter(|s| s.starts_with("GOAL_") && !s.starts_with("GOAL_COMMON"))
                        {
                            local_goals.push((goal, (binder.clone(), n.clone())));
                        }
                    }
                    if let Some(id) = base
                        .strip_suffix("_battle.lua")
                        .or_else(|| base.strip_suffix("_battle.hks"))
                        .and_then(|id| id.parse::<u32>().ok())
                    {
                        let n = name_owned.unwrap_or_else(|| base.to_owned());
                        local_out.push((id, (binder.clone(), n)));
                    }
                }
                Ok(())
            });
            Some((local_out, local_goals))
        })
        .collect();

    let mut out = BTreeMap::new();
    let mut goals = BTreeMap::new();
    for (local_out, local_goals) in per_binder {
        for (goal, loc) in local_goals {
            goals.entry(goal).or_insert(loc);
        }
        for (id, loc) in local_out {
            out.entry(id).or_insert(loc);
        }
    }
    (out, goals)
}

/// Give enemies without name text a readable model name.
fn fill_aliases(title: Title, enemies: &mut [Enemy]) {
    // Unnamed encounters carry their model id ("c2500") as their only name.
    for enemy in enemies
        .iter_mut()
        .filter(|e| e.names.is_empty() || e.names == [e.model()])
    {
        enemy.alias = title.character_name(enemy.chr).map(str::to_owned);
    }
}

fn names(title: Title) -> BTreeMap<u32, Vec<String>> {
    let table = match title {
        Title::DarkSoulsRemastered | Title::DarkSoulsPtde => include_str!("../data/ds1r.tsv"),
        Title::DarkSouls3 => include_str!("../data/ds3.tsv"),
        Title::EldenRing => include_str!("../data/er.tsv"),
        Title::DarkSouls2Scholar => include_str!("../data/ds2s.tsv"),
        Title::Sekiro => "",
    };
    table
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|line| {
            let (chr, names) = line.split_once('\t')?;
            Some((
                chr.parse().ok()?,
                names.split('|').map(str::to_owned).collect(),
            ))
        })
        .collect()
}

fn is_boss(title: Title, name: &str) -> bool {
    // Rank-and-file named after a boss ("Godrick Soldier", "Messmer Foot
    // Soldier") are not bosses.
    if ["Soldier", "Horse", "Lordsworn", "Godrick Knight"]
        .iter()
        .any(|w| name.contains(w))
    {
        return false;
    }
    let bosses: &[&str] = match title {
        Title::DarkSoulsRemastered | Title::DarkSoulsPtde => &[
            "Asylum Demon",
            "Taurus Demon",
            "Gargoyle",
            "Capra Demon",
            "Gaping Dragon",
            "Moonlight Butterfly",
            "Quelaag",
            "Iron Golem",
            "Ornstein",
            "Smough",
            "Sif",
            "Seath",
            "Nito",
            "Pinwheel",
            "Four Kings",
            "Bed of Chaos",
            "Ceaseless Discharge",
            "Firesage",
            "Centipede Demon",
            "Priscilla",
            "Gwyndolin",
            "Gwyn",
            "Stray Demon",
            "Sanctuary Guardian",
            "Artorias",
            "Manus",
            "Kalameet",
            "Hydra",
        ],
        Title::DarkSouls3 => &[
            "Gundyr",
            "Vordt",
            "Greatwood",
            "Crystal Sage",
            "Deacon",
            "Abyss Watcher",
            "Wolnir",
            "Old Demon King",
            "Sulyvahn",
            "Aldrich",
            "Yhorm",
            "Dancer",
            "Dragonslayer Armour",
            "Oceiros",
            "Ancient Wyvern",
            "Nameless King",
            "Lothric",
            "Lorian",
            "Soul of Cinder",
            "Gravetender",
            "Friede",
            "Ariandel",
            "Demon Prince",
            "Demon in Pain",
            "Halflight",
            "Midir",
            "Gael",
            "Twin Princes",
            "Wyvern",
        ],
        Title::EldenRing => &[
            "Margit",
            "Godrick",
            "Rennala",
            "Radahn",
            "Rykard",
            "Morgott",
            "Malenia",
            "Mohg",
            "Godfrey",
            "Hoarah Loux",
            "Maliketh",
            "Radagon",
            "Elden Beast",
            "Placidusax",
            "Fire Giant",
            "Astel",
            "Loretta",
            "Godskin",
            "Fortissax",
            "Messmer",
            "Rellana",
            "Bayle",
            "Midra",
            "Romina",
            "Gaius",
            "Metyr",
            "Scadutree Avatar",
            "Putrescent Knight",
            "Commander Niall",
            "Dragonlord",
            "Regal Ancestor",
            "Red Wolf",
            "Magma Wyrm",
            "Tree Sentinel",
            "Crucible Knight",
            "Night's Cavalry",
            "Erdtree Avatar",
            "Valiant Gargoyle",
            "Mimic Tear",
            "Lansseax",
            "Death Rite Bird",
            "Black Blade Kindred",
            "Fallingstar Beast",
            "Elemer",
            "Commander O'Neil",
            "Rennala",
            "Leonine Misbegotten",
        ],
        Title::DarkSouls2Scholar => &[
            "Last Giant",
            "Pursuer",
            "Dragonrider",
            "Old Dragonslayer",
            "Flexile Sentry",
            "Ruin Sentinel",
            "Belfry Gargoyle",
            "Lost Sinner",
            "Executioner's Chariot",
            "Skeleton Lord",
            "Covetous Demon",
            "Mytha",
            "Smelter Demon",
            "Old Iron King",
            "Najka",
            "Royal Rat",
            "Freja",
            "Looking Glass Knight",
            "Demon of Song",
            "Velstadt",
            "Vendrick",
            "Guardian Dragon",
            "Ancient Dragon",
            "Giant Lord",
            "Throne Watcher",
            "Throne Defender",
            "Nashandra",
            "Aldia",
            "Darklurker",
            "Elana",
            "Sinh",
            "Fume Knight",
            "Alonne",
            "Ivory King",
            "Lud",
            "Zallen",
            "Aava",
            "Graverobber",
            "Prowling Magus",
        ],
        Title::Sekiro => &[],
    };
    bosses.iter().any(|b| name.contains(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_act_numbers_and_models() {
        assert_eq!(act_number("Nata224000_Act01"), Some(1));
        assert_eq!(act_number("Nata224000_ActAfter_AdjustSpace"), None);
        assert_eq!(act_number("Goal.Act12"), Some(12));
        assert_eq!(act_number("ReAct1"), None);
        assert_eq!(
            model_of("/chr/c2240.anibnd.dcx", Title::DarkSoulsRemastered),
            Some(2240)
        );
        assert_eq!(
            model_of("/timeact/chr/c500000_pl.tae", Title::DarkSouls2Scholar),
            Some(5000)
        );
        assert_eq!(
            model_of("/chr/c2240_div00.anibnd.dcx", Title::EldenRing),
            Some(2240)
        );
    }

    #[test]
    fn names_ds1_bosses() {
        let names = names(Title::DarkSoulsRemastered);
        assert_eq!(names[&2240], vec!["Capra Demon".to_owned()]);
        assert!(is_boss(Title::DarkSoulsRemastered, "Capra Demon"));
    }
}

mod roster;
pub use roster::SearchMatch;
use roster::{encounters, search};
