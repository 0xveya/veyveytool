use {
    crate::{
        mem::*,
        offsets::{code_cave::CaveAddr, game_manager_imp, module_offsets::Function},
        pointer_cache::ResolvedPtr,
        resources::menus::{MenuType, Shop, Trade},
        utils::player_loaded_check,
    },
    std::time::Duration,
    veyveytool_memory::{
        address::Address,
        attached::is_32,
        sys::{
            call::{Arg, Convention},
            write, write_address,
        },
    },
};

pub fn open_shop(shop: Shop) -> anyhow::Result<()> {
    write::<u32>(CaveAddr::NpcTalkArgs.add(0x4), shop as u32)?;
    write::<u32>(CaveAddr::NpcTalkArgs.add(0x8), shop as u32 + 999)?;
    open_menu(MenuType::Shop)
}

pub fn open_trade(trade: Trade) -> anyhow::Result<()> {
    write::<u32>(CaveAddr::NpcTalkArgs.add(0x14), trade as u32)?;
    write::<u32>(CaveAddr::NpcTalkArgs.add(0x2c), trade as u32 + 999)?;
    open_menu(MenuType::Trading)
}

pub fn open_menu(menu_type: MenuType) -> anyhow::Result<()> {
    player_loaded_check()?;

    let args_loc = CaveAddr::OpenMenuArgs.ptr();
    let npc_args_loc = CaveAddr::NpcTalkArgs.ptr();

    write_address(args_loc, npc_args_loc)?;
    if is_32() {
        write::<u8>(args_loc + 0x4, menu_type as u8)?;
        write::<u32>(args_loc + 0x20, 0x1)?;
    } else {
        write::<u8>(args_loc + 0x8, menu_type as u8)?;
        write::<u64>(args_loc + 0x28, 0x1)?;
    }

    let args = [
        Arg::Ptr(ResolvedPtr::WindowManager.get()?),
        Arg::Ptr(args_loc.ptr()),
        Arg::Ptr(CaveAddr::NpcPos.ptr()),
    ];

    set_menu_open_chr_state(true)?;
    run_game_function(Function::OpenMenu, &args, Convention::Thiscall)?;

    tokio::spawn(async {
        while is_menu_open() {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        set_menu_open_chr_state(false)
    });
    Ok(())
}

pub fn is_menu_open() -> bool {
    game_manager_imp::fe_item_select_menu_chain()
        .follow_pointers()
        .is_ok()
}

fn set_menu_open_chr_state(state: bool) -> anyhow::Result<()> {
    const MENU_OPEN: u32 = 0x11;
    let args = [
        Arg::Ptr(ResolvedPtr::DlBackAllocator.get()?),
        Arg::U32(MENU_OPEN),
        Arg::U8(state as u8),
    ];

    run_game_function(Function::MenuChrState, &args, Convention::Thiscall)
}
