//! Which phase the target is in, and putting it into another one.
use {
    crate::{
        chr_ins::ChrIns,
        emevd, player,
        resources::phases::BOSSES,
        target::{self, target},
    },
    veyveytool_game::{
        effects::ActiveEffect,
        phases::{self, Body, Choice, PhaseName},
        unit_command, value_command_set,
    },
    veyveytool_memory::sys::sys_error::SysResult,
};

/// The phases of the target, none if it isn't a boss that has some.
pub fn current() -> anyhow::Result<Vec<Choice>> {
    phases::choices(BOSSES, &mut body()?)
}

/// The target, without keeping others from reading it: a boss can take some
/// seconds to change.
fn body() -> SysResult<ChrIns> {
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
        Ok(self.entity_id()?)
    }

    fn other(&mut self, id: u32) -> anyhow::Result<Self> {
        Self::from_entity_id(id)
    }

    fn health(&mut self) -> anyhow::Result<(i32, i32)> {
        Ok((self.get_current_hp()?, self.get_max_hp()?))
    }

    fn set_health(&mut self, health: i32) -> anyhow::Result<()> {
        Ok(self.set_hp(health)?)
    }

    fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        self.active_effects()
    }

    fn add_effect(&mut self, id: u32) -> anyhow::Result<()> {
        self.set_speffect(id)
    }

    fn clear_effect(&mut self, id: u32) -> anyhow::Result<()> {
        self.remove_speffect(id)
    }

    fn play(&mut self, animation: u32) -> anyhow::Result<()> {
        self.force_animation_playback(animation, false, false, false)
    }

    fn cool_down(&mut self, animation: u32) -> anyhow::Result<()> {
        self.add_cool_time(animation)
    }

    fn shoot(&mut self, point: i32, behavior: i32) -> anyhow::Result<()> {
        emevd::shoot_bullet(self.entity_id()?, point, behavior)
    }

    fn aim(&mut self) -> anyhow::Result<()> {
        target::unlock()?;
        Ok(Self::new(self.base).set_as_target()?)
    }

    fn animation(&mut self) -> anyhow::Result<i32> {
        Ok(self.get_current_animation()?)
    }

    fn distance(&mut self) -> anyhow::Result<f32> {
        Ok(self.get_distance(&mut *player::player()?)?)
    }

    fn last_act(&mut self) -> anyhow::Result<u8> {
        Ok(self.get_last_act()?)
    }

    fn set_last_act(&mut self, act: u8) -> anyhow::Result<()> {
        Ok(ChrIns::set_last_act(self, act)?)
    }

    fn repeat_act(&mut self, act: u8) -> anyhow::Result<()> {
        Ok(ChrIns::repeat_act(self, act)?)
    }
}

#[cfg(test)]
mod tests {
    use {super::BOSSES, veyveytool_game::phases::mistakes};

    #[test]
    fn the_table_is_right() {
        assert_eq!(mistakes(BOSSES), Vec::<String>::new());
    }
}
