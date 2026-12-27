//! Which phase the target is in, and putting it into another one.
//!
//! Untested, and nothing here is from the game itself: the health is from guides
//! that say around when a boss changes. Where they disagree it's the lowest one,
//! so the boss changes whoever is right.
use {
    crate::{chr_ins::ChrIns, mem::player_loaded_check, target::target},
    veyveytool_game::{
        effects::ActiveEffect,
        phases::{self, Body, Boss, Choice, Phase, PhaseName, Step::*, To::*},
        unit_command, value_command_set,
    },
    veyveytool_memory::sys::sys_error::SysResult,
};

const BLOOD_STARVED_BEAST: u32 = 2090;
/// Father Gascoigne, and the beast he turns into.
const GASCOIGNE: [u32; 3] = [2710, 2711, 2712];
const GASCOIGNE_BEAST: u32 = 2720;
const LAURENCE: u32 = 4500;
const LUDWIG: u32 = 4510;

const P1: Phase = Phase::new("Phase 1");
const P2: Phase = Phase::new("Phase 2").assumed();
const P3: Phase = Phase::new("Phase 3").assumed();

/// The phases of the bosses, by model.
static BOSSES: &[Boss] = &[
    Boss {
        bodies: &[BLOOD_STARVED_BEAST],
        phases: &[
            P1,
            P2.below(0.5).by(&[Health(Share(0.5))]),
            P3.below(0.25).by(&[Health(Share(0.25))]),
        ],
    },
    Boss {
        bodies: &[GASCOIGNE[0], GASCOIGNE[1], GASCOIGNE[2], GASCOIGNE_BEAST],
        phases: &[
            P1,
            P2.below(0.75).by(&[Health(Share(0.75))]),
            P3.body(&[GASCOIGNE_BEAST]).by(&[Health(Share(0.5))]),
        ],
    },
    Boss {
        bodies: &[LAURENCE],
        phases: &[P1, P2.below(0.7).by(&[Health(Share(0.7))])],
    },
    Boss {
        bodies: &[LUDWIG],
        phases: &[P1, P2.below(0.5).by(&[Health(Share(0.5))])],
    },
];

/// The phases of the target, none if it isn't a boss that has some.
pub fn current() -> anyhow::Result<Vec<Choice>> {
    phases::choices(BOSSES, &mut body()?)
}

/// The target's body, on its own so that nobody has to wait for the target
/// while the steps are done.
fn body() -> anyhow::Result<ChrIns> {
    player_loaded_check()?;
    Ok(ChrIns::new(target()?.base))
}

unit_command!(NextPhase (cli_name = "target-next-phase") {
    phases::next(BOSSES, &mut body()?)
});

value_command_set!(ForcePhase, PhaseName (cli_name = "target-phase") {
    set(name): { phases::force(BOSSES, &mut body()?, &name) }
});

impl Body for ChrIns {
    fn id(&mut self) -> anyhow::Result<u32> {
        Ok(self.chr_id()?)
    }

    fn other(&mut self, id: u32) -> anyhow::Result<Self> {
        anyhow::bail!("Finding {id} can't be done in this game")
    }

    fn health(&mut self) -> anyhow::Result<(i32, i32)> {
        Ok((self.get_hp()?, self.max_hp()?))
    }

    fn set_health(&mut self, health: i32) -> anyhow::Result<()> {
        Ok(self.set_hp(health)?)
    }

    /// No table asks for one, and nobody knows where the game keeps them.
    fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_table_is_right() {
        assert_eq!(super::phases::mistakes(super::BOSSES), Vec::<String>::new());
    }
}
