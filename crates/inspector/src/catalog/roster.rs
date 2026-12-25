use super::*;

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

pub(super) fn search<'a>(enemies: &'a [Enemy], query: &str) -> Vec<SearchMatch<'a>> {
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

pub(super) struct Roster {
    pub enemies: Vec<Enemy>,
    /// The others in the boss fights of an enemy.
    pub fights: BTreeMap<u32, BTreeSet<u32>>,
}

/// So many models share a script that says nothing about a boss.
const GENERIC: usize = 8;

/// Placements that are the same in all of these are one row.
type Same = (u32, Vec<String>, Vec<u32>, Option<i32>);

fn same(enemy: &Enemy) -> Same {
    (
        enemy.chr,
        enemy.names.clone(),
        enemy.battle_ids.clone(),
        enemy.behavior_variation,
    )
}

pub(super) fn encounters(
    title: Title,
    source: &dyn Source,
    scripts: &BTreeMap<u32, Located>,
    params: Option<&veyveytool_params::GameParams>,
    placed: &[crate::encounters::Placed],
) -> Roster {
    let placements: BTreeSet<_> = placed.iter().map(|placed| placed.placement).collect();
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
    let mut models: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for enemy in &enemies {
        for id in &enemy.battle_ids {
            models.entry(*id).or_default().insert(enemy.chr);
        }
    }
    // Only those with a script of their own, not cutscene doubles and tails.
    let mut rows: BTreeMap<_, Vec<Same>> = BTreeMap::new();
    for enemy in &enemies {
        if let (Some(npc), Some(think)) = (enemy.npc_param, enemy.think_param)
            && (enemy.battle_ids.iter()).any(|id| models[id].len() < GENERIC)
            && !enemy.names.iter().any(|name| name.contains("TEMP NAME"))
        {
            let chr = enemy.chr;
            let placement = crate::encounters::Placement { chr, npc, think };
            rows.entry(placement).or_default().push(same(enemy));
        }
    }
    let mut ids: BTreeMap<Same, u32> = BTreeMap::new();
    enemies.retain(|enemy| {
        let id = ids.len() as u32 + 1;
        let row = ids.entry(same(enemy));
        let new = matches!(row, std::collections::btree_map::Entry::Vacant(_));
        row.or_insert(id);
        new
    });
    for (index, enemy) in enemies.iter_mut().enumerate() {
        enemy.id = index as u32 + 1;
    }
    let fighting: Vec<_> = (placed.iter())
        .filter(|placed| placed.arena().is_some())
        .filter_map(|placed| Some((placed, rows.get(&placed.placement)?)))
        .map(|(placed, rows)| (placed, rows.iter().map(|row| ids[row]).collect::<Vec<_>>()))
        .collect();
    let mut fights: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
    for (index, (one, ids)) in fighting.iter().enumerate() {
        for id in ids.iter().filter(|_| one.leads()) {
            let enemy = &mut enemies[*id as usize - 1];
            // Without a name there is nothing to find it by.
            enemy.boss |= enemy.names != [enemy.model()];
        }
        for (other, others) in &fighting[index + 1..] {
            if !one.fights_with(other, title) {
                continue;
            }
            for (a, b) in (ids.iter()).flat_map(|a| others.iter().map(move |b| (*a, *b))) {
                if a != b {
                    fights.entry(a).or_default().insert(b);
                    fights.entry(b).or_default().insert(a);
                }
            }
        }
    }
    Roster { enemies, fights }
}

#[cfg(test)]
mod encounter_tests {
    use super::*;
    use crate::encounters::{Placed, Placement};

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
        let placements = [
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
        ];
        let entities = [0, 0, 10000850, 11000800];
        let placed: Vec<Placed> = (placements.into_iter().zip(entities))
            .map(|(placement, entity)| Placed {
                placement,
                entity,
                position: [0.; 3],
            })
            .collect();
        let rows = encounters(
            Title::EldenRing,
            &Files,
            &BTreeMap::new(),
            Some(&params),
            &placed,
        )
        .enemies;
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
