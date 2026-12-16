use veyveytool_game_macros::base_address;

#[base_address]
pub enum BasePointer {
    WorldChrMan,
    WorldChrManDbg,
    GameMan,
    GameDataMan,
    LockTgtMan,
    CsNowLoadingHelper,
    SprjEventFlagMan,
}

#[base_address]
pub enum Function {
    BonfireWarp,
    LevelUp,
    SetEvent,
}

#[base_address]
pub enum Hook {
    PlayerNoDeath,
    LockedTargetPointer,
    Trampoline,
    WarpCoords,
    WarpAngle,
}

#[base_address]
pub enum Patch {
    SetVialCount,
}

#[base_address]
pub enum Data {
    ChrDbgFlags,
}

// #[base_address]
// pub enum ExternalFunctionPointer {
// }

mod r#struct {
    #[derive(Debug)]
    pub struct ModuleOffsets {
        pub trampoline: u64,
        pub world_chr_man: u64,
        pub world_chr_man_dbg: u64,
        pub game_data_man: u64,
        pub cs_now_loading_helper: u64,
        pub lock_tgt_man: u64,
        pub chr_dbg_flags: u64,
        pub set_vial_count: u64,
        pub player_no_death: u64,
        pub locked_target_pointer: u64,
        pub warp_coords: u64,
        pub warp_angle: u64,
        pub bonfire_warp: u64,
        pub level_up: u64,
        pub game_man: u64,
        pub sprj_event_flag_man: u64,
        pub set_event: u64,
    }

    const OFFSETS_1_09: ModuleOffsets = ModuleOffsets {
        trampoline: 0x2018d21,
        world_chr_man: 0x553e878,
        world_chr_man_dbg: 0x553e880,
        cs_now_loading_helper: 0x553e8b8,
        game_data_man: 0x553b130,
        lock_tgt_man: 0x553e860,
        chr_dbg_flags: 0x553e888,
        set_vial_count: 0x14d9559,
        player_no_death: 0x1a0d470,
        locked_target_pointer: 0x1890e2c,
        warp_coords: 0x1939d11,
        warp_angle: 0x1939df4,
        bonfire_warp: 0x13cdf30,
        level_up: 0x1c13d00,
        game_man: 0x5556678,
        sprj_event_flag_man: 0x553b100,
        set_event: 0x13cfcc0,
    };

    pub(super) fn module_offsets() -> &'static ModuleOffsets {
        &OFFSETS_1_09
    }
}
