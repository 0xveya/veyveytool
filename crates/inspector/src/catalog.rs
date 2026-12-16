//! The enemy list of one game and per-enemy AI/animation loading.
use crate::{Source, Title, source};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use veyveytool_luadec::{Attack, FunctionView};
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
    pub functions: Vec<FunctionView>,
    pub acts: Vec<Act>,
    pub error: Option<String>,
}

impl Script {
    /// The act table setup (`..._Activate`), where act odds are chosen.
    pub fn activate(&self) -> Option<usize> {
        self.functions
            .iter()
            .position(|f| f.name.ends_with("_Activate") || f.name.ends_with(".Activate"))
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct EnemyData {
    pub enemy: Enemy,
    pub scripts: Vec<Script>,
    pub tae: Option<Tae>,
    /// Game path the animations came from.
    pub animations_from: Option<String>,
    pub notes: Vec<String>,
}

impl EnemyData {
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
    pub diagnostics: Vec<String>,
    /// battle id -> (binder path, file name)
    scripts: BTreeMap<u32, (String, String)>,
    /// `GOAL_*` constant -> the file that registers it (sub-goals).
    goals: BTreeMap<String, (String, String)>,
    esd_models: BTreeSet<u32>,
    /// Attack/behavior params, read once when a model first needs them.
    pub(crate) params: std::sync::OnceLock<
        std::result::Result<std::sync::Arc<veyveytool_params::GameParams>, String>,
    >,
    /// Elden Ring material definition -> albedo texture (from MATBINs).
    #[cfg(feature = "viewer3d")]
    pub(crate) matbins: std::sync::OnceLock<std::collections::HashMap<String, String>>,
    /// Elden Ring cached common-effects binder buffers + lazy FXR/TPF index.
    #[cfg(feature = "viewer3d")]
    pub(crate) common_effects: std::sync::OnceLock<crate::effects::CommonEffectsCache>,
    /// MSB maps in the installation, listed once (the archive listing is slow).
    #[cfg(feature = "viewer3d")]
    pub(crate) maps: std::sync::OnceLock<std::sync::Arc<[crate::map3d::MapInfo]>>,
}

#[cfg(feature = "sqlite-cache")]
#[derive(serde::Serialize, serde::Deserialize)]
struct CachedCatalog {
    version: u32,
    enemies: Vec<Enemy>,
    diagnostics: Vec<String>,
    scripts: BTreeMap<u32, (String, String)>,
    goals: BTreeMap<String, (String, String)>,
    esd_models: BTreeSet<u32>,
}

#[cfg(feature = "sqlite-cache")]
const CATALOG_CACHE_VERSION: u32 = 1;

#[cfg(feature = "sqlite-cache")]
fn catalog_cache_key(title: Title, dir: &Path) -> Option<(String, String)> {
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
        let cache_info = catalog_cache_key(title, dir);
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
                diagnostics: cached.diagnostics,
                scripts: cached.scripts,
                goals: cached.goals,
                esd_models: cached.esd_models,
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
        let (((scripts, goals), esd_models), ((placements, mut diagnostics), loaded_params)) =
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
                        || crate::encounters::placements(&*source, title),
                        || crate::params::load_params(title, dir, &*source),
                    )
                },
            );
        let _ = params_cell.set(loaded_params);
        let mut catalog = Self {
            title,
            dir: dir.to_path_buf(),
            source,
            enemies: Vec::new(),
            diagnostics: Vec::new(),
            scripts,
            goals,
            esd_models,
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
        catalog.enemies = encounters(
            title,
            &*catalog.source,
            &catalog.scripts,
            params.as_deref(),
            &placements,
        );
        catalog.diagnostics = diagnostics;
        fill_aliases(title, &mut catalog.enemies);
        #[cfg(feature = "sqlite-cache")]
        if let Some((ref key, ref src)) = cache_info
            && let Ok(session) = veyveytool_storage::session()
        {
            let payload = CachedCatalog {
                version: CATALOG_CACHE_VERSION,
                enemies: catalog.enemies.clone(),
                diagnostics: catalog.diagnostics.clone(),
                scripts: catalog.scripts.clone(),
                goals: catalog.goals.clone(),
                esd_models: catalog.esd_models.clone(),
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

    /// Whether this encounter has a readable AI source in the installation index.
    pub fn has_ai(&self, enemy: &Enemy) -> bool {
        if self.title == Title::DarkSouls2Scholar {
            self.esd_models.contains(&enemy.chr)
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

    pub fn battle_script(&self, battle_id: u32) -> Option<&(String, String)> {
        self.scripts.get(&battle_id)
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
        let mut index = 0;
        while index < scripts.len() && scripts.len() < 12 {
            let battle_id = scripts[index].battle_id;
            let referenced = goal_refs(&scripts[index]);
            index += 1;
            for goal in referenced {
                let Some((binder, file)) = self.goals.get(&goal).cloned() else {
                    continue;
                };
                if scripts.iter().any(|s| s.binder == binder && s.file == file) {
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
                scripts.push(decompile(battle_id, binder, file, &data));
            }
        }
        // Dark Souls II: ezstate AI per model (`/ezstate/ai333000.esd`, variants
        // `ai333010.esd`), one flowchart per state group.
        if self.title == Title::DarkSouls2Scholar {
            for path in self.source.list(&format!("/ezstate/ai{chr:04}")) {
                if !path.ends_with(".esd") {
                    continue;
                }
                let file = path.rsplit('/').next().unwrap_or(&path).to_owned();
                let id = file
                    .trim_start_matches("ai")
                    .trim_end_matches(".esd")
                    .parse()
                    .unwrap_or(0);
                let parsed = self
                    .source
                    .read(&path)
                    .and_then(|d| veyveytool_esd::parse(&d));
                scripts.push(match parsed {
                    Ok(esd) => Script {
                        battle_id: id,
                        binder: path.clone(),
                        file,
                        functions: veyveytool_esd::functions(&esd, &|_| false),
                        acts: Vec::new(),
                        error: None,
                    },
                    Err(e) => Script {
                        battle_id: id,
                        binder: path.clone(),
                        file,
                        functions: Vec::new(),
                        acts: Vec::new(),
                        error: Some(format!("{e:#}")),
                    },
                });
            }
        }
        if enemy.battle_ids.is_empty() && scripts.is_empty() {
            notes.push("No battle script found for this encounter binding.".into());
        }
        let (tae, animations_from) = match self.animations(chr) {
            Ok(Some((tae, path))) => (Some(tae), Some(path)),
            Ok(None) => {
                notes.push("No animation events (TAE) found for this model.".into());
                (None, None)
            }
            Err(error) => {
                notes.push(format!("Animations: {error:#}"));
                (None, None)
            }
        };
        Ok(EnemyData {
            enemy,
            scripts,
            tae,
            animations_from,
            notes,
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
                functions,
                acts,
                error: None,
            }
        }
        Err(error) => Script {
            battle_id,
            binder,
            file,
            functions: Vec::new(),
            acts: Vec::new(),
            error: Some(format!("{error:#}")),
        },
    }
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
        enemy.alias = title.character_name(enemy.chr);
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

#[derive(Debug)]
pub struct SearchMatch<'a> {
    pub enemy: &'a Enemy,
    pub name: String,
    pub rank: u8,
}

fn match_rank(name: &str, query: &str) -> Option<u8> {
    let name = name.to_lowercase();
    if query.is_empty() || name == query {
        Some(0)
    } else if name.starts_with(query) {
        Some(1)
    } else if name
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word.starts_with(query))
    {
        Some(2)
    } else if name.contains(query) {
        Some(3)
    } else {
        let mut chars = query.chars();
        let mut next = chars.next();
        for c in name.chars() {
            if next == Some(c) {
                next = chars.next();
            }
        }
        next.is_none().then_some(4)
    }
}

fn search<'a>(enemies: &'a [Enemy], query: &str) -> Vec<SearchMatch<'a>> {
    let query = query.trim().to_lowercase();
    // A battle script used by one model only is that enemy's own AI; generic
    // scripts (ER's 11000) are shared by many models. Among equal matches the
    // encounter running its own script is the one people mean.
    let mut users: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for enemy in enemies {
        for id in &enemy.battle_ids {
            users.entry(*id).or_default().insert(enemy.chr);
        }
    }
    let generic = |enemy: &Enemy| {
        !enemy
            .battle_ids
            .iter()
            .any(|id| users.get(id).is_some_and(|chrs| chrs.len() == 1))
    };
    let battle_id = query.parse::<u32>().ok();
    let mut hits: Vec<_> = enemies
        .iter()
        .filter_map(|enemy| {
            if battle_id.is_some_and(|id| enemy.battle_ids.contains(&id)) {
                return Some(SearchMatch {
                    enemy,
                    name: enemy.name(),
                    rank: 0,
                });
            }
            let model = enemy.model();
            let (rank, _, name) = enemy
                .names
                .iter()
                .chain(enemy.alias.as_ref())
                .chain(std::iter::once(&model))
                .filter_map(|name| match_rank(name, &query).map(|rank| (rank, name.len(), name)))
                .min_by_key(|(rank, len, _)| (*rank, *len))?;
            Some(SearchMatch {
                enemy,
                name: if name == &model {
                    enemy.name()
                } else {
                    name.clone()
                },
                rank,
            })
        })
        .collect();
    if query.is_empty() {
        hits.sort_by_key(|hit| (!hit.enemy.boss, hit.name.to_lowercase(), hit.enemy.id));
        return hits;
    }
    hits.sort_by_key(|hit| {
        (
            hit.rank,
            !hit.enemy.boss,
            generic(hit.enemy),
            hit.name.len(),
            hit.name.clone(),
            hit.enemy.id,
        )
    });
    hits
}

fn encounters(
    title: Title,
    source: &dyn Source,
    scripts: &BTreeMap<u32, Located>,
    params: Option<&veyveytool_params::GameParams>,
    placements: &BTreeSet<crate::encounters::Placement>,
) -> Vec<Enemy> {
    let names = names(title);
    let models: BTreeSet<_> = source
        .list("/chr/")
        .into_iter()
        .chain(source.list("/timeact/chr/"))
        .filter_map(|path| model_of(&path, title))
        .filter(|chr| *chr >= 1000)
        .collect();
    let mut npcs_by_chr: rustc_hash::FxHashMap<u32, Vec<crate::encounters::Placement>> =
        Default::default();
    if let Some(params) = params {
        let div = if title == Title::EldenRing {
            10_000
        } else {
            100
        };
        for npc in params.npcs() {
            if npc.row >= 0
                && let Some(think) = npc.think.filter(|t| *t > 0)
            {
                let chr = npc.row as u32 / div;
                npcs_by_chr
                    .entry(chr)
                    .or_default()
                    .push(crate::encounters::Placement {
                        chr,
                        npc: npc.row,
                        think,
                    });
            }
        }
    }
    let mut enemies = Vec::new();
    for chr in models.iter().copied() {
        let lo = crate::encounters::Placement {
            chr,
            npc: i32::MIN,
            think: i32::MIN,
        };
        let hi = crate::encounters::Placement {
            chr,
            npc: i32::MAX,
            think: i32::MAX,
        };
        let mut bound: Vec<_> = placements
            .range(lo..=hi)
            .filter(|p| p.think > 0)
            .copied()
            .collect();
        if bound.is_empty()
            && let Some(list) = npcs_by_chr.get(&chr)
        {
            bound.extend_from_slice(list);
        }
        let base_names = names
            .get(&chr)
            .or_else(|| names.get(&(chr / 10 * 10)))
            .cloned()
            .or_else(|| {
                // A shared base may be unnamed while a sibling variant has the display label.
                (chr % 10 == 0)
                    .then(|| (chr + 1..chr + 10).find_map(|id| names.get(&id).cloned()))
                    .flatten()
            })
            .unwrap_or_default();
        let bindings: Vec<_> = if bound.is_empty() {
            vec![None]
        } else {
            bound.into_iter().map(Some).collect()
        };
        for binding in bindings {
            let npc = binding.and_then(|b| params?.npc(b.npc));
            let variant_name = binding.and_then(|binding| {
                let divisor = if title == Title::EldenRing {
                    10_000
                } else {
                    100
                };
                names.get(&(binding.npc as u32 / divisor)).cloned()
            });
            let named = npc
                .as_ref()
                .and_then(|npc| npc.name.clone())
                .filter(|name| name.is_ascii());
            // NpcParam has no English labels in retail ER. Only this model's ambiguous names need an override.
            let named = if title == Title::EldenRing && chr == 2130 {
                binding.map(|b| {
                    if b.npc % 10_000 < 500 {
                        "Margit, the Fell Omen"
                    } else {
                        "Morgott, the Omen King"
                    }
                    .to_owned()
                })
            } else {
                named
            };
            let labels = named
                .map(|name| vec![name])
                .or(variant_name)
                .unwrap_or_else(|| base_names.clone());
            let battle_ids: Vec<u32> = if let Some(binding) = binding {
                params
                    .and_then(|p| p.battle_id(binding.think))
                    .into_iter()
                    .collect()
            } else {
                let start = chr.saturating_mul(100);
                let end = start.saturating_add(100);
                scripts.range(start..end).map(|(&id, _)| id).collect()
            };
            // Aliases are independent rows even when no placement data is available.
            for name in if labels.is_empty() {
                vec![format!("c{chr:04}")]
            } else {
                labels
            } {
                enemies.push(Enemy {
                    id: 0,
                    chr,
                    boss: is_boss(title, &name),
                    names: vec![name],
                    alias: None,
                    npc_param: binding.map(|b| b.npc),
                    think_param: binding.map(|b| b.think),
                    behavior_variation: npc.as_ref().map(|n| n.variation),
                    battle_ids: battle_ids.clone(),
                });
            }
        }
    }
    enemies.sort_by_key(Enemy::key);
    let mut seen = BTreeSet::new();
    enemies.retain(|enemy| {
        seen.insert((
            enemy.chr,
            enemy.names.clone(),
            enemy.battle_ids.clone(),
            enemy.behavior_variation,
        ))
    });
    for (index, enemy) in enemies.iter_mut().enumerate() {
        enemy.id = index as u32 + 1;
    }
    enemies
}

#[cfg(test)]
mod encounter_tests {
    use super::*;
    use crate::encounters::Placement;

    struct Files;
    impl Source for Files {
        fn read(&self, _: &str) -> Result<Vec<u8>> {
            anyhow::bail!("no fixture file")
        }
        fn list(&self, prefix: &str) -> Vec<String> {
            if prefix == "/chr/" {
                vec![
                    "/chr/c2130.chrbnd.dcx".into(),
                    "/chr/c2120.chrbnd.dcx".into(),
                ]
            } else {
                Vec::new()
            }
        }
        fn exists(&self, _: &str) -> bool {
            false
        }
    }

    fn param(rows: &[(i32, Vec<u8>)]) -> Vec<u8> {
        let size = rows.first().map_or(16, |(_, bytes)| bytes.len());
        let start = 0x30 + rows.len() * 12;
        let mut bytes = vec![0; (start + rows.len() * size).max(0x41)];
        bytes[10..12].copy_from_slice(&(rows.len() as u16).to_le_bytes());
        for (index, (id, row)) in rows.iter().enumerate() {
            let at = 0x30 + index * 12;
            bytes[at..at + 4].copy_from_slice(&id.to_le_bytes());
            bytes[at + 4..at + 8].copy_from_slice(&((start + index * size) as u32).to_le_bytes());
            bytes[start + index * size..start + (index + 1) * size].copy_from_slice(row);
        }
        bytes
    }

    fn params() -> veyveytool_params::GameParams {
        let row = |field: usize, value: i32| {
            let mut bytes = vec![0; 16];
            bytes[field..field + 4].copy_from_slice(&value.to_le_bytes());
            bytes
        };
        let files = [
            (
                "NpcParam.param",
                param(&[
                    (21300014, row(4, 2130)),
                    (21300015, row(4, 2130)),
                    (21300534, row(4, 2135)),
                ]),
            ),
            (
                "NpcThinkParam.param",
                param(&[(213000, row(8, 213000)), (213010, row(8, 213001))]),
            ),
            ("AtkParam_Npc.param", param(&[])),
            ("BehaviorParam.param", param(&[])),
        ];
        // Minimal named BND3, exercising the real PARAM/think readers.
        let mut binder = vec![0; 0x20 + files.len() * 20];
        binder[..4].copy_from_slice(b"BND3");
        binder[12] = 0x06;
        binder[14] = 1;
        binder[16..20].copy_from_slice(&(files.len() as i32).to_le_bytes());
        for (index, (name, data)) in files.into_iter().enumerate() {
            let header = 0x20 + index * 20;
            let name_at = binder.len() as u32;
            binder.extend_from_slice(name.as_bytes());
            binder.push(0);
            let data_at = binder.len() as u32;
            binder.extend_from_slice(&data);
            binder[header + 4..header + 8].copy_from_slice(&(data.len() as u32).to_le_bytes());
            binder[header + 8..header + 12].copy_from_slice(&data_at.to_le_bytes());
            binder[header + 16..header + 20].copy_from_slice(&name_at.to_le_bytes());
        }
        veyveytool_params::GameParams::from_binder(&binder, veyveytool_params::Layout::Er).unwrap()
    }

    #[test]
    fn shared_er_model_keeps_names_scripts_and_combat_bindings_separate() {
        let params = params();
        let placements = BTreeSet::from([
            Placement {
                chr: 2130,
                npc: 21300014,
                think: 0,
            },
            Placement {
                chr: 2130,
                npc: 21300014,
                think: 213000,
            },
            Placement {
                chr: 2130,
                npc: 21300015,
                think: 213000,
            },
            Placement {
                chr: 2130,
                npc: 21300534,
                think: 213010,
            },
        ]);
        let rows = encounters(
            Title::EldenRing,
            &Files,
            &BTreeMap::new(),
            Some(&params),
            &placements,
        );
        assert_eq!(rows.iter().filter(|row| row.chr == 2130).count(), 2);
        let hits = search(&rows, "margit");
        assert_eq!(hits.len(), 1);
        let margit = hits[0].enemy;
        assert_eq!(hits[0].name, "Margit, the Fell Omen");
        let morgott = search(&rows, "morgott")[0].enemy;
        assert_eq!(margit.chr, morgott.chr);
        assert_ne!(margit.id, morgott.id);
        assert_ne!(margit.key(), morgott.key());
        assert_eq!(margit.npc_param, Some(21300014));
        assert_eq!(margit.battle_ids, [213000]);
        assert_eq!(morgott.battle_ids, [213001]);
        assert_eq!(margit.behavior_variation, Some(2130));
        assert_eq!(morgott.behavior_variation, Some(2135));
        assert_eq!(params.npc_variation(21300534), Some(2135));
    }

    #[test]
    fn own_script_beats_generic_script_and_battle_ids_match() {
        let row = |id: u32, chr: u32, name: &str, battle: u32| Enemy {
            id,
            chr,
            names: vec![name.into()],
            alias: None,
            boss: true,
            npc_param: None,
            think_param: None,
            behavior_variation: None,
            battle_ids: vec![battle],
        };
        let rows = [
            row(0, 2190, "Radagon of the Golden Order", 11000),
            row(1, 2190, "Radagon of the Golden Order", 219000),
            row(2, 3000, "Soldier", 11000),
        ];
        assert_eq!(search(&rows, "c2190")[0].enemy.id, 1);
        assert_eq!(search(&rows, "radagon")[0].enemy.id, 1);
        let hits = search(&rows, "219000");
        assert_eq!(hits[0].enemy.id, 1);
        assert_eq!(hits[0].rank, 0);
    }

    #[test]
    fn ranking_and_display_share_the_matched_name() {
        let names = [
            "Margit",
            "Margit, the Fell Omen",
            "The Margit encounter",
            "Demargit",
            "M a r g i t",
        ];
        let rows: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(index, name)| Enemy {
                id: index as u32,
                chr: 2130,
                names: vec![name.into()],
                alias: None,
                boss: true,
                npc_param: None,
                think_param: None,
                behavior_variation: None,
                battle_ids: Vec::new(),
            })
            .collect();
        let hits = search(&rows, "margit");
        assert_eq!(
            hits.iter().map(|hit| hit.rank).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4]
        );
        assert_eq!(
            hits.iter().map(|hit| hit.name.as_str()).collect::<Vec<_>>(),
            names
        );
        let aliases = [Enemy {
            names: vec!["Malenia".into(), "Margit".into()],
            alias: None,
            ..rows[0].clone()
        }];
        assert_eq!(search(&aliases, "margit")[0].name, "Margit");
    }
}
