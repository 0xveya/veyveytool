#[veyveytool_game_macros::code_cave(x86 = 0x1250000, x64 = 0x1800000)]
pub enum CaveAddr {
    SavedTargetPointer = 0x10, // u64
    ForceActChrAi = 0x18,      // u64
    ForceActId = 0x20,         // i32
    ForceActFlag = 0x24,       // u8
    SavedActBuffer = 0x25,     // 0x50

    ItemArgs = 0x100,       // 0x24
    ItemSpawnStack = 0x130, // 0x300

    WarpRequestStruct = 0x430,     // 0x40
    CreditsModifyOnceFlag = 0x470, // u8
    OpenMenuArgs = 0x480,          // 0x30
    NpcTalkArgs = 0x4b0,           // 0x30
    NpcPos = 0x4e0,                // 0x20

    LevelUpBuffer = 0x500, // 0x100
    NegativeFlag = 0x600,  // u8

    EzStateParams = 0x610, // [i32; 3]

    SpEffectStruct = 0x650, // 0x10

    DisableAllExceptTarget = 0x6ff, // u8
    DisabledEnemies = 0x700,        // 0x104

    HitMemory = 0x810, // u64

    StateHandlerFlags = 0xf00, // 0x100
    // Hooks
    InfinitePoiseHook = 0x1030, // 0x2C
    SaveTargetHook = 0x1060,    // 0x2D
    CreditsSkipHook = 0x1090,   // 0x2A
    FasterMenuHook = 0x10c0,    // 0x1A
    EventLogHook = 0x10e0,      // 0x41
    IvorySkipHook = 0x1130,     // 0xC1
    IvoryKnightsHook = 0x1210,  // 0x24
    TargetActHook = 0x1240,     // 0x98
    DisableAiHook = 0x1340,     // asm

    CameraDelta = 0x1400, // asm
    CameraSpeed = 0x1420, // f32

    KeepHealthHook = 0x1430,  // asm
    DamageDealtHook = 0x14e0, // asm
    DropCountHook = 0x1530,   // asm
    JumpSpeedHook = 0x1550,   // asm

    RunThreadAsm = 0x2001, // 0x60

    DllPath = 0x3000,        // 0x208
    DllInjectCode = 0x3210,  // 0x22
    CustomFunction = 0x3250, // 0x500

    EventLogWriteIdx = 0x3750, // i32
    EventLogBuffer = 0x3754,   // 0x1000
}

#[cfg(test)]
mod tests {
    use {
        super::CaveAddr::{self, *},
        crate::resources::{SCHOLAR_ASM, VANILLA_ASM},
        veyveytool_game::cave::{self, Extent, bytes, value},
    };

    /// Data slots with the most bytes the code writes there.
    const DATA: &[(CaveAddr, Extent)] = &[
        (SavedTargetPointer, bytes(0x8)),
        (ForceActChrAi, bytes(0x8)),
        (ForceActId, bytes(0x4)),
        (ForceActFlag, bytes(0x1)),
        (SavedActBuffer, bytes(0x50)),
        (ItemArgs, value::<crate::item::ItemArgs>()),
        (ItemSpawnStack, bytes(0x300)),
        (WarpRequestStruct, value::<crate::travel::WarpRequest>()),
        (CreditsModifyOnceFlag, bytes(0x1)),
        (OpenMenuArgs, bytes(0x30)),
        (NpcTalkArgs, bytes(0x30)),
        (NpcPos, bytes(0x20)),
        (LevelUpBuffer, bytes(0x100)),
        (NegativeFlag, bytes(0x1)),
        (EzStateParams, bytes(0xc)),
        (SpEffectStruct, value::<crate::speffect::SpEffect>()),
        (DisableAllExceptTarget, bytes(0x1)),
        (DisabledEnemies, bytes(0x104)),
        (HitMemory, bytes(0x8)),
        (StateHandlerFlags, bytes(0x100)),
        (CameraSpeed, bytes(0x4)),
        (DllPath, bytes(0x208)),
        (CustomFunction, cave::custom_function()),
        (EventLogWriteIdx, bytes(0x4)),
        (EventLogBuffer, bytes(0x1000)),
    ];

    /// Hook slots with the template that is copied there.
    const HOOKS: &[(CaveAddr, &str)] = &[
        (KeepHealthHook, "keep_health"),
        (DamageDealtHook, "one_shot"),
        (DropCountHook, "drop_count"),
        (JumpSpeedHook, "jump_speed"),
        (InfinitePoiseHook, "infinite_poise_hook"),
        (SaveTargetHook, "save_target_hook"),
        (CreditsSkipHook, "credits_skip"),
        (FasterMenuHook, "faster_menu"),
        (EventLogHook, "event_log"),
        (IvorySkipHook, "ivory_skip"),
        (IvoryKnightsHook, "ivory_knights"),
        (TargetActHook, "target_action_hook"),
        (DisableAiHook, "disable_ai_hook"),
        (CameraDelta, "camera_delta"),
    ];

    /// The longer of the Scholar and vanilla builds of `asm`.
    fn template_len(asm: &str) -> u64 {
        [&SCHOLAR_ASM, &VANILLA_ASM]
            .into_iter()
            .flat_map(|folder| folder.functions)
            .filter(|template| template.name == asm)
            .map(|template| template.bytes.len() as u64)
            .max()
            .unwrap_or_else(|| panic!("no {asm} template"))
    }

    #[test]
    fn cave_slots_do_not_overlap() {
        let hooks = HOOKS
            .iter()
            .map(|&(slot, asm)| (slot, bytes(template_len(asm))));
        let remote = [
            (RunThreadAsm, cave::trampoline()),
            (DllInjectCode, cave::overlay_loader()),
        ];
        let layout: Vec<_> = DATA.iter().copied().chain(remote).chain(hooks).collect();
        // Do not grow beyond the existing layout without verifying the extra space.
        cave::assert_layout(0x4754, &layout, |slot: CaveAddr| slot as u64);
    }
}
