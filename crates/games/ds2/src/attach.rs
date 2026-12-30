use {
    crate::{enemy, event, player, target, utility},
    std::time::Duration,
    veyveytool_game::command::ToggleCommand,
    veyveytool_game::config::attach::{AttachEntry, apply_attach_entries},
    veyveytool_memory::{
        attached::{self},
        game_version::Game,
    },
};

pub async fn attach() -> anyhow::Result<()> {
    attach_with_options(None).await
}

/// Apply the DS2 logo-skip byte as soon as game memory is readable.
pub fn try_skip_logos_early() -> bool {
    if !matches!(attached::game(), Ok(Game::DarkSouls2)) {
        return false;
    }
    utility::enable_skip_logos().is_ok()
}

pub async fn attach_with_options(skip_logos: Option<bool>) -> anyhow::Result<()> {
    crate::init();

    if skip_logos != Some(false) {
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while !try_skip_logos_early() && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    }

    let time_to_wait = 6.0 - attached::uptime();

    if time_to_wait > 0.1 {
        tokio::time::sleep(Duration::from_secs_f64(time_to_wait)).await;
    }

    if !matches!(attached::game(), Ok(Game::DarkSouls2)) {
        return Ok(());
    }

    target::SaveTargetHook.set(true)?;
    enemy::install_act_logger_hook()?;

    apply_attach_entries(&DARK_SOULS_2_ATTACH_ENTRIES)?;
    Ok(())
}

macro_rules! impl_attach_field_bool {
    ($struct_name:ident, $module_name:ident) => {
        veyveytool_game::impl_attach_field_bool!($struct_name, $module_name, dark_souls_2);
    };
}

impl_attach_field_bool!(NoDeath, player);
impl_attach_field_bool!(NoDamage, player);
impl_attach_field_bool!(InfinitePoise, player);
impl_attach_field_bool!(InfiniteStamina, player);
impl_attach_field_bool!(InfiniteDurability, player);
impl_attach_field_bool!(InfiniteConsumables, player);
impl_attach_field_bool!(NoHollowing, player);
impl_attach_field_bool!(NoSoulLoss, player);
impl_attach_field_bool!(Hidden, player);
impl_attach_field_bool!(Silent, player);
impl_attach_field_bool!(NoHit, player);
impl_attach_field_bool!(OneShot, player);
impl_attach_field_bool!(InfiniteCasts, player);
impl_attach_field_bool!(NoSoulGain, player);
impl_attach_field_bool!(NoSoulMemoryGain, player);
impl_attach_field_bool!(GuaranteedDrop, utility);
impl_attach_field_bool!(SkipCredits, utility);
impl_attach_field_bool!(FastQuitout, utility);
impl_attach_field_bool!(DisableRoll, utility);
impl_attach_field_bool!(DisableBackstep, utility);
impl_attach_field_bool!(NoBabyJumps, utility);
impl_attach_field_bool!(DisableDoubleClick, utility);
impl_attach_field_bool!(SkipIvoryKingGauntlet, event);
impl_attach_field_bool!(DisableLoyceKnights, event);
impl_attach_field_bool!(StartEventLogger, event);

#[linkme::distributed_slice]
static DARK_SOULS_2_ATTACH_ENTRIES: [&'static dyn AttachEntry];
