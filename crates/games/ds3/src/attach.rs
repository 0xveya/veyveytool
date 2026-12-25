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
    crate::init();

    let time_to_wait = 5.0 - attached::uptime();

    if time_to_wait > 0.1 {
        tokio::time::sleep(Duration::from_secs_f64(time_to_wait)).await;
    }

    if !matches!(attached::game(), Ok(Game::DarkSouls3)) {
        return Ok(());
    }

    log_failed("Skip the logos", utility::disable_logos());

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
