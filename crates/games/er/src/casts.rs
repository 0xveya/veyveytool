//! Who belongs to a boss in a recorded fight, and which phase it is in. Recorded
//! fights know characters by their NPC parameter.
use {
    crate::resources::{
        bosses,
        casts::{HELPERS, IN_A_ROW, NPC_PARAMS, STAND_INS},
        phases::BOSSES,
    },
    veyveytool_game::phases::{Boss, Seen},
};

/// A boss and everyone who fights for it. Nobody is known of most bosses, besides who
/// has a health bar.
#[derive(Clone, Debug, Default)]
pub struct Cast {
    /// Bosses with phases, in the order in which they come.
    bosses: Vec<(Option<&'static str>, &'static Boss)>,
    stand_ins: &'static [u32],
    helpers: &'static [u32],
}

/// `key` is that of [`crate::fight::Identity`].
pub fn cast(key: &str) -> Cast {
    let Ok(flag) = key.parse::<u32>() else {
        return Cast::default();
    };
    let in_a_row = IN_A_ROW.iter().find(|(fight, _)| *fight == flag);
    let bosses = match in_a_row {
        Some((_, bosses)) => (bosses.iter())
            .filter_map(|(name, body)| Some((Some(*name), Boss::find(BOSSES, *body)?)))
            .collect(),
        None => (bosses::BOSSES.iter())
            .filter(|boss| boss.flags.first().is_some_and(|first| first.0 == flag))
            .flat_map(|boss| boss.npc_param_ids)
            .find_map(|param| Boss::find(BOSSES, body(u32::try_from(*param).ok()?)?))
            .map(|boss| (None, boss))
            .into_iter()
            .collect(),
    };
    let listed = |table: &'static [(u32, &'static [u32])]| {
        let row = table.iter().find(|(fight, _)| *fight == flag);
        row.map_or(&[][..], |(_, params)| params)
    };
    Cast {
        bosses,
        stand_ins: listed(STAND_INS),
        helpers: listed(HELPERS),
    }
}

/// What the table of phases calls the body with an NPC parameter.
fn body(param: u32) -> Option<u32> {
    let mut all = NPC_PARAMS.iter();
    all.find(|(_, one)| *one == param).map(|(body, _)| *body)
}

impl Cast {
    /// Whether someone is this boss or fights for it, with or without a health bar.
    pub fn has(&self, param: u32) -> bool {
        self.helpers.contains(&param) || self.is_body(param)
    }

    /// Whether someone is this boss, in any of its bodies, and doesn't just help it.
    pub fn is_body(&self, param: u32) -> bool {
        self.stand_ins.contains(&param)
            || body(param).is_some_and(|body| self.place(body).is_some())
    }

    /// Which of the bosses has this body, and how many phases come before its own.
    fn place(&self, body: u32) -> Option<(usize, &'static Boss)> {
        let mut before = 0;
        for (_, boss) in &self.bosses {
            if boss.bodies.contains(&body) {
                return Some((before, boss));
            }
            before += boss.phases.len();
        }
        None
    }

    /// What the phases are called, in order. Empty when they aren't known.
    pub fn phases(&self) -> Vec<String> {
        let all = self.bosses.iter().flat_map(|(boss, phases)| {
            phases.phases.iter().map(move |phase| match boss {
                Some(boss) => {
                    let number = phase.name.strip_prefix("Phase ").unwrap_or(phase.name);
                    format!("{boss} {number}")
                }
                None => phase.name.to_owned(),
            })
        });
        all.collect()
    }

    /// The phase that someone's body, share of health and effects belong to, by its
    /// place in [`Self::phases`].
    pub fn phase(&self, param: u32, health: f32, effects: Vec<u32>) -> Option<usize> {
        let body = body(param)?;
        let (before, boss) = self.place(body)?;
        let seen = Seen {
            body,
            health,
            effects,
        };
        Some(before + boss.now(&seen))
    }

    /// The effects that tell phases apart.
    pub fn effects(&self) -> Vec<u32> {
        let all = self.bosses.iter().flat_map(|(_, boss)| boss.effects());
        all.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parameters are those of the maps.
    #[test]
    fn every_form_belongs_to_its_boss_and_its_phase() {
        const FIRE_GIANT: &str = "1252520800";
        let giant = cast(FIRE_GIANT);
        assert_eq!(giant.phases(), ["Phase 1", "Phase 1.5", "Phase 2"]);
        assert_eq!(giant.phase(47_600_050, 1., vec![]), Some(0));
        assert_eq!(giant.phase(47_600_050, 0.5, vec![12705]), Some(1));
        assert_eq!(giant.phase(47_601_050, 0.4, vec![]), Some(2));
        assert_eq!(giant.phase(21_300_534, 1., vec![]), None);

        let last = cast("19000800");
        assert_eq!(last.phases()[2..4], ["Radagon 3", "Elden Beast 1"]);
        assert_eq!(last.phase(22_000_078, 1., vec![18603]), Some(4));

        let messmer = cast("21010800");
        // A small serpent has no phase of its own.
        assert!(messmer.has(51_410_099) && !messmer.is_body(51_410_099));
        assert!(messmer.is_body(51_300_099));
        assert_eq!(messmer.phase(51_410_099, 1., vec![]), None);
        assert!(!cast("npc-1").has(1));
    }

    /// A body that is missing would leave its fight without phases, and one of another
    /// boss would take its attacks.
    #[test]
    fn every_body_with_a_phase_is_found_by_exactly_one_parameter() {
        for boss in BOSSES {
            for one in boss.bodies {
                let params = NPC_PARAMS.iter().filter(|(body, _)| body == one);
                let params: Vec<u32> = params.map(|(_, param)| *param).collect();
                assert_eq!(params.len(), 1, "{one}");
                assert_eq!(body(params[0]), Some(*one));
            }
        }
        let flags = bosses::BOSSES.iter().filter_map(|boss| boss.flags.first());
        let flags: Vec<u32> = flags.map(|flag| flag.0).collect();
        let rows = IN_A_ROW.iter().map(|(flag, _)| flag);
        let others = HELPERS.iter().chain(STAND_INS).map(|(flag, _)| flag);
        for flag in rows.chain(others) {
            assert!(flags.contains(flag), "{flag}");
        }
    }
}
