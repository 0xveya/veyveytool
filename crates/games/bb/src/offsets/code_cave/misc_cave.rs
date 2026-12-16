#[veyveytool_game_macros::code_cave(0x3b23c96)] // size = 0x1000
pub enum CaveAddr {
    CustomFunctionCompletionFlag = 0x0,
    CustomFunction = 0x1,

    SavedTargetPointer = 0x400, // u64

    WarpCoords = 0x408, // xxmword
    WarpAngle = 0x418,  // xxmword

    LevelUpStruct = 0x428, // 0x24
}
