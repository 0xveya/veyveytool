//! Which phase the target is in, and putting it into another one.
use {
    crate::{
        effect, mem,
        offsets::{high, low},
        target,
    },
    anyhow::Context as _,
    veyveytool_game::{
        effects::ActiveEffect,
        phases::{self, Body, Boss, Choice, Phase, PhaseName, Step::*, To::*},
        unit_command, value_command_set,
    },
    veyveytool_memory::{
        address::Pointer,
        sys::{self, sys_error::SysResult},
    },
};

/// The first Bell Gargoyle. The second one joins it.
const GARGOYLE: u32 = 535000;
const PINWHEEL: u32 = 332000;
const SIF: u32 = 521000;
const GAPING_DRAGON: u32 = 526000;
const CENTIPEDE: u32 = 520000;
const MANUS: u32 = 450000;
const ORNSTEIN: u32 = 527000;
const SUPER_ORNSTEIN: u32 = 527100;
const SMOUGH: u32 = 236000;
const SUPER_SMOUGH: u32 = 236001;

const P1: Phase = Phase::new("Phase 1");
const P2: Phase = Phase::new("Phase 2");

/// The phases of the bosses, by the row of their parameters. The health is from
/// the battle scripts and events of the game. That the rows have the numbers of
/// the scripts was seen with Sif, Ornstein and Smough.
static BOSSES: &[Boss] = &[
    Boss {
        bodies: &[GARGOYLE],
        phases: &[P1, P2.below(0.6).by(&[Health(Share(0.6))]).assumed()],
    },
    Boss {
        bodies: &[PINWHEEL],
        phases: &[P1, P2.below(0.3).by(&[Health(Share(0.3))]).assumed()],
    },
    Boss {
        bodies: &[SIF],
        phases: &[
            P1,
            // His script only says what he does when he is hurt. That it begins
            // here was seen in the game.
            P2.effects(&[5401]).by(&[Health(Share(0.1))]),
        ],
    },
    Boss {
        bodies: &[GAPING_DRAGON],
        phases: &[P1, P2.below(0.6).by(&[Health(Share(0.6))]).assumed()],
    },
    Boss {
        bodies: &[CENTIPEDE],
        phases: &[P1, P2.below(0.5).by(&[Health(Share(0.5))]).assumed()],
    },
    Boss {
        bodies: &[MANUS],
        phases: &[P1, P2.below(0.6).by(&[Health(Share(0.6))]).assumed()],
    },
    // The target takes the power of the other one.
    Boss {
        bodies: &[ORNSTEIN, SMOUGH, SUPER_ORNSTEIN, SUPER_SMOUGH],
        phases: &[
            P1.body(&[ORNSTEIN, SMOUGH]),
            P2.body(&[SUPER_ORNSTEIN, SUPER_SMOUGH])
                .from(ORNSTEIN, &[At(SMOUGH, &[Health(Points(0))])])
                .from(SMOUGH, &[At(ORNSTEIN, &[Health(Points(0))])]),
        ],
    },
];

/// The phases of the target, none if it isn't a boss that has some.
pub fn current() -> anyhow::Result<Vec<Choice>> {
    phases::choices(BOSSES, &mut target()?)
}

unit_command!(NextPhase (cli_name = "target-next-phase") {
    phases::next(BOSSES, &mut target()?)
});

value_command_set!(ForcePhase, PhaseName (cli_name = "target-phase") {
    set(name): { phases::force(BOSSES, &mut target()?, &name) }
});

struct Chr(Pointer);

fn target() -> anyhow::Result<Chr> {
    target::pointer().map(Chr).context("Target not found")
}

impl Body for Chr {
    fn id(&mut self) -> anyhow::Result<u32> {
        Ok(sys::read(self.0 + low(0xc8))?)
    }

    fn other(&mut self, id: u32) -> anyhow::Result<Self> {
        mem::characters()?
            .into_iter()
            .map(Self)
            .find_map(|mut chr| (chr.id().ok()? == id).then_some(chr))
            .with_context(|| format!("Character {id} is not loaded"))
    }

    fn health(&mut self) -> anyhow::Result<(i32, i32)> {
        let [now, max] = sys::read::<[i32; 2]>(self.0 + high(0x3e8))?;
        Ok((now, max))
    }

    fn set_health(&mut self, health: i32) -> anyhow::Result<()> {
        Ok(sys::write(self.0 + high(0x3e8), health)?)
    }

    fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        effect::active(self.0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_table_is_right() {
        assert_eq!(super::phases::mistakes(super::BOSSES), Vec::<String>::new());
    }
}
