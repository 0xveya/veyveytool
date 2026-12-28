//! Which phase the target is in, and putting it into another one.
use {
    crate::{chr_ctrl::ChrCtrl, target::target, utils::player_loaded_check},
    veyveytool_game::{
        effects::ActiveEffect,
        phases::{self, Body, Boss, Choice, Phase, PhaseName, Step::*, To::*},
        unit_command, value_command_set,
    },
    veyveytool_memory::sys::sys_error::SysResult,
};

const SMELTER_DEMON: u32 = 3050;
const PURSUER: u32 = 3180;
const THE_ROTTEN: u32 = 3260;
const THRONE_DEFENDER: u32 = 3320;
const VELSTADT: u32 = 3330;
const THRONE_WATCHER: u32 = 3340;
const COVETOUS_DEMON: u32 = 5000;
const LOOKING_GLASS_KNIGHT: u32 = 5040;
const DARKLURKER: u32 = 5061;
const DEMON_OF_SONG: u32 = 6020;
const FREJA: u32 = 6030;
const OLD_IRON_KING: u32 = 6070;
const DRAGONRIDER: u32 = 6110;
const EXECUTIONERS_CHARIOT: u32 = 6191;
const OLD_DRAGONSLAYER: u32 = 6250;
const LOST_SINNER: u32 = 6260;
const NASHANDRA: u32 = 6270;
const FUME_KNIGHT: u32 = 6750;
const SIR_ALONNE: u32 = 6800;
const SINH: u32 = 6810;
const ELANA: u32 = 6820;
const BURNT_IVORY_KING: u32 = 6900;
const ALDIA: u32 = 6920;

/// The state machines compare these numbers with the health in percent, as was
/// seen with the Fume Knight. Nobody has watched the others in the game.
const P1: Phase = Phase::new("Phase 1");
const P2: Phase = Phase::new("Phase 2").assumed();
const P3: Phase = Phase::new("Phase 3").assumed();
const SEEN_P2: Phase = Phase::new("Phase 2");
const SEEN_P3: Phase = Phase::new("Phase 3");

/// The phases of the bosses, by model. The game asks for less than a round
/// number.
static BOSSES: &[Boss] = &[
    boss(&[SMELTER_DEMON], AT_85_AND_65),
    boss(&[PURSUER], AT_80),
    boss(&[THE_ROTTEN], AT_50),
    boss(&[THRONE_DEFENDER], AT_50),
    boss(&[THRONE_WATCHER], AT_50),
    boss(&[VELSTADT], AT_60),
    boss(&[COVETOUS_DEMON], AT_50),
    boss(&[LOOKING_GLASS_KNIGHT], AT_70_AND_40),
    boss(&[DARKLURKER], AT_50),
    boss(&[DEMON_OF_SONG], AT_50),
    boss(&[FREJA], AT_50),
    boss(&[OLD_IRON_KING], AT_50),
    boss(&[DRAGONRIDER], AT_50),
    boss(&[EXECUTIONERS_CHARIOT], AT_30),
    boss(&[OLD_DRAGONSLAYER], AT_50),
    boss(&[LOST_SINNER], AT_70_AND_50),
    boss(&[NASHANDRA], AT_65),
    boss(&[FUME_KNIGHT], FUME_PHASES),
    boss(&[SIR_ALONNE], AT_60),
    boss(&[SINH], AT_50),
    boss(&[ELANA], AT_75_AND_50),
    boss(&[BURNT_IVORY_KING], AT_50),
    boss(&[ALDIA], AT_40),
];

const fn boss(bodies: &'static [u32], phases: &'static [Phase]) -> Boss {
    Boss { bodies, phases }
}

macro_rules! at {
    ($phase:ident, $share:literal) => {
        $phase.below($share).by(&[Health(Share($share))])
    };
}

const AT_80: &[Phase] = &[P1, at!(P2, 0.799)];
const AT_65: &[Phase] = &[P1, at!(P2, 0.649)];
const AT_60: &[Phase] = &[P1, at!(P2, 0.599)];
const AT_50: &[Phase] = &[P1, at!(P2, 0.499)];
const AT_40: &[Phase] = &[P1, at!(P2, 0.399)];
const AT_30: &[Phase] = &[P1, at!(P2, 0.299)];
const AT_85_AND_65: &[Phase] = &[P1, at!(P2, 0.849), at!(P3, 0.649)];
const AT_75_AND_50: &[Phase] = &[P1, at!(P2, 0.749), at!(P3, 0.499)];
const AT_70_AND_50: &[Phase] = &[P1, at!(P2, 0.699), at!(P3, 0.499)];
const AT_70_AND_40: &[Phase] = &[P1, at!(P2, 0.699), at!(P3, 0.399)];
const FUME_PHASES: &[Phase] = &[P1, at!(SEEN_P2, 0.599), at!(SEEN_P3, 0.399)];

/// The phases of the target, none if it isn't a boss that has some.
pub fn current() -> anyhow::Result<Vec<Choice>> {
    phases::choices(BOSSES, &mut body()?)
}

fn body() -> anyhow::Result<ChrCtrl> {
    player_loaded_check()?;
    Ok(ChrCtrl::new(target()?.base))
}

unit_command!(NextPhase (cli_name = "target-next-phase") {
    phases::next(BOSSES, &mut body()?)
});

value_command_set!(ForcePhase, PhaseName (cli_name = "target-phase") {
    set(name): { phases::force(BOSSES, &mut body()?, &name) }
});

impl Body for ChrCtrl {
    fn id(&mut self) -> anyhow::Result<u32> {
        Ok(self.chr_id()?.try_into()?)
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
