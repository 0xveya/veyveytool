use {
    crate::player,
    veyveytool_memory::{address::Pointer, sys::sys_error::SysResult},
};

#[derive(Clone, Copy)]
pub struct TalkCommand {
    pub name: &'static str,
    pub command_id: i32,
    pub params: &'static [i32],
    pub handle: Option<fn() -> SysResult<Pointer>>,
    pub dlc: bool,
}

pub static MENUS: &[TalkCommand] =
    &veyveytool_game_macros::table!(TalkCommand, "src/resources/menus.tsv");

pub static SHOPS: &[TalkCommand] =
    &veyveytool_game_macros::table!(TalkCommand, "src/resources/shops.tsv");
