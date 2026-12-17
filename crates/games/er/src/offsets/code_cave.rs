#[veyveytool_game_macros::code_cave(0x4000000)]
pub enum CaveAddr {
    SavedTargetPointer = 0x10, // u64
    SavedHandle = 0x18,        // u64
    LookedUpEntityId = 0x20,   // u64

    ActArray = 0x30,             // 0x28
    CurrentActIdx = 0x58,        // i32
    ActSeqeunceShouldRun = 0x5c, // u8

    EmevdArgs = 0x60, // 0x28

    WarpCoords = 0x90, // 0x16
    WarpAngle = 0xa0,  // 0x8

    EzStateParams = 0xb0, // 0x28

    ItemSpawnStruct = 0xe0,      // 0x60
    MaxQuantity = 0x140,         // i32
    ShouldCheckQuantity = 0x144, // u8

    DisableRollFlag = 0x150,     // u8
    DisableJumpFlag = 0x151,     // u8
    DisableBackstepFlag = 0x152, // u8
    TargetViewMaxDist = 0x154,   // f32, squared

    GraceUnlockStruct = 0x200,

    StateHandlerFlags = 0xf00, // 0x100
    // Hooks
    SaveTargetHook = 0x1000,        // 0x1D
    TargetStaggerHook = 0x1020,     // 0x22
    ForceActSequenceHook = 0x1050,  // 0x5C
    InfinitePoiseHook = 0x10b0,     // 0x82
    NoGrabHook = 0x1140,            // 0x2E
    WarpCoordsHook = 0x1170,        // 0x13
    WarpAngleHook = 0x1190,         // 0x13
    ActionHook = 0x11b0,            // 0x32
    EventLogHook = 0x11f0,          // 0x44
    NoTimePassOnDeathHook = 0x1240, // 0x48
    NoHealHook = 0x12a0,            // 0x30
    OnlyTargetAiHook = 0x12e0,      // 0x24
    RykardHook = 0x1310,            // 0x18
    LionCooldownHook = 0x1330,      // 0x40
    NoMapPopupHook = 0x1370,        // 0x40
    ReducedTargetViewHook = 0x13b0, // 0x100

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
