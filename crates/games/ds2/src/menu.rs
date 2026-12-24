use {
    crate::{
        mem::*,
        offsets::{code_cave::CaveAddr, game_manager_imp, module_offsets::Function},
        pointer_cache::ResolvedPtr,
        resources::menus::{MenuType, Shop, Trade},
        utils::player_loaded_check,
    },
    std::sync::{Mutex, MutexGuard, PoisonError},
    veyveytool_memory::{
        address::Address,
        appdata::log_failed,
        attached::{self, is_32},
        sys::{
            call::{Arg, Convention},
            ensure_no_late_call,
            sys_error::SysResult,
            write, write_address, write_args,
        },
    },
};

pub fn open_shop(shop: Shop) -> anyhow::Result<()> {
    let shop = shop as u32;
    write_args(CaveAddr::NpcTalkArgs.add(0x4), &[shop, shop + 999])?;
    open_menu(MenuType::Shop)
}

pub fn open_trade(trade: Trade) -> anyhow::Result<()> {
    let trade = trade as u32;
    write_args(CaveAddr::NpcTalkArgs.add(0x14), &[trade])?;
    write_args(CaveAddr::NpcTalkArgs.add(0x2c), &[trade + 999])?;
    open_menu(MenuType::Trading)
}

pub fn open_menu(menu_type: MenuType) -> anyhow::Result<()> {
    player_loaded_check()?;

    let args_loc = CaveAddr::OpenMenuArgs.ptr();
    let npc_args_loc = CaveAddr::NpcTalkArgs.ptr();

    ensure_no_late_call()?;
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

    // The game counts these, so a second menu must not add to it.
    let is_first = *opened() != Some(attached::generation());
    if is_first {
        set_menu_open_chr_state(true)?;
        *opened() = Some(attached::generation());
    }
    let result = run_game_function(Function::OpenMenu, &args, Convention::Thiscall);
    if result.is_err() && is_first {
        close_state();
    }
    result
}

/// The game, by its attachment, that has a menu open that we opened.
fn opened() -> MutexGuard<'static, Option<u64>> {
    static OPENED: Mutex<Option<u64>> = Mutex::new(None);
    OPENED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets the character act again once the menu we opened is closed.
pub(crate) fn update() {
    // While that can't be read, the menu may well be open.
    if opened().is_some() && matches!(is_menu_open(), Ok(false)) {
        close_state();
    }
}

fn close_state() {
    let mut opened = opened();
    // Another game has nothing of ours open.
    if *opened == Some(attached::generation()) {
        let left = set_menu_open_chr_state(false);
        if left.is_err() {
            // The next update tries again; the character can't act until then.
            log_failed("Leave the menu", left);
            return;
        }
    }
    *opened = None;
}

pub fn is_menu_open() -> SysResult<bool> {
    game_manager_imp::fe_item_select_menu_chain().is_complete()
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
