//! Module RVAs from SilkySouls (Shilkey), see ../resources/LICENSE.SilkySouls.
use veyveytool_memory::{
    address::Pointer,
    attached,
    game_version::{DarkSouls1Version, Game},
    sys::sys_error::{SysError, SysResult},
};

#[derive(Clone, Copy)]
pub(crate) enum Offset {
    DrawSoundView,
    DrawEvent,
    DrawPlanEntity,
    EndTargetScene,
    BeginTargetScene,
    AllocateMemory,
    FinalizeEntry,
    SetTag,
    DrawCommand,
    Draw,
    HgDraw,
    DamageManager,
    WarpAngle,
    WarpCoords,
    MatrixVectorProduct,
    GetXMovement,
    GetYMovement,
    DbgMapWalkPadVtable,
    PadMan,
    NoClipUpdateCoords,
    NoClipControllerL2,
    NoClipControllerR2,
    NoClipKeyboard,
    NoClipInAirTimer,
    ItemDialogManager,
    WorldChrMan,
    DebugFlags,
    GameDataMan,
    GameMan,
    MenuMan,
    EventMan,
    EventFlagMan,
    DebugEventMan,
    SoloParamMan,
    FieldArea,
    Warp,
    ItemGet,
    ItemDialog,
    LevelUp,
    SetEvent,
    GetEvent,
    RestoreCasts,
    InfiniteDurability,
    NoRoll,
    NoBackstep,
    Quitout,
    LockedTarget,
    WorldAiMan,
    EmkSystem,
    PlayerHit,
    WarpHomePose,
    EnemyVtable,
    LuaCompare,
    LuaSwitch,
    BattleActivate,
    InventoryIndex,
    ExecuteEmevd,
    EventConstructor,
    TalkConstructor,
    TalkParameter,
    ExecuteTalk,
    FourKingsGenerator,
}

impl Offset {
    pub fn get(self) -> SysResult<Pointer> {
        crate::mem::ensure_game()?;
        let version = attached::version::<DarkSouls1Version>().ok_or(SysError::NotAttached)?;
        let index = match version {
            DarkSouls1Version::Version1_0_1_0 => 0,
            DarkSouls1Version::Version1_0_1_1 => 1,
            DarkSouls1Version::Version1_0_1_2 => 2,
            DarkSouls1Version::Version1_0_3_0 => 3,
            DarkSouls1Version::Version1_0_3_1 => 4,
        };
        let rvas = match self {
            Self::DrawSoundView => [0x618309, 0x618069, 0x61b559, 0x622289, 0x624b89],
            Self::DrawEvent => [0x491707, 0x4914b7, 0x4949e7, 0x49b6b7, 0x49c1b7],
            Self::DrawPlanEntity => [0x168a558, 0x16180f0, 0x169c098, 0x16aa6f0, 0x160ea80],
            Self::EndTargetScene => [0x1687820, 0x1617098, 0x1699930, 0x16aac80, 0x160da40],
            Self::BeginTargetScene => [0x16878a8, 0x1617c60, 0x1699a08, 0x16aadb8, 0x160e5f0],
            Self::AllocateMemory => [0xf89b60, 0xf899e0, 0xcb8bf0, 0xcc0230, 0xcc3e10],
            Self::FinalizeEntry => [0x11a47c0, 0x11a4640, 0x11a8f80, 0x11b01e0, 0x11b36b0],
            Self::SetTag => [0x11a4820, 0x11a46a0, 0x11a8fe0, 0x11b0240, 0x11b3710],
            Self::DrawCommand => [0x11af785, 0x11af745, 0x11b3f45, 0x11bb2f5, 0x11be7b5],
            Self::Draw => [0x2c4c14, 0x2c4914, 0x2c7e34, 0x2cd384, 0x2cee84],
            Self::HgDraw => [0x1bde5c0, 0x1b6e5a0, 0x1bf1d08, 0x1c04ed8, 0x1b68ec8],
            Self::DamageManager => [0x1cf0a40, 0x1c80a30, 0x1d041d0, 0x1d173c0, 0x1c7a050],
            Self::WarpAngle => [0x2bf58a, 0x2bf28a, 0x2c277a, 0x2c735a, 0x2c8e5a],
            Self::WarpCoords => [0x2bf54a, 0x2bf24a, 0x2c273a, 0x2c731a, 0x2c8e1a],
            Self::MatrixVectorProduct => [0x93ca0, 0x93990, 0x93e80, 0x93e50, 0x93a30],
            Self::GetXMovement => [0x19a6f0, 0x19a3f0, 0x19d790, 0x1a1e60, 0x1a3750],
            Self::GetYMovement => [0x19a6a0, 0x19a3a0, 0x19d740, 0x1a1e10, 0x1a3700],
            Self::DbgMapWalkPadVtable => [0x12cdf58, 0x12cde80, 0x12d3118, 0x12da5b8, 0x12de530],
            Self::PadMan => [0x1ce0570, 0x1c70550, 0x1cf3cd0, 0x1d06eb0, 0x1c6aea0],
            Self::NoClipUpdateCoords => [0x2b22e6, 0x2b1fe6, 0x2b5436, 0x2b9a76, 0x2bb576],
            Self::NoClipControllerL2 => [0xc8f0a0, 0xc8ef20, 0xc94b40, 0xc9c0f0, 0xc9fcd0],
            Self::NoClipControllerR2 => [0xc8f0ca, 0xc8ef4a, 0xc94b6a, 0xc9c11a, 0xc9fcfa],
            Self::NoClipKeyboard => [0xc8fac1, 0xc8f941, 0xc95561, 0xc9cb11, 0xca06f1],
            Self::NoClipInAirTimer => [0x2b1e56, 0x2b1b56, 0x2b4fa6, 0x2b95e6, 0x2bb0e6],
            Self::ItemDialogManager => [0x1cffbd8, 0x1c8fbc8, 0x1d13358, 0x1d26578, 0x1c891a8],
            Self::WorldChrMan => [0x1cee830, 0x1c7e820, 0x1d01fc0, 0x1d151b0, 0x1c77e50],
            Self::DebugFlags => [0x1cee849, 0x1c7e839, 0x1d01fd9, 0x1d151c9, 0x1c77e59],
            Self::GameDataMan => [0x1d00f50, 0x1c90f40, 0x1d146e0, 0x1d278f0, 0x1c8a530],
            Self::GameMan => [0x1cea4b8, 0x1c7a4a8, 0x1cfdc48, 0x1d10e18, 0x1c74e08],
            Self::MenuMan => [0x1cff7c8, 0x1c8f7b8, 0x1d12f48, 0x1d26168, 0x1c88d98],
            Self::EventMan => [0x1cf1bb0, 0x1c81b80, 0x1d05320, 0x1d18530, 0x1c7b1b0],
            Self::EventFlagMan => [0x1cf2fd0, 0x1c82fc0, 0x1d06760, 0x1d19950, 0x1c7c5f0],
            Self::DebugEventMan => [0x1cf20b8, 0x1c820a8, 0x1d05848, 0x1d18a38, 0x1c7b6d8],
            Self::SoloParamMan => [0x1cf49e0, 0x1c849d0, 0x1d08170, 0x1d1b360, 0x1c7e000],
            Self::FieldArea => [0x1cf0a48, 0x1c80a38, 0x1d041d8, 0x1d173c8, 0x1c7a058],
            Self::Warp => [0x47bd60, 0x47bb10, 0x47f040, 0x485ce0, 0x4867e0],
            Self::ItemGet => [0x738420, 0x738250, 0x73d670, 0x744d00, 0x7479e0],
            Self::ItemDialog => [0x719af0, 0x7198b0, 0x71ecb0, 0x725fb0, 0x728c90],
            Self::LevelUp => [0x689920, 0x689680, 0x68e6e0, 0x695890, 0x6981a0],
            Self::SetEvent => [0x4e7490, 0x4e7240, 0x4ea770, 0x4f1470, 0x4f22b0],
            Self::GetEvent => [0x4e75b0, 0x4e7360, 0x4ea890, 0x4f1590, 0x4f23d0],
            Self::RestoreCasts => [0x743b90, 0x7439c0, 0x748de0, 0x750470, 0x753190],
            Self::InfiniteDurability => [0x73f1b0, 0x73efe0, 0x744400, 0x74ba90, 0x74e770],
            Self::NoRoll => [0x39011f, 0x38fe1f, 0x39334f, 0x39984f, 0x398e4f],
            Self::NoBackstep => [0x39021e, 0x38ff1e, 0x39344e, 0x39994e, 0x398f4e],
            Self::Quitout => [0x7f35b5, 0x7f3435, 0x7f9055, 0x7fec85, 0x8035a5],
            Self::LockedTarget => [0x316eb5, 0x316bb5, 0x31a0d5, 0x320075, 0x3222c5],
            Self::WorldAiMan => [0x1cf8ef8, 0x1c88ee8, 0x1d0c688, 0x1d1f878, 0x1c82508],
            Self::EmkSystem => [0x1d01740, 0x1c91730, 0x1d14f10, 0x1d28130, 0x1c8adc0],
            Self::PlayerHit => [0x31d640, 0x31d340, 0x320860, 0x35b0c0, 0x395221],
            Self::WarpHomePose => [0, 0, 0, 0x47f708, 0x480208],
            Self::EnemyVtable => [0, 0, 0, 0x131f3b8, 0x1322e68],
            Self::LuaCompare => [0x106786a, 0x10676ea, 0xdccfda, 0xdd44da, 0xdd80ba],
            Self::LuaSwitch => [0x106691f, 0x106679f, 0xdcc08f, 0xdd358f, 0xdd716f],
            Self::BattleActivate => [0x105b750, 0x105b5d0, 0xdc0ec0, 0xdc83c0, 0xdcbfa0],
            Self::InventoryIndex => [0x73a390, 0x73a1c0, 0x73f5e0, 0x746c70, 0x749950],
            Self::ExecuteEmevd => [0x7be910, 0x7be790, 0x7c4000, 0x7c9890, 0x7cdce0],
            Self::EventConstructor => [0x7c4ba0, 0x7c4a20, 0x7ca290, 0x7cfb20, 0x7d3f70],
            Self::TalkConstructor => [0xcd5650, 0xcd54d0, 0xe9b410, 0xea28a0, 0xea6480],
            Self::TalkParameter => [0xcd5750, 0xcd55d0, 0xe9b510, 0xea29a0, 0xea6580],
            Self::ExecuteTalk => [0x4d0940, 0x4d06f0, 0x4d3c20, 0x4da920, 0x4db340],
            Self::FourKingsGenerator => [0x36a0d0, 0x369dd0, 0x36d2f0, 0x3737b0, 0x372e70],
        };
        if rvas[index] == 0 {
            return Err(SysError::UnsupportedFeature {
                feature: "DSR boss home pose",
            });
        }
        Ok(Pointer::new(
            attached::module_base() + rvas[index],
            Some(Game::DarkSouls1),
        ))
    }
}

pub(crate) fn old_layout() -> bool {
    matches!(
        attached::version::<DarkSouls1Version>(),
        Some(
            DarkSouls1Version::Version1_0_1_0
                | DarkSouls1Version::Version1_0_1_1
                | DarkSouls1Version::Version1_0_1_2
        )
    )
}

pub(crate) fn low(offset: u64) -> u64 {
    offset - if old_layout() { 0x20 } else { 0 }
}
pub(crate) fn high(offset: u64) -> u64 {
    offset - if old_layout() { 0x10 } else { 0 }
}
pub(crate) fn game_man_shift() -> u64 {
    if matches!(
        attached::version::<DarkSouls1Version>(),
        Some(DarkSouls1Version::Version1_0_1_0 | DarkSouls1Version::Version1_0_1_1)
    ) {
        0x10
    } else {
        0
    }
}
