use {
    crate::{
        game_state::{self, GAME_STATE},
        mem::run_game_function,
        offsets::{
            code_cave::CaveAddr,
            module_offsets::{Function, Hook},
        },
        resources::{
            ASM,
            bonfires::{BONFIRES, Bonfire},
            bosses::Boss,
        },
        utils::{dlc_check, player_loaded_check},
    },
    anyhow::Context as _,
    veyveytool_game::{
        position::Position,
        warp::{TemporaryHook, wait_until},
    },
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

/// The bonfire a warp into each map block comes from (from SilkySouls3).
const BLOCK_BONFIRES: &[(u32, u32)] = &[
    (0x2800_0000, 4001951),
    (0x1e00_0000, 3001950),
    (0x1e01_0000, 3011950),
    (0x2201_0000, 3411951),
    (0x1f00_0000, 3101954),
    (0x2100_0000, 3301956),
    (0x2300_0000, 3501953),
    (0x2600_0000, 3801956),
    (0x2500_0000, 3701957),
    (0x2700_0000, 3901950),
    (0x2000_0000, 3201950),
    (0x2900_0000, 4101950),
    (0x2d00_0000, 4501951),
    (0x3200_0000, 5001951),
    (0x3300_0000, 5101952),
    (0x3301_0000, 5111951),
];

fn bonfire_of(block: u32) -> Option<&'static Bonfire> {
    let (_, id) = BLOCK_BONFIRES.iter().find(|(known, _)| *known == block)?;
    BONFIRES.iter().find(|bonfire| bonfire.bonfire_id == *id)
}

/// What the bonfires call the area of a map block.
pub fn area(block: u32) -> Option<&'static str> {
    bonfire_of(block).map(|bonfire| bonfire.main_area)
}

/// Warps to a position in any area and returns when the warp is over. The
/// caller may be on a runtime of its own, which can't wait inside itself.
pub(crate) fn warp_and_wait(to: Position) -> anyhow::Result<()> {
    let bonfire = bonfire_of(to.block).context("There is no way into this area")?;
    dlc_check(bonfire.dlc)?;
    let warp = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(bonfire_warp_with_coords(
                bonfire.bonfire_id,
                to.at,
                to.angle,
            ))
    };
    std::thread::scope(|scope| scope.spawn(warp).join())
        .map_err(|_| anyhow::anyhow!("The warp panicked"))?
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
