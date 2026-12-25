use {
    crate::{
        game_state::{self, GAME_STATE},
        mem::run_game_function,
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{Function, Hook},
        },
        resources::{ASM, bonfires::Bonfire, bosses::Boss},
        utils::{dlc_check, player_loaded_check},
    },
    veyveytool_game::warp::{TemporaryHook, wait_until},
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::{POINTER, Pointer},
        sys::{call::Arg, install_hook, write},
    },
};

fn bonfire_warp(bonfire_id: u32) -> anyhow::Result<()> {
    player_loaded_check()?;

    let dark_cemetary = if matches!(bonfire_id, 4001953 | 4001954) {
        10
    } else {
        0
    };

    let args = [
        Arg::Ptr(Pointer::default()),
        Arg::U32(bonfire_id),
        Arg::U32(dark_cemetary),
    ];

    run_game_function(Function::BonfireWarp, &args)
}

async fn bonfire_warp_with_coords(
    bonfire_id: u32,
    coords: [f32; 3],
    angle: f32,
) -> anyhow::Result<()> {
    bonfire_warp(bonfire_id)?;

    let [x, y, z] = coords;
    let coords = [x, y, z, 1.0];
    write::<[f32; 4]>(CaveAddr::WarpCoords, coords)?;

    let angle = [0.0, angle, 0.0, 0.0];
    write::<[f32; 4]>(CaveAddr::WarpAngle, angle)?;

    let mut coords_hook = ASM.get_function("warp_hook");
    coords_hook.patch::<POINTER>("property_loc", CaveAddr::WarpCoords);
    coords_hook.patch::<DWORD>("property_offset", 0xa40);

    let mut angle_hook = ASM.get_function("warp_hook");
    angle_hook.patch::<POINTER>("property_loc", CaveAddr::WarpAngle);
    angle_hook.patch::<DWORD>("property_offset", 0xa50);

    // Nothing else looks at the game meanwhile, so this has to notice that it
    // loads another player.
    wait_until("The warp didn't start", || {
        GAME_STATE.update();
        Ok(matches!(game_state::loaded(), Ok(false)))
    })
    .await?;

    let coords_hook = TemporaryHook::new(
        Hook::WarpCoords,
        &[0x66, 0x0f, 0x7f, 0x80, 0x40, 0x0a, 0x00, 0x00],
        || {
            install_hook(
                &coords_hook.bytes,
                CaveAddr::WarpCoordsHook,
                Hook::WarpCoords,
                8,
            )
        },
    )?;
    let angle_hook = TemporaryHook::new(
        Hook::WarpAngle,
        &[0x66, 0x0f, 0x7f, 0x80, 0x50, 0x0a, 0x00, 0x00],
        || {
            install_hook(
                &angle_hook.bytes,
                CaveAddr::WarpAngleHook,
                Hook::WarpAngle,
                8,
            )
        },
    )?;

    wait_until("The game didn't finish loading", || {
        GAME_STATE.update();
        Ok(game_state::is_loaded())
    })
    .await?;

    coords_hook.remove()?;
    angle_hook.remove()?;
    Ok(())
}

impl Bonfire {
    pub fn warp(&self) -> anyhow::Result<()> {
        dlc_check(self.dlc)?;
        bonfire_warp(self.bonfire_id)
    }
}

impl Boss {
    pub async fn warp(&self) -> anyhow::Result<()> {
        dlc_check(self.dlc)?;
        bonfire_warp_with_coords(self.bonfire_id, self.coords, self.angle).await
    }
}
