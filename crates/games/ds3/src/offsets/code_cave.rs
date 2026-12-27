#[veyveytool_game_macros::code_cave(0x4ccf4ed)]
pub enum CaveAddr {
    RunThreadAsm = 0x10,   // 0x60
    DllPath = 0x100,       // 0x208
    DllInjectCode = 0x400, // 0x22

    WarpCoords = 0x900, // 0x10
    WarpAngle = 0x910,  // 0x10

    ItemArgs = 0x920,        // 0x18
    ItemSpawnOutput = 0x940, // 0x10

    TalkCommandArgs = 0x950, // 0x10

    SavedTargetPointer = 0x960, // u64
    StateFlags = 0x970,         // 0x4

    HitMemory = 0x980, // u64

    LookedUpCharacter = 0x990, // u64

    // Hooks
    EventLogHook = 0x1000,   // 0x43
    WarpCoordsHook = 0x1050, // 0x21
    WarpAngleHook = 0x1100,  // 0x21
    SaveTargetHook = 0x1130,
    OnlyTargetAiHook = 0x1180,   // asm
    GuaranteedDropHook = 0x11c0, // asm

    // Remote calls; was 0x450, where code past 0x4b0 bytes ran into WarpCoords.
    CustomFunction = 0x3250, // 0x500

    EventLogWriteIdx = 0x3750, // i32
    EventLogBuffer = 0x3754,   // 0x1000
}

#[cfg(test)]
mod tests {
    use {
        super::CaveAddr::{self, *},
        crate::resources::ASM,
        strum::EnumCount as _,
        veyveytool_game::cave::{self, Extent, bytes, value},
    };

    /// Data slots with the most bytes the code writes there.
    const DATA: &[(CaveAddr, Extent)] = &[
        (DllPath, bytes(0x208)),
        (WarpCoords, bytes(0x10)),
        (WarpAngle, bytes(0x10)),
        (ItemArgs, value::<crate::item::ItemArgs>()),
        (ItemSpawnOutput, bytes(0x10)),
        (TalkCommandArgs, bytes(0x10)),
        (SavedTargetPointer, bytes(0x8)),
        (
            StateFlags,
            bytes(crate::game_state::StateFlag::COUNT as u64),
        ),
        (HitMemory, bytes(0x8)),
        (LookedUpCharacter, bytes(0x8)),
        (CustomFunction, cave::custom_function()),
        (EventLogWriteIdx, bytes(0x4)),
        (EventLogBuffer, bytes(0x1000)),
    ];

    /// Hook slots with the template that is copied there.
    const HOOKS: &[(CaveAddr, &str)] = &[
        (EventLogHook, "event_log"),
        (WarpCoordsHook, "warp_hook"),
        (WarpAngleHook, "warp_hook"),
        (SaveTargetHook, "save_target_hook"),
        (OnlyTargetAiHook, "only_target_ai"),
        (GuaranteedDropHook, "guaranteed_drop"),
    ];

    #[test]
    fn cave_slots_do_not_overlap() {
        let hooks = HOOKS
            .iter()
            .map(|&(slot, asm)| (slot, bytes(ASM.get_function(asm).bytes.len() as u64)));
        let remote = [
            (RunThreadAsm, cave::trampoline()),
            (DllInjectCode, cave::overlay_loader()),
        ];
        let layout: Vec<_> = DATA.iter().copied().chain(remote).chain(hooks).collect();
        // Do not grow beyond the existing layout without verifying the extra space.
        cave::assert_layout(0x4754, &layout, |slot: CaveAddr| slot as u64);
    }
}
