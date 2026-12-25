use {
    crate::{
        emevd, event,
        game_state::GAME_STATE,
        mem::*,
        offsets::{
            code_cave::CaveAddr,
            menu_man,
            module_offsets::{BasePointer, Function, Hook},
        },
        pointer_cache::ResolvedPtr,
        resources::{ASM, bosses::Boss, graces::Grace},
        utils::{dlc_check, player_loaded_check},
    },
    veyveytool_game::warp::{TemporaryHook, wait_until},
    veyveytool_memory::asm::{DWORD, QWORD},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER},
        slice_ops::*,
        sys::{
            call::Arg, install_hook, is_bit_set, sys_error::SysResult, write, write_args,
            write_bytes,
        },
    },
};

/// A second warp during a loading screen ends on the title screen.
fn ensure_not_loading() -> anyhow::Result<()> {
    anyhow::ensure!(!is_faded()?, "Wait for the loading screen to end");
    Ok(())
}

fn is_faded() -> SysResult<bool> {
    let fading = ResolvedPtr::MenuMan
        .get()
        .add_offset(menu_man::is_fading())?;
    is_bit_set(fading, menu_man::fade_bit_flags::IS_FADE_SCREEN)
}

pub fn warp_to_grace(grace_id: i64) -> anyhow::Result<()> {
    ensure_not_loading()?;
    let mut fun = ASM.get_function("warp_to_grace");

    fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
    fun.patch::<QWORD>("grace_id", grace_id);
    fun.patch::<POINTER>("fn_grace_warp", Function::GraceWarp);

    run_custom_function(fun)
}

pub async fn warp_to_block_id(
    block_id: i32,
    coords: [f32; 3],
    angle: f32,
    is_night: bool,
) -> anyhow::Result<()> {
    ensure_not_loading()?;
    let area = (block_id >> 24) & 0xff;
    let block = (block_id >> 16) & 0xff;
    let map = (block_id >> 8) & 0xff;
    let alt_no = block_id & 0xff;

    // Which of the map's entries to come out of; 0 is none in particular.
    write_args(CaveAddr::WarpEntry, &[0_i32])?;
    let args = [
        Arg::I32(area),
        Arg::I32(block),
        Arg::I32(map),
        Arg::I32(alt_no),
        Arg::Ptr(CaveAddr::WarpEntry.ptr()),
    ];

    run_game_function(Function::BlockWarp, &args)?;

    hook_warp_coord(coords, angle, is_night).await
}

/// Warps like [`warp_to_block_id`] and returns when the warp is over. The
/// caller may be on a runtime of its own, which can't wait inside itself.
pub fn warp_and_wait(block_id: i32, coords: [f32; 3], angle: f32) -> anyhow::Result<()> {
    let warp = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()?
            .block_on(warp_to_block_id(block_id, coords, angle, false))
    };
    std::thread::scope(|scope| scope.spawn(warp).join())
        .map_err(|_| anyhow::anyhow!("The warp panicked"))?
}

async fn hook_warp_coord(coords: [f32; 3], angle: f32, is_night: bool) -> anyhow::Result<()> {
    let mut target_coords: [u8; 16] = [0; 16];
    write_to_slice::<f32>(&mut target_coords, 0, coords[0])?;
    write_to_slice::<f32>(&mut target_coords, 4, coords[1])?;
    write_to_slice::<f32>(&mut target_coords, 8, coords[2])?;
    write_to_slice::<f32>(&mut target_coords, 12, 1.0_f32)?;

    write_bytes(CaveAddr::WarpCoords, &target_coords)?;
    write::<f32>(CaveAddr::WarpAngle.add(4), angle)?;

    let mut fun = ASM.get_function("warp_coord_angle_hook");
    let code_loc = CaveAddr::WarpCoordsHook;

    fun.patch_rel32("new_val", code_loc, CaveAddr::WarpCoords, 4)?;
    fun.patch::<DWORD>("property_offset", 0xaa0);
    fun.patch_rel32("hook_loc", code_loc, Hook::WarpCoordWrite.add(7), 4)?;
    let coords_hook = TemporaryHook::new(Hook::WarpCoordWrite, &COORD_HOOK_ORIGINAL, || {
        install_hook(&fun.bytes, code_loc, Hook::WarpCoordWrite, 7)
    })?;

    let mut fun = ASM.get_function("warp_coord_angle_hook");
    let code_loc = CaveAddr::WarpAngleHook;
    fun.patch_rel32("new_val", code_loc, CaveAddr::WarpAngle, 4)?;
    fun.patch::<DWORD>("property_offset", 0xab0);
    fun.patch_rel32("hook_loc", code_loc, Hook::WarpAngleWrite.add(7), 4)?;
    let angle_hook = TemporaryHook::new(Hook::WarpAngleWrite, &ANGLE_HOOK_ORIGINAL, || {
        install_hook(&fun.bytes, code_loc, Hook::WarpAngleWrite, 7)
    })?;

    wait_for_arrival().await?;
    if is_night {
        emevd::set_night()?;
    }
    coords_hook.remove()?;
    angle_hook.remove()?;
    Ok(())
}

const COORD_HOOK_ORIGINAL: [u8; 7] = [0x0f, 0x11, 0x80, 0xa0, 0x0a, 0x00, 0x00];
const ANGLE_HOOK_ORIGINAL: [u8; 7] = [0x0f, 0x11, 0x80, 0xb0, 0x0a, 0x00, 0x00];

/// Waits until the screen has faded out and in again. Nothing else looks at the
/// game meanwhile, so this has to notice that it loads another player.
pub(crate) async fn wait_for_arrival() -> anyhow::Result<()> {
    let is_faded = || {
        GAME_STATE.update();
        is_faded()
    };
    wait_until("The warp didn't start", is_faded).await?;
    wait_until("The game didn't finish loading", || {
        is_faded().map(|faded| !faded)
    })
    .await
}

impl Boss {
    pub async fn warp(&self) -> anyhow::Result<()> {
        player_loaded_check()?;
        if self.dlc {
            dlc_check()?;
        }
        if self.name == "Grafted Scion" && !event::get_event(10010801)? {
            warp_to_block_id(self.block_id, [-33.27, 21.37, -87.86], 2.92, self.is_night).await?;
        } else {
            warp_to_block_id(self.block_id, self.coords, self.angle, self.is_night).await?;
        }
        Ok(())
    }
}

impl Grace {
    pub fn warp(&self) -> anyhow::Result<()> {
        player_loaded_check()?;
        if self.dlc {
            dlc_check()?;
        }
        warp_to_grace(self.grace_entity_id)
    }
}
