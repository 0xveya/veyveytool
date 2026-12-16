use {
    crate::{
        game_state,
        mem::run_custom_function,
        offsets::{
            code_cave::{hook_cave::HookCaveAddr, misc_cave::CaveAddr},
            module_offsets::{Function, Hook},
        },
        pointer_cache::ResolvedPtr,
        resources::{ASM, bonfires::Bonfire, bosses::Boss},
    },
    veyveytool_memory::asm::DWORD,
    std::time::Duration,
    veyveytool_memory::{
        address::{ChainReadExt, POINTER},
        sys::{install_hook_and_patch_return_offset, sys_error::SysResult, write},
    },
};

impl Bonfire {
    pub fn warp(&self) -> anyhow::Result<()> {
        bonfire_warp(self.id)
    }
}

impl Boss {
    pub async fn warp(&self) -> anyhow::Result<()> {
        bonfire_warp_with_coords_and_angle(self.bonfire_id, self.coords, self.angle).await
    }
}

async fn bonfire_warp_with_coords_and_angle(
    bonfire_id: u32,
    coords: [f32; 3],
    angle: f32,
) -> anyhow::Result<()> {
    write::<[f32; 3]>(CaveAddr::WarpCoords, coords)?;
    write::<[f32; 4]>(CaveAddr::WarpAngle, [0.0, angle, 0.0, 0.0])?;

    let mut coords_hook = ASM.get_function("warp_coords_angle");
    coords_hook.patch::<POINTER>("property_loc", CaveAddr::WarpCoords);
    coords_hook.patch::<DWORD>("physics_module_offset", 0x1e0);

    let mut angle_hook = ASM.get_function("warp_coords_angle");
    angle_hook.patch::<POINTER>("property_loc", CaveAddr::WarpAngle);
    angle_hook.patch::<DWORD>("physics_module_offset", 0x1d0);

    bonfire_warp(bonfire_id)?;

    while game_state::is_loaded() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    install_hook_and_patch_return_offset(
        coords_hook,
        HookCaveAddr::WarpCoords,
        Hook::WarpCoords,
        8,
    )?;
    install_hook_and_patch_return_offset(angle_hook, HookCaveAddr::WarpAngle, Hook::WarpAngle, 8)?;

    while is_loading_screen()? {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    write::<[u8; 8]>(
        Hook::WarpCoords,
        [0xc5, 0xf8, 0x29, 0x80, 0xe0, 0x01, 0x00, 0x00],
    )?;
    write::<[u8; 8]>(
        Hook::WarpAngle,
        [0xc5, 0xf8, 0x29, 0x80, 0xd0, 0x01, 0x00, 0x00],
    )?;

    Ok(())
}

fn bonfire_warp(bonfire_id: u32) -> anyhow::Result<()> {
    let mut fun = ASM.get_function("bonfire_warp");
    fun.patch::<DWORD>("id", bonfire_id);
    fun.patch::<POINTER>("fn_bonfire_warp", Function::BonfireWarp);
    run_custom_function(fun)
}

fn is_loading_screen() -> SysResult<bool> {
    ResolvedPtr::CsNowLoadingHelper
        .get()
        .add_offset(0x51)
        .read::<u8>()
        .map(|val| val == 0)
}
