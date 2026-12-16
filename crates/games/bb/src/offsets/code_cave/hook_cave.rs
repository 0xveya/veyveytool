#[veyveytool_game_macros::code_cave(0x3b195d2)] // size = 0x1000
pub enum HookCaveAddr {
    Trampoline = 0x0,     // 0x42
    PlayerNoDeath = 0x50, // 0x2d
    SaveTarget = 0x80,    // 0x1e
    WarpCoords = 0xa0,    // 0x21
    WarpAngle = 0xd0,     // 0x21
    EventLog = 0x100,
}
