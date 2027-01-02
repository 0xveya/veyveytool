use {
    crate::{player, target, utility},
    std::time::Duration,
    veyveytool_game::command::ToggleCommand,
    veyveytool_game::config::attach::{AttachEntry, apply_attach_entries},
    veyveytool_memory::{appdata::log_failed, attached, game_version::Game},
};

pub async fn attach() -> anyhow::Result<()> {
    attach_with_options(None).await
}

/// Apply Elden Ring's `NoLogo` patch as soon as `.text` is unpacked (`74 53` -> `90 90`).
pub fn try_skip_logos_early() -> bool {
    if !matches!(attached::game(), Ok(Game::EldenRing)) {
        return false;
    }
    let Ok(bytes) =
        veyveytool_memory::sys::read::<[u8; 2]>(crate::offsets::module_offsets::Patch::NoLogo)
    else {
        return false;
    };
    if bytes == [0x90, 0x90] {
        return true;
    }
    if bytes != [0x74, 0x53] {
        return false;
    }
    utility::DisableLogos.set(true).is_ok()
}

pub async fn attach_with_options(skip_logos: Option<bool>) -> anyhow::Result<()> {
    crate::init();

    let want_skip = skip_logos.unwrap_or_else(|| {
        veyveytool_game::config::attach::read_config()
            .elden_ring
            .DisableLogos
    });
    if want_skip {
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !try_skip_logos_early() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    let time_to_wait = 5.0 - attached::uptime();

    if time_to_wait > 0.1 {
        tokio::time::sleep(Duration::from_secs_f64(time_to_wait)).await;
    }

    if !matches!(attached::game(), Ok(Game::EldenRing)) {
        return Ok(());
    }

    target::SaveTargetHook.set(true)?;
    if let Some(skip) = skip_logos {
        let entries: Vec<_> = ELDEN_RING_ATTACH_ENTRIES
            .iter()
            .copied()
            .filter(|entry| entry.name() != AttachEntry::name(&DisableLogos))
            .collect();
        if skip && !try_skip_logos_early() {
            log_failed("Skip the logos", Err("the code for them wasn't found"));
        }
        apply_attach_entries(&entries)?;
    } else {
        apply_attach_entries(&ELDEN_RING_ATTACH_ENTRIES)?;
    }
    Ok(())
}

macro_rules! impl_attach_field_bool {
    ($struct_name:ident, $module_name:ident) => {
        veyveytool_game::impl_attach_field_bool!($struct_name, $module_name, elden_ring);
    };
}

macro_rules! impl_attach_field_option {
    ($struct_name:ident, $module_name:ident, $t:ty) => {
        veyveytool_game::impl_attach_field_option!($struct_name, $module_name, elden_ring, $t);
    };
}

impl_attach_field_bool!(NoDeath, player);
impl_attach_field_bool!(NoDamage, player);
impl_attach_field_bool!(InfinitePoise, player);
impl_attach_field_bool!(OneShot, player);
impl_attach_field_bool!(RuneArc, player);
impl_attach_field_bool!(SetRfbsOnLoad, player);
impl_attach_field_bool!(NoRuneLossOnDeath, player);
impl_attach_field_bool!(NoTimePassOnDeath, player);
impl_attach_field_bool!(Hidden, player);
impl_attach_field_bool!(Silent, player);
impl_attach_field_bool!(InfiniteStamina, player);
impl_attach_field_bool!(InfiniteFp, player);
impl_attach_field_bool!(InfiniteConsumables, player);
impl_attach_field_bool!(InfiniteArrows, player);
impl_attach_field_bool!(TorrentAnywhere, player);
impl_attach_field_bool!(TorrentNoDeath, player);
impl_attach_field_option!(FpsCap, utility, f32);
impl_attach_field_option!(GameSpeed, utility, f32);
impl_attach_field_bool!(DisableLogos, utility);
impl_attach_field_bool!(MuteMusic, utility);
impl_attach_field_bool!(DisableAreaWelcomeMessage, utility);
impl_attach_field_bool!(StutterFix, utility);
impl_attach_field_bool!(EffectsFpsFix, utility);
impl_attach_field_bool!(FastDialogue, utility);
impl_attach_field_bool!(NoMenuDelay, utility);
impl_attach_field_bool!(HideMelina, utility);
impl_attach_field_bool!(DisableAchievements, utility);
impl_attach_field_bool!(MapInCombat, utility);
impl_attach_field_bool!(TravelInDungeons, utility);
impl_attach_field_bool!(DrawHitboxes, utility);
impl_attach_field_bool!(ShowAllGraces, utility);
impl_attach_field_bool!(ShowAllMaps, utility);
impl_attach_field_bool!(DisableRoll, utility);
impl_attach_field_bool!(DisableJump, utility);
impl_attach_field_bool!(DisableBackstep, utility);

#[linkme::distributed_slice]
static ELDEN_RING_ATTACH_ENTRIES: [&'static dyn AttachEntry];
