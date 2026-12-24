#[veyveytool_game_macros::code_cave(0x4000000)]
pub enum CaveAddr {
    SavedTargetPointer = 0x10, // u64
    SavedHandle = 0x18,        // u64
    LookedUpEntityId = 0x20,   // u64

    ActArray = 0x30,             // 0x28
    CurrentActIdx = 0x58,        // i32
    ActSequenceShouldRun = 0x5c, // u8

    EmevdArgs = 0x60, // 0x30

    WarpCoords = 0x90, // 0x10
    WarpAngle = 0xa0,  // 0x8

    EzStateParams = 0xb0, // 0x28

    ItemSpawnStruct = 0xe0,      // 0x60
    MaxQuantity = 0x140,         // i32
    ShouldCheckQuantity = 0x144, // u8

    DisableRollFlag = 0x150,     // u8
    DisableJumpFlag = 0x151,     // u8
    DisableBackstepFlag = 0x152, // u8
    TargetViewMaxDist = 0x154,   // f32, squared

    SavedNpcTalk = 0x160, // 0x70
    EnvParams = 0x1d0,    // 6 EzState values
    EnvResult = 0x230,    // 1 EzState value

    WarpEntry = 0x240, // i32

    ItemSpawnOutput = 0x250, // 0x200

    HitMemory = 0x450, // u64

    StateHandlerFlags = 0xf00, // 0x100
    // Hooks
    SaveTargetHook = 0x1000,        // 0x1D
    TargetStaggerHook = 0x1020,     // 0x22
    ForceActSequenceHook = 0x1050,  // 0x5C
    InfinitePoiseHook = 0x10b0,     // 0x82
    NoGrabHook = 0x1140,            // 0x2E
    WarpCoordsHook = 0x1170,        // 0x13
    WarpAngleHook = 0x1190,         // 0x13
    EventLogHook = 0x11f0,          // 0x44
    NoTimePassOnDeathHook = 0x1240, // 0x48
    NoHealHook = 0x12a0,            // 0x30
    OnlyTargetAiHook = 0x12e0,      // 0x24
    RykardHook = 0x1310,            // 0x18
    LionCooldownHook = 0x1330,      // 0x40
    NoMapPopupHook = 0x1370,        // 0x40
    ReducedTargetViewHook = 0x13b0, // 0x100
    // Was 0x11b0, where its 0x4e bytes ran into EventLogHook.
    ActionHook = 0x1500, // 0x4e

    RunThreadAsm = 0x2001, // 0x60

    DllPath = 0x3000,        // 0x208
    DllInjectCode = 0x3210,  // 0x22
    CustomFunction = 0x3250, // 0x500

    EventLogWriteIdx = 0x3750, // i32
    EventLogBuffer = 0x3754,   // 0x1000

    // Photo camera: sun hour override (see camera.rs)
    CameraSunHook = 0x4800,     // 0x40
    CameraSunObject = 0x4880,   // u64
    CameraSunOverride = 0x4888, // u8
    CameraSunHour = 0x488c,     // f32
}

#[cfg(test)]
mod tests {
    use {
        super::CaveAddr::{self, *},
        crate::resources::ASM,
        veyveytool_game::cave::{self, Extent, bytes, value},
    };

    /// Data slots with the most bytes the code writes there.
    const DATA: &[(CaveAddr, Extent)] = &[
        (SavedTargetPointer, bytes(0x8)),
        (SavedHandle, bytes(0x8)),
        (LookedUpEntityId, bytes(0x8)),
        (ActArray, bytes(0x28)),
        (CurrentActIdx, bytes(0x4)),
        (ActSequenceShouldRun, bytes(0x1)),
        (EmevdArgs, bytes(0x30)),
        (WarpCoords, bytes(0x10)),
        (WarpAngle, bytes(0x8)),
        (EzStateParams, bytes(0x28)),
        (ItemSpawnStruct, bytes(0x60)),
        (MaxQuantity, bytes(0x4)),
        (ShouldCheckQuantity, bytes(0x1)),
        (DisableRollFlag, bytes(0x1)),
        (DisableJumpFlag, bytes(0x1)),
        (DisableBackstepFlag, bytes(0x1)),
        (TargetViewMaxDist, bytes(0x4)),
        (SavedNpcTalk, bytes(0x70)),
        (EnvParams, value::<[crate::ez_state::Value; 6]>()),
        (EnvResult, value::<crate::ez_state::Value>()),
        (WarpEntry, bytes(0x4)),
        (ItemSpawnOutput, bytes(0x200)),
        (HitMemory, bytes(0x8)),
        (StateHandlerFlags, bytes(0x100)),
        (DllPath, bytes(0x208)),
        (CustomFunction, cave::custom_function()),
        (EventLogWriteIdx, bytes(0x4)),
        (EventLogBuffer, bytes(0x1000)),
        (CameraSunObject, bytes(0x8)),
        (CameraSunOverride, bytes(0x1)),
        (CameraSunHour, bytes(0x4)),
    ];

    /// Hook slots with the template that is copied there.
    const HOOKS: &[(CaveAddr, &str)] = &[
        (SaveTargetHook, "save_target_hook"),
        (TargetStaggerHook, "target_stagger_hook"),
        (ForceActSequenceHook, "force_act_sequence_hook"),
        (InfinitePoiseHook, "infinite_poise_hook"),
        (NoGrabHook, "grab_hook"),
        (WarpCoordsHook, "warp_coord_angle_hook"),
        (WarpAngleHook, "warp_coord_angle_hook"),
        (ActionHook, "action_hook"),
        (EventLogHook, "event_log"),
        (NoTimePassOnDeathHook, "no_time_pass_on_death"),
        (NoHealHook, "no_heal_hook"),
        (OnlyTargetAiHook, "only_target_ai_hook"),
        (RykardHook, "rykard_no_mega_hook"),
        (LionCooldownHook, "lion_cooldown_hook"),
        (NoMapPopupHook, "no_map_popup_hook"),
        (ReducedTargetViewHook, "reduced_target_view_hook"),
        (CameraSunHook, "camera_sun_hook"),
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
        cave::assert_layout(0x4890, &layout, |slot: CaveAddr| slot as u64);
    }
}
