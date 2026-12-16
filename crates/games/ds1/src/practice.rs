//! Enemy-hit practice modes and their frontend tick.
use {
    crate::{
        mem,
        offsets::{self, Offset},
    },
    veyveytool_game::toggle_command,
    veyveytool_memory::{attached, game_version::DarkSouls1Version, sys},
};
const MODE: u64 = 0x2500;
const ATTACKER: u64 = 0x2510;
const CODE: u64 = 0x2520;

fn set_mode(mask: u8, state: bool) -> anyhow::Result<()> {
    mem::with_cave(|cave| {
        let mode = sys::read::<u8>(cave + MODE)?;
        let new = if state { mode | mask } else { mode & !mask };
        let hook = Offset::PlayerHit.get()?;
        let code = cave + CODE;
        let original = match attached::version::<DarkSouls1Version>() {
            Some(DarkSouls1Version::Version1_0_1_0) => [0xe9, 0xd7, 0xb7, 0xec, 0x03],
            Some(DarkSouls1Version::Version1_0_1_1) => [0xe9, 0x4d, 0xf8, 0x81, 0x02],
            Some(DarkSouls1Version::Version1_0_1_2) => [0xe9, 0x76, 0x1e, 0xdf, 0x02],
            Some(DarkSouls1Version::Version1_0_3_0) => [0xe9, 0x7e, 0xe2, 0x15, 0x03],
            _ => [0x48, 0x89, 0x5c, 0x24, 8],
        };
        let mut bytes = include!("resources/PlayerHit.rs").to_vec();
        bytes[0x20..0x24].copy_from_slice(&(offsets::high(0x3e8) as u32).to_le_bytes());
        bytes[0x48..0x4c].copy_from_slice(&(offsets::low(0xc8) as u32).to_le_bytes());
        bytes[0xc7..0xcc].copy_from_slice(&original);
        // Only bit zero controls negation; bit one enables host-side healing.
        bytes[0x9e] = 0xf6;
        bytes[0x9f] = 0x05;
        bytes[0xa4] = 1;
        mem::relocate(
            &mut bytes,
            code,
            &[
                (4, 8, Offset::WorldChrMan.get()?),
                (0x9a, 0x9e, cave + ATTACKER),
                (0xa0, 0xa5, cave + MODE),
                (0xcd, 0xd1, hook + 5u64),
            ],
        )?;
        if original[0] == 0xe9 {
            let displacement = i32::from_le_bytes(original[1..5].try_into()?);
            let destination = mem::ptr((hook.address as i64 + 5 + displacement as i64) as u64);
            mem::relocate(&mut bytes, code, &[(0xc8, 0xcc, destination)])?;
        }
        mem::set_hook(code, hook, &original, &bytes, new != 0)?;
        sys::write(cave + MODE, new)?;
        if mask == 2 {
            sys::write(cave + ATTACKER, 0u64)?;
        }
        Ok(())
    })
}

fn is_mode(mask: u8) -> veyveytool_memory::sys::sys_error::SysResult<bool> {
    let cave = mem::read_cave().map_err(|_| sys::sys_error::SysError::NotAttached)?;
    Ok(sys::read::<u8>(cave + MODE)? & mask != 0)
}

toggle_command!(NegateEnemyHits { is:{is_mode(1)} set(state):{set_mode(1,state)} });
toggle_command!(HealEnemiesOnHit { is:{is_mode(2)} set(state):{set_mode(2,state)} });

/// Call serially with frontend polling (SilkySouls uses 64 ms). Returns whether healing was applied.
pub fn process_hits() -> anyhow::Result<bool> {
    let hit = mem::with_cave(|cave| {
        if sys::read::<u8>(cave + MODE)? & 2 == 0 {
            return Ok(false);
        }
        let hit = sys::read::<u64>(cave + ATTACKER)? != 0;
        if hit {
            sys::write(cave + ATTACKER, 0u64)?;
        }
        Ok(hit)
    })?;
    if !hit {
        return Ok(false);
    }
    heal_enemies()?;
    Ok(true)
}

pub fn heal_enemies() -> anyhow::Result<()> {
    let player = crate::player::pointer()?;
    for character in mem::characters()? {
        if character == player {
            continue;
        }
        let hp = sys::read::<i32>(character + offsets::high(0x3e8))?;
        if hp <= 0 {
            continue;
        }
        let max = sys::read::<i32>(character + offsets::high(0x3ec))?;
        let id = sys::read::<u32>(character + offsets::low(0xc8))?;
        let restore = if id == 535001 { max.min(480) } else { max };
        if hp < restore {
            sys::write(character + offsets::high(0x3e8), restore)?;
        }
    }
    Ok(())
}
