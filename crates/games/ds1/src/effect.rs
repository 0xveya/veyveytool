//! The special effects of a character, found in the running game.
use {
    crate::{mem, offsets, script},
    veyveytool_game::{
        effects::{self, ActiveEffect, Layout},
        value_command_set,
    },
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::sys_error::SysResult,
    },
};

const LAYOUT: Layout = Layout {
    id: 0x30,
    next: 0x40,
    time_left: 0,
    duration: 4,
};

/// What a character has, newest last as the game keeps them. Some come and go
/// all the time, like by a bonfire, and move none of the others this way.
pub fn active(character: Pointer) -> anyhow::Result<Vec<ActiveEffect>> {
    let owner = mem::non_null(Ok(character).read_ptr(offsets::low(0x278)))?;
    let mut found = Vec::new();
    effects::any::<0x48>(Ok(owner).read_ptr(8)?, &LAYOUT, |effect| {
        found.push(effect);
        false
    })?;
    Ok(found)
}

/// What scripts call the player.
const PLAYER: i32 = 10000;

/// Has the game change an effect of the player like its own scripts do.
fn change(command: u32, id: u32) -> anyhow::Result<()> {
    let id = i32::try_from(id)?;
    let args = [PLAYER, id].map(i32::to_le_bytes).concat();
    script::emevd(2004, command, &args)?;
    Ok(())
}

value_command_set!(ApplyEffect, u32 {
    set(id): { change(8, id) }
});

value_command_set!(RemoveEffect, u32 {
    set(id): { change(21, id) }
});
