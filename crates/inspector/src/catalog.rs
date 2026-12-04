//! The enemy list of one game and per-enemy AI/animation loading.
use crate::{Source, Title, source};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use veyveytool_luadec::{Attack, FunctionView};
use veyveytool_tae::Tae;

#[derive(Clone, Debug, serde::Serialize)]
pub struct Enemy {
    /// Model id, e.g. 2240 for `c2240`.
    pub chr: u32,
    pub names: Vec<String>,
    pub boss: bool,
    /// Battle scripts whose id starts with the model id (Lua 5.0 games).
    pub battle_ids: Vec<u32>,
}

impl Enemy {
    pub fn model(&self) -> String {
        format!("c{:04}", self.chr)
    }
    pub fn label(&self) -> String {
        match self.names.first() {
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
    /// battle id -> (binder path, file name)
    scripts: BTreeMap<u32, (String, String)>,
    /// `GOAL_*` constant -> the file that registers it (sub-goals).
    goals: BTreeMap<String, (String, String)>,
    /// Attack/behavior params, read once when a model first needs them.
    #[cfg(feature = "viewer3d")]
    pub(crate) params: std::sync::OnceLock<Option<std::sync::Arc<veyveytool_params::GameParams>>>,
    /// Elden Ring material definition -> albedo texture (from MATBINs).
    #[cfg(feature = "viewer3d")]
    pub(crate) matbins: std::sync::OnceLock<std::collections::HashMap<String, String>>,
}

impl Catalog {
    pub fn open(dir: &Path) -> Result<Self> {
        let title = Title::detect(dir)
            .with_context(|| format!("{} is not a supported game folder", dir.display()))?;
        Self::open_as(title, dir)
    }

    pub fn open_as(title: Title, dir: &Path) -> Result<Self> {
        let source = source::open(title, dir)?;
        let (scripts, goals) = index_scripts(&*source);
        let names = names(title);
        let mut models = BTreeSet::new();
        for path in source
            .list("/chr/")
            .into_iter()
            .chain(source.list("/timeact/chr/"))
        {
            if let Some(chr) = model_of(&path, title) {
                models.insert(chr);
            }
        }
        let enemies = models
            .into_iter()
            .filter(|chr| *chr >= 1000)
            .map(|chr| {
                let mut list: Vec<String> = names.get(&chr).cloned().unwrap_or_default();
                // Variants (c5111) often share the base model's files.
                if chr % 10 == 0 {
                    for variant in chr + 1..chr + 10 {
                        if let Some(extra) = names.get(&variant) {
                            for name in extra {
                                if !list.contains(name) && list.len() < 4 {
                                    list.push(name.clone());
                                }
                            }
                        }
                    }
                }
                let battle_ids = scripts
                    .keys()
                    .copied()
                    .filter(|id| id / 100 == chr)
                    .collect();
                Enemy {
                    chr,
                    boss: list.iter().any(|n| is_boss(title, n)),
                    names: list,
                    battle_ids,
                }
            })
            .collect();
        Ok(Self {
            title,
            dir: dir.to_path_buf(),
            source,
            enemies,
            scripts,
            goals,
            #[cfg(feature = "viewer3d")]
            params: Default::default(),
            #[cfg(feature = "viewer3d")]
            matbins: Default::default(),
        })
    }

    pub fn source(&self) -> &dyn Source {
        &*self.source
    }

    pub fn enemy(&self, chr: u32) -> Option<&Enemy> {
        self.enemies.iter().find(|e| e.chr == chr)
    }

    /// Find an enemy by model (`c2240`, `2240`) or name.
    pub fn find(&self, query: &str) -> Option<&Enemy> {
        let q = query.trim().trim_start_matches(['c', 'C']);
        if let Ok(chr) = q.parse::<u32>() {
            return self.enemy(chr);
        }
        let q = query.trim().to_lowercase();
        // Exact names beat word starts beat substrings; bosses and shorter
        // names win ties ("gundyr" -> Iudex Gundyr, not a mention elsewhere).
        let rank = |name: &str| -> Option<u8> {
            let n = name.to_lowercase();
            if n == q {
                Some(0)
            } else if n
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w.starts_with(&q))
            {
                Some(1)
            } else if n.contains(&q) {
                Some(2)
            } else {
                None
            }
        };
        self.enemies
            .iter()
            .filter_map(|e| {
                let best = e
                    .names
                    .iter()
                    .filter_map(|n| rank(n).map(|r| (r, n.len())))
                    .min()?;
                Some((best.0, !e.boss, best.1, e))
            })
            .min_by_key(|(r, not_boss, len, e)| (*r, *not_boss, *len, e.chr))
            .map(|(.., e)| e)
    }

    pub fn battle_script(&self, battle_id: u32) -> Option<&(String, String)> {
        self.scripts.get(&battle_id)
    }

    /// Load AI scripts and animations for one enemy.
    pub fn load(&self, chr: u32) -> Result<EnemyData> {
        let enemy = self
            .enemy(chr)
            .cloned()
            .with_context(|| format!("c{chr:04} not found"))?;
        let mut notes = Vec::new();
        let mut scripts = Vec::new();
        let mut binders: BTreeMap<String, Vec<veyveytool_formats::bnd::BinderFile>> =
            BTreeMap::new();
        for battle_id in &enemy.battle_ids {
            let Some((binder, file)) = self.scripts.get(battle_id).cloned() else {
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
            notes.push("No battle script uses this model id.".into());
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
        let files = veyveytool_formats::bnd::read(&self.source.read(&path)?)?;
        let mut best: Option<Tae> = None;
        for file in files
            .iter()
            .filter(|f| f.name.to_lowercase().ends_with(".tae"))
        {
            let tae = veyveytool_tae::parse(&file.data)
                .with_context(|| format!("parse {}", file.file_name()))?;
            if best
                .as_ref()
                .is_none_or(|b| tae.animations.len() > b.animations.len())
            {
                best = Some(tae);
            }
        }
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
    let mut out = BTreeMap::new();
    let mut goals = BTreeMap::new();
    for binder in source.list("/script/") {
        if !binder.contains(".luabnd") {
            continue;
        }
        let Ok(files) = source
            .read(&binder)
            .and_then(|b| veyveytool_formats::bnd::read(&b))
        else {
            continue;
        };
        for file in files {
            let name = file.file_name().to_owned();
            if let Ok(chunk) = veyveytool_luadec::chunk::parse(&file.data) {
                let strings: Vec<&str> = chunk
                    .main
                    .constants
                    .iter()
                    .filter_map(|c| match c {
                        veyveytool_luadec::Constant::String(s) => Some(s.as_str()),
                        _ => None,
                    })
                    .collect();
                if strings
                    .iter()
                    .any(|s| s.starts_with("REGISTER_GOAL") || *s == "RegisterTableGoal")
                {
                    for goal in strings
                        .iter()
                        .filter(|s| s.starts_with("GOAL_") && !s.starts_with("GOAL_COMMON"))
                    {
                        goals
                            .entry((*goal).to_owned())
                            .or_insert((binder.clone(), name.clone()));
                    }
                }
            }
            if let Some(id) = name
                .strip_suffix("_battle.lua")
                .or_else(|| name.strip_suffix("_battle.hks"))
                .and_then(|id| id.parse::<u32>().ok())
            {
                out.entry(id).or_insert((binder.clone(), name));
            }
        }
    }
    (out, goals)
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
