//! Boss-specific practice switches from TarnishedTool: Rykard without his
//! mega attack, and the Divine Beast Dancing Lion's phases.

use {
    crate::{
        chr_ins::ChrIns, emevd::force_animation_playback, scanned, utils::player_loaded_check,
    },
    veyveytool_game::{toggle_command, unit_command},
    veyveytool_memory::asm::DWORD,
};

toggle_command!(RykardNoMega (display = "Rykard: No Mega Attack") {
    is: { scanned::RYKARD_NO_MEGA.is() }
    set(state): { scanned::RYKARD_NO_MEGA.set(state) }
});

/// One of the two Divine Beast Dancing Lion fights.
struct Lion {
    entity: u32,
    npc_param: u32,
}

const LION: Lion = Lion {
    entity: 20_000_800,
    npc_param: 52_100_088,
};
const LION_MINIBOSS: Lion = Lion {
    entity: 2_046_460_800,
    npc_param: 52_100_094,
};

/// Phase change cooldown, a 15 s effect that stops the triple phase attack in
/// the lightning phase, and "phase 2 active".
const LOCK_EFFECTS: [u32; 3] = [20_011_216, 20_011_237, 20_011_245];
/// Effects removed again on unlock ("phase 2 active" stays).
const UNLOCK_EFFECTS: [u32; 2] = [20_011_216, 20_011_237];

const LIGHTNING: u32 = 20_002;
const DEATHBLIGHT: u32 = 20_003;
const FROST: u32 = 20_004;
const WIND: u32 = 20_006;

fn locked_lion() -> anyhow::Result<Option<u32>> {
    if !scanned::LION_COOLDOWN_LOCK.is()? {
        return Ok(None);
    }
    Ok(Some(scanned::lion_locked_param()?))
}

fn clear_effects(lion: &Lion) -> anyhow::Result<()> {
    if let Ok(mut chr) = ChrIns::from_entity_id(lion.entity) {
        let mut result = Ok(());
        for effect in UNLOCK_EFFECTS {
            result = result.and(chr.remove_speffect(effect));
        }
        return result;
    }
    Ok(())
}

fn lock(lion: &Lion, on: bool) -> anyhow::Result<()> {
    player_loaded_check()?;
    if on {
        // Only one Lion can be locked; the other one is released first.
        for other in [&LION, &LION_MINIBOSS] {
            if other.npc_param != lion.npc_param && locked_lion()? == Some(other.npc_param) {
                clear_effects(other)?;
            }
        }
        // Find the Lion before touching code, so an unloaded fight changes nothing.
        let mut chr = ChrIns::from_entity_id(lion.entity)?;
        scanned::LION_COOLDOWN_LOCK.install(|fun, _| {
            fun.patch::<DWORD>("npc_param", lion.npc_param);
            Ok(())
        })?;
        for effect in LOCK_EFFECTS {
            if let Err(error) = chr.set_speffect(effect) {
                let undone = scanned::LION_COOLDOWN_LOCK
                    .set(false)
                    .and(clear_effects(lion));
                return Err(match undone {
                    Ok(()) => error,
                    Err(undo) => error.context(format!("Couldn't undo the lock: {undo:#}")),
                });
            }
        }
    } else {
        // The hook is shared; leave it if it holds the other Lion.
        if locked_lion()? == Some(lion.npc_param) {
            scanned::LION_COOLDOWN_LOCK.set(false)?;
        }
        clear_effects(lion)?;
    }
    Ok(())
}

toggle_command!(LionPhaseLock (display = "Lion: Lock Phase") {
    is: { Ok(locked_lion().ok().flatten() == Some(LION.npc_param)) }
    set(state): { lock(&LION, state) }
});

toggle_command!(LionMinibossPhaseLock (display = "Lion Miniboss: Lock Phase") {
    is: { Ok(locked_lion().ok().flatten() == Some(LION_MINIBOSS.npc_param)) }
    set(state): { lock(&LION_MINIBOSS, state) }
});

fn force(lion: &Lion, animation: u32) -> anyhow::Result<()> {
    player_loaded_check()?;
    force_animation_playback(lion.entity, animation, false, false, false)
}

unit_command!(LionLightning (display = "Lion: Lightning Phase") { force(&LION, LIGHTNING) });
unit_command!(LionFrost (display = "Lion: Frost Phase") { force(&LION, FROST) });
unit_command!(LionWind (display = "Lion: Wind Phase") { force(&LION, WIND) });
unit_command!(LionMinibossDeathblight (display = "Lion Miniboss: Deathblight Phase") {
    force(&LION_MINIBOSS, DEATHBLIGHT)
});
unit_command!(LionMinibossFrost (display = "Lion Miniboss: Frost Phase") {
    force(&LION_MINIBOSS, FROST)
});
unit_command!(LionMinibossWind (display = "Lion Miniboss: Wind Phase") {
    force(&LION_MINIBOSS, WIND)
});
