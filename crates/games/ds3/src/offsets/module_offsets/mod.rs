use veyveytool_game_macros::base_address;

mod r#struct;
mod versions;

#[base_address]
pub enum BasePointer {
    WorldObjManImpl,
    WorldChrManImp,
    GameMan,
    GameDataMan,
    MenuMan,
    MapItemMan,
    EventFlagMan,
    FieldArea,
    WorldAiManager,
    CsDlc,
    UserInputManager,
    SprjFlipperImp,
    DamageMan,
    SprjDbgEvent,
}

#[base_address]
pub enum Function {
    SetEventFlag,
    BonfireWarp,
    GetItemQuantity,
    ItemSpawn,
    EzStateExternalEventCtor,
    ExecuteTalkCommand,
    Rest,
    RefreshFromStorage,
    ApplySpEffect,
    FindAndRemoveSpEffect,
    ChrInsByEventId,
}

#[base_address]
pub enum Hook {
    WarpCoords,
    WarpAngle,
    LockedTargetPointer,
    ItemLotBase,
    UpdateAi,
}

#[base_address]
pub enum Patch {
    DisableLogos,
    GameSpeed,
    CameraRotation,
    FullShop,
    InfiniteDurability,
    NoRoll,
    DbgDrawFlag,
    IsWorldPaused,
}

#[base_address]
pub enum Data {
    DebugFlags,
    HitFlags,
    GroupMask,
    AiTargetingFlags,
    DrawNavigationPath,
}

#[base_address]
pub enum ExternalFunctionPointer {
    Kernel32CreateThread,
    Kernel32CloseHandle,
    Kernel32LoadLibraryW,
}
