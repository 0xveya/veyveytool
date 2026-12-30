use {
    crate::{player, target, utility},
    std::time::Duration,
    veyveytool_game::command::ToggleCommand,
    veyveytool_game::config::attach::{AttachEntry, apply_attach_entries},
    veyveytool_memory::{
        appdata::log_failed,
        attached::{self},
        game_version::Game,
    },
};

pub async fn attach() -> anyhow::Result<()> {
    attach_with_options(None).await
}

/// Apply DS3's logo-skip patch as soon as `.text` is unpacked (original call
/// opcode `0xe8`, or already patched `0x48`).
pub fn try_skip_logos_early() -> bool {
    if !matches!(attached::game(), Ok(Game::DarkSouls3)) {
        return false;
    }
    let Ok(first) =
        veyveytool_memory::sys::read::<u8>(crate::offsets::module_offsets::Patch::DisableLogos)
    else {
        return false;
    };
    if first == 0x48 {
        return true;
    }
    if first != 0xe8 {
        return false;
    }
    utility::disable_logos().is_ok()
}

pub async fn attach_with_options(skip_logos: Option<bool>) -> anyhow::Result<()> {
    crate::init();

    if skip_logos != Some(false) {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !try_skip_logos_early() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    }

    let time_to_wait = 5.0 - attached::uptime();

    if time_to_wait > 0.1 {
        tokio::time::sleep(Duration::from_secs_f64(time_to_wait)).await;
    }

    if !matches!(attached::game(), Ok(Game::DarkSouls3)) {
        return Ok(());
    }

    if skip_logos != Some(false) {
        log_failed("Skip the logos", utility::disable_logos());
    }

    target::SaveTargetHook.set(true)?;
    apply_attach_entries(&DARK_SOULS_3_ATTACH_ENTRIES)?;
    Ok(())
}

macro_rules! impl_attach_field_bool {
    ($struct_name:ident, $module_name:ident) => {
        veyveytool_game::impl_attach_field_bool!($struct_name, $module_name, dark_souls_3);
    };
}

macro_rules! impl_attach_field_option {
    ($struct_name:ident, $module_name:ident, $t:ty) => {
        veyveytool_game::impl_attach_field_option!($struct_name, $module_name, dark_souls_3, $t);
    };
}

impl_attach_field_bool!(NoDeath, player);
impl_attach_field_bool!(NoDamage, player);
impl_attach_field_bool!(NoHit, player);
impl_attach_field_bool!(InfinitePoise, player);
impl_attach_field_bool!(OneShot, player);
impl_attach_field_bool!(Hidden, player);
impl_attach_field_bool!(Silent, player);
impl_attach_field_bool!(InfiniteStamina, player);
impl_attach_field_bool!(InfiniteFp, player);
impl_attach_field_bool!(InfiniteConsumables, player);
impl_attach_field_bool!(InfiniteArrows, player);
impl_attach_field_bool!(InfiniteDurability, player);
impl_attach_field_bool!(DisableRoll, utility);
impl_attach_field_bool!(GuaranteedDrop, utility);
impl_attach_field_option!(FpsCap, utility, f32);
impl_attach_field_option!(GameSpeed, utility, f32);
impl_attach_field_bool!(AccessFullShops, utility);
impl_attach_field_bool!(StutterFix, utility);

#[linkme::distributed_slice]
static DARK_SOULS_3_ATTACH_ENTRIES: [&'static dyn AttachEntry];
