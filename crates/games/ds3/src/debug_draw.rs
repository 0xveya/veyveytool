//! What the game can draw for its developers. Most of it only shows while the
//! drawing itself is on, which it is as long as something needs it.
use {
    crate::{
        offsets::module_offsets::{BasePointer, Data, Patch},
        utils::found,
    },
    veyveytool_game::{code_switch::NumberSwitch, toggle_command},
    veyveytool_memory::{
        address::Pointer,
        sys::{read, read_pointer, sys_error::SysResult, write},
    },
};

const DRAWING: NumberSwitch = NumberSwitch {
    opcode: &[0x80, 0x78],
    at: &[3],
    original: 0,
    changed: 1,
};

#[derive(Clone, Copy, strum::EnumIter)]
enum Drawn {
    Hitboxes,
    LowHit,
    HighHit,
    Ragdolls,
    Events,
    NavigationRoute,
    Targeting,
}

impl Drawn {
    fn flag(self) -> SysResult<Pointer> {
        let data = |data, offset: u64| Ok(found(data, "Drawing")? + offset);
        let object = |object, offset: u64| Ok(read_pointer(found(object, "Drawing")?)? + offset);
        match self {
            Self::Hitboxes => object(BasePointer::DamageMan, 0x30),
            Self::LowHit => data(Data::HitFlags, 0),
            Self::HighHit => data(Data::HitFlags, 1),
            Self::Ragdolls => data(Data::HitFlags, 3),
            Self::Events => object(BasePointer::SprjDbgEvent, 0xa8),
            Self::NavigationRoute => data(Data::DrawNavigationPath, 0),
            Self::Targeting => data(Data::AiTargetingFlags, 4),
        }
    }

    fn is_on(self) -> SysResult<bool> {
        read::<u8>(self.flag()?).map(|on| on != 0)
    }

    fn set(self, state: bool) -> anyhow::Result<()> {
        let flag = self.flag()?;
        let site = found(Patch::DbgDrawFlag, "Drawing")?;
        if state {
            // First, since it fails where the code is another.
            DRAWING.set(site, true)?;
        }
        match self {
            // Its height and its width.
            Self::Targeting => write(flag, [u8::from(state); 2])?,
            _ => write(flag, u8::from(state))?,
        }
        let is_needed = <Self as strum::IntoEnumIterator>::iter()
            .any(|other| other.is_on().unwrap_or_default());
        DRAWING.set(site, is_needed)
    }
}

toggle_command!(DrawHitboxes {
    is: { Drawn::Hitboxes.is_on() }
    set(state): { Drawn::Hitboxes.set(state) }
});

toggle_command!(DrawLowHit {
    is: { Drawn::LowHit.is_on() }
    set(state): { Drawn::LowHit.set(state) }
});

toggle_command!(DrawHighHit {
    is: { Drawn::HighHit.is_on() }
    set(state): { Drawn::HighHit.set(state) }
});

toggle_command!(DrawRagdolls {
    is: { Drawn::Ragdolls.is_on() }
    set(state): { Drawn::Ragdolls.set(state) }
});

toggle_command!(DrawEvents {
    is: { Drawn::Events.is_on() }
    set(state): { Drawn::Events.set(state) }
});

toggle_command!(DrawNavigationRoute {
    is: { Drawn::NavigationRoute.is_on() }
    set(state): { Drawn::NavigationRoute.set(state) }
});

toggle_command!(AllTargetingView (display = "Targeting View (All Enemies)") {
    is: { Drawn::Targeting.is_on() }
    set(state): { Drawn::Targeting.set(state) }
});
