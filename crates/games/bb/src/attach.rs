use {
    crate::{player, target},
    std::time::Duration,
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

    if !matches!(attached::game(), Ok(Game::Bloodborne)) {
        return Ok(());
    }

    log_failed("Follow the target", target::install_target_hook());
    apply_attach_entries(&BLOODBORNE_ATTACH_ENTRIES)?;
    Ok(())
}

macro_rules! impl_attach_field_bool {
    ($struct_name:ident, $module_name:ident) => {
        veyveytool_game::impl_attach_field_bool!($struct_name, $module_name, bloodborne);
    };
}

impl_attach_field_bool!(NoDeath, player);

#[linkme::distributed_slice]
static BLOODBORNE_ATTACH_ENTRIES: [&'static dyn AttachEntry];
