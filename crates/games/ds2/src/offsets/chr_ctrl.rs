use veyveytool_memory::address::Offset;

pub const CHR_ID: Offset = Offset { x86: 0x0, x64: 0x0 };

pub const STATS_PTR: Offset = Offset {
    x86: 0x378,
    x64: 0x490,
};

pub const PARAMS_PTR: Offset = Offset {
    x86: 0x20,
    x64: 0x38,
};

pub const COORDS: Offset = Offset {
    x86: 0x70,
    x64: 0x90,
};

/// Which way its body stands, as three rows. The last one is [`FORWARD`].
pub const ROTATION: Offset = Offset {
    x86: 0x40,
    x64: 0x60,
};

/// Its position the way a warp takes it.
pub const WARP_COORDS: Offset = Offset {
    x86: 0x80,
    x64: 0xa0,
};

/// Where the game moves it from: a position, a direction and flags.
pub const POSITION_CTRL: Offset = Offset {
    x86: 0x9c,
    x64: 0xc8,
};

pub mod position_ctrl_offsets {
    use veyveytool_memory::address::Offset;

    pub const POSITION: Offset = Offset { x86: 0x0, x64: 0x0 };
    pub const FORWARD: Offset = Offset {
        x86: 0x10,
        x64: 0x10,
    };
    /// The two lowest bits take over what was written.
    pub const FLAGS: Offset = Offset {
        x86: 0xdc,
        x64: 0xfc,
    };
}

/// Flags of the character. The lowest bit is "can't be hit".
pub const FLAGS_PTR: Offset = Offset {
    x86: 0xa4,
    x64: 0xd8,
};

pub const STAMINA: Offset = Offset {
    x86: 0x140,
    x64: 0x1ac,
};

/// Current, something and most of poison, bleed right after it.
pub const POISON: Offset = Offset {
    x86: 0x158,
    x64: 0x1c4,
};

pub const TOXIC: Offset = Offset {
    x86: 0x194,
    x64: 0x200,
};

pub const SPEED: Offset = Offset {
    x86: 0x208,
    x64: 0x2a8,
};

/// In the parameters: magic, lightning, fire, dark, poison with toxic, and
/// bleed, in percent.
pub const RESISTANCES: Offset = Offset {
    x86: 0xa0,
    x64: 0xa0,
};

/// The most health that hollowing leaves.
pub const HOLLOWED_MAX_HEALTH: Offset = Offset {
    x86: 0x108,
    x64: 0x174,
};

/// The way it faces, a vector of length one.
pub const FORWARD: Offset = Offset {
    x86: 0x60,
    x64: 0x80,
};

pub const HEALTH: Offset = Offset {
    x86: 0xfc,
    x64: 0x168,
};

pub const MIN_HEALTH: Offset = Offset {
    x86: 0x100,
    x64: 0x16c,
};

pub const MAX_HEALTH: Offset = Offset {
    x86: 0x104,
    x64: 0x170,
};

pub const POISE: Offset = Offset {
    x86: 0x1ac,
    x64: 0x218,
};

pub const MAX_POISE: Offset = Offset {
    x86: 0x1b4,
    x64: 0x220,
};

pub const POSTURE: Offset = Offset {
    x86: 0x14c,
    x64: 0x1b8,
};

pub const MAX_POSTURE: Offset = Offset {
    x86: 0x154,
    x64: 0x1c0,
};

pub const CHR_SPEFFECT_CTRL: Offset = Offset {
    x86: 0x308,
    x64: 0x3e0,
};

pub mod stats_offsets {
    use veyveytool_memory::address::Offset;

    pub const STATS: Offset = Offset { x86: 0x4, x64: 0x8 };

    pub const SOUL_LEVEL: Offset = Offset {
        x86: 0xcc,
        x64: 0xd0,
    };

    pub const SOULS: Offset = Offset {
        x86: 0xe8,
        x64: 0xec,
    };

    pub const COVENANT: Offset = Offset {
        x86: 0x1a9,
        x64: 0x1ad,
    };
}

pub const BOSS_OPERATOR: Offset = Offset {
    x86: 0xac,
    x64: 0xe8,
};

pub mod boss_operator_offsets {
    use veyveytool_memory::address::Offset;

    pub const CHR_AI_MANIPULATOR: Offset = Offset {
        x86: 0xc,
        x64: 0x18,
    };
}

pub mod chr_ai_manipulator_offsets {
    use veyveytool_memory::address::Offset;

    pub const CHR_AI: Offset = Offset {
        x86: 0x10,
        x64: 0x20,
    };
}
