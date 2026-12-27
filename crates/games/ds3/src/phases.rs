//! Which phase the target is in, and putting it into another one.
use {
    crate::{
        chr_ins::ChrIns,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        resources::phases::BOSSES,
        target::target,
        utils::player_loaded_check,
    },
    veyveytool_game::{
        effects::ActiveEffect,
        phases::{self, Body, Choice, PhaseName},
        unit_command, value_command_set,
    },
    veyveytool_memory::sys::{sys_error::SysResult, write_address},
};

/// The phases of the target, none if it isn't a boss that has some.
pub fn current() -> anyhow::Result<Vec<Choice>> {
    phases::choices(BOSSES, &mut body()?)
}

/// The target, without keeping others from reading it: a boss can take some
/// seconds to change.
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
        Ok(self.event_id()?)
    }

    fn other(&mut self, id: u32) -> anyhow::Result<Self> {
        Self::from_event_id(id)
    }

    fn health(&mut self) -> anyhow::Result<(i32, i32)> {
        Ok((self.get_hp()?, self.get_max_hp()?))
    }

    fn set_health(&mut self, health: i32) -> anyhow::Result<()> {
        Ok(self.set_hp(health)?)
    }

    fn effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        self.active_effects()
    }

    fn add_effect(&mut self, id: u32) -> anyhow::Result<()> {
        self.change_effect(Function::ApplySpEffect, id)
    }

    fn clear_effect(&mut self, id: u32) -> anyhow::Result<()> {
        self.change_effect(Function::FindAndRemoveSpEffect, id)
    }

    fn play(&mut self, animation: u32) -> anyhow::Result<()> {
        Ok(self.play_animation(animation.try_into()?)?)
    }

    fn set_number(&mut self, index: u8, value: f32) -> anyhow::Result<()> {
        Ok(ChrIns::set_number(self, index, value)?)
    }

    fn aim(&mut self) -> anyhow::Result<()> {
        // The target is read from there again on the next update.
        Ok(write_address(CaveAddr::SavedTargetPointer, self.base)?)
    }

    fn animation(&mut self) -> anyhow::Result<i32> {
        Ok(ChrIns::animation(self)?)
    }

    fn last_act(&mut self) -> anyhow::Result<u8> {
        Ok(ChrIns::last_act(self)?)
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
    use {
        super::*,
        crate::resources::phases::CINDER,
        veyveytool_game::phases::{Boss, Seen},
    };

    fn cinder(effects: &[u32]) -> Vec<Choice> {
        let seen = Seen {
            body: CINDER,
            health: 1.,
            effects: effects.to_vec(),
        };
        Boss::find(BOSSES, CINDER).unwrap().choices(&seen)
    }

    #[test]
    fn the_table_is_right() {
        assert_eq!(phases::mistakes(BOSSES), Vec::<String>::new());
    }

    #[test]
    fn cinder_changes_between_his_forms_until_gwyn() {
        let forms = ["Sword", "Lance", "Curved sword", "Staff"];
        for (effects, form) in [&[][..], &[5404], &[5405], &[5407]].into_iter().zip(forms) {
            for choice in cinder(effects) {
                assert_eq!(choice.now, choice.name == form, "{choice:?}");
                assert_eq!(choice.can_force, !choice.now, "{choice:?}");
            }
        }
        let gwyn = cinder(&[5408]);
        assert!(gwyn.iter().all(|choice| !choice.can_force));
        assert!(gwyn.last().unwrap().now);
    }
}
