//! Which state machines a character of Dark Souls II runs on. The game says so
//! where it places characters: one script for the fight, and one that only
//! says which mode of it is on.
use crate::source::Source;
use std::collections::{BTreeMap, BTreeSet};

/// What a character without one has.
const NONE: u32 = u32::MAX;
const HEADER: usize = 64;
const ROW: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct StateAi {
    /// The one used in the most places first.
    pub battle: Vec<u32>,
    pub logic: Vec<u32>,
    /// Which of them belong to another model that has only its looks for
    /// itself: `305001` to the blue Smelter Demon.
    pub variants: BTreeMap<u32, u32>,
}

/// The scripts of each model.
pub(crate) type Models = BTreeMap<u32, StateAi>;

/// The character and its scripts in each row of a `generatorregistparam`:
/// character, logic, battle.
fn rows(param: &[u8]) -> impl Iterator<Item = [u32; 3]> {
    let count = param
        .get(10..12)
        .and_then(<[u8]>::first_chunk)
        .copied()
        .map_or(0, u16::from_le_bytes);
    (0..usize::from(count)).filter_map(move |index| {
        let row = param.get(HEADER + index * ROW..)?;
        let at = u64::from_le_bytes(*row.get(8..)?.first_chunk()?);
        let data = param.get(usize::try_from(at).ok()?..)?;
        let number = |index: usize| {
            let bytes = data.get(index * 4..)?.first_chunk()?;
            Some(u32::from_le_bytes(*bytes))
        };
        Some([number(0)?, number(1)?, number(2)?])
    })
}

fn of_rows(rows: impl Iterator<Item = [u32; 3]>) -> Models {
    let mut found: BTreeMap<u32, [BTreeMap<u32, usize>; 2]> = BTreeMap::new();
    for [character, logic, battle] in rows {
        let model = found.entry(character / 100).or_default();
        for (known, script) in model.iter_mut().zip([battle, logic]) {
            if script != NONE {
                *known.entry(script).or_default() += 1;
            }
        }
    }
    let most_used = |scripts: BTreeMap<u32, usize>| {
        let mut scripts: Vec<(u32, usize)> = scripts.into_iter().collect();
        scripts.sort_by_key(|(id, count)| (std::cmp::Reverse(*count), *id));
        scripts.into_iter().map(|(id, _)| id).collect()
    };
    let models = found.into_iter().map(|(model, [battle, logic])| {
        let ai = StateAi {
            battle: most_used(battle),
            logic: most_used(logic),
            variants: BTreeMap::new(),
        };
        (model, ai)
    });
    models.collect()
}

pub(crate) fn read(source: &dyn Source) -> Models {
    let paths = source.list("/param/generatorregistparam");
    let params = paths.iter().filter_map(|path| source.read(path).ok());
    let rows: Vec<[u32; 3]> = params
        .flat_map(|param| rows(&param).collect::<Vec<_>>())
        .collect();
    let mut models = of_rows(rows.into_iter());
    let animated = source.list("/timeact/chr/");
    let animated = animated.iter().filter_map(|path| {
        let model = path.strip_prefix("/timeact/chr/c")?.get(..4)?;
        model.parse().ok()
    });
    join_variants(&mut models, &animated.collect());
    models
}

/// Models without animations move like the first one with nearly their number,
/// and are found there.
fn join_variants(models: &mut Models, animated: &BTreeSet<u32>) {
    let variants = models.keys().filter(|model| !animated.contains(model));
    let variants: Vec<u32> = variants.copied().collect();
    for model in variants {
        let base = model / 10 * 10;
        if !animated.contains(&base) || !models.contains_key(&base) {
            continue;
        }
        let Some(own) = models.get(&model).cloned() else {
            continue;
        };
        let Some(ai) = models.get_mut(&base) else {
            continue;
        };
        for (scripts, more) in [(&mut ai.battle, own.battle), (&mut ai.logic, own.logic)] {
            for id in more {
                if !scripts.contains(&id) {
                    scripts.push(id);
                    ai.variants.insert(id, model);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_names_the_character_and_its_scripts() {
        let data = [[318000, 318010, 318000], [603100, 603020, 603000]];
        let mut param = vec![0; HEADER + data.len() * ROW];
        param[10] = data.len() as u8;
        for (index, row) in data.iter().enumerate() {
            let at = (param.len() as u64).to_le_bytes();
            param[HEADER + index * ROW + 8..][..8].copy_from_slice(&at);
            param.extend(row.iter().flat_map(|number: &u32| number.to_le_bytes()));
        }
        assert!(rows(&param).eq(data));
        param.truncate(param.len() - 1);
        assert_eq!(rows(&param).count(), 1);
        assert_eq!(rows(&[]).count(), 0);
    }

    #[test]
    fn the_script_used_the_most_comes_first() {
        let models = of_rows(
            [
                [306000, 306010, 306000],
                [306000, 306011, 306001],
                [306001, 306011, 306001],
                [684000, NONE, NONE],
            ]
            .into_iter(),
        );
        assert_eq!(models[&3060].battle, [306001, 306000]);
        assert_eq!(models[&3060].logic, [306011, 306010]);
        assert_eq!(models[&6840], StateAi::default());
    }

    #[test]
    fn a_model_without_animations_is_found_at_the_one_it_moves_like() {
        let rows = [
            [305000, 305010, 305000],
            [305200, 305010, 305001],
            [331002, 330010, 331000],
        ];
        let mut models = of_rows(rows.into_iter());
        join_variants(&mut models, &[3050].into());
        let smelter = &models[&3050];
        assert_eq!(smelter.battle, [305000, 305001]);
        assert_eq!(smelter.logic, [305010]);
        assert_eq!(smelter.variants, [(305001, 3052)].into());
        assert_eq!(models[&3310].battle, [331000]);
    }
}
