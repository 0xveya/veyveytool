use {
    crate::offsets::module_offsets::BasePointer,
    veyveytool_memory::{address::Offset, attached::is_32, sys::PointerChain},
};

pub const EVENT_MANAGER: Offset = Offset {
    x86: 0x44,
    x64: 0x70,
};

pub const GAME_DATA_MANAGER: Offset = Offset {
    x86: 0x60,
    x64: 0xa8,
};

pub const PLAYER_CTRL: Offset = Offset {
    x86: 0x74,
    x64: 0xd0,
};

pub const SAVE_LOAD_SYSTEM: Offset = Offset {
    x86: 0x68,
    x64: 0xb8,
};

/// Two values that ask for a save together: 2 and 1.
pub mod save_load_system_offsets {
    use veyveytool_memory::address::Offset;

    pub const REQUEST: Offset = Offset {
        x86: 0x3c,
        x64: 0x68,
    };
    pub const REQUESTED: Offset = Offset {
        x86: 0x166,
        x64: 0x1a2,
    };
}

pub mod event_manager_offsets {
    use veyveytool_memory::address::Offset;

    pub const EVENT_FLAG_MANAGER: Offset = Offset {
        x86: 0x10,
        x64: 0x20,
    };

    pub const EVENT_WARP_MANAGER: Offset = Offset {
        x86: 0x38,
        x64: 0x70,
    };

    pub const EVENT_BONFIRE_MANAGER: Offset = Offset {
        x86: 0x2c,
        x64: 0x58,
    };

    pub const RESPAWN_MAP: Offset = Offset {
        x86: 0xb4,
        x64: 0x164,
    };

    pub const EVENT_WINDOW_MANAGER: Offset = Offset {
        x86: 0x28,
        x64: 0x50,
    };
    pub mod bonfire_manager_offsets {
        use veyveytool_memory::address::Offset;

        pub const ARRAY_BASE: Offset = Offset {
            x86: 0x10,
            x64: 0x20,
        };

        pub const COUNT: Offset = Offset {
            x86: 0x14,
            x64: 0x28,
        };
    }
}

pub const QUITOUT: Offset = Offset {
    x86: 0xdf1,
    x64: 0x24b1,
};

pub fn player_coords_chain() -> PointerChain<BasePointer> {
    match is_32() {
        true => PointerChain {
            start: BasePointer::GameManagerImp,
            offsets: &[0x280, 0xc, 0x168, 0xc, 0x4, 0x120],
        },
        false => PointerChain {
            start: BasePointer::GameManagerImp,
            offsets: &[0x660, 0x18, 0x1f8, 0x18, 0x8, 0x1a0],
        },
    }
}

pub const DL_BACK_ALLOCATOR: Offset = Offset {
    x86: 0xcc4,
    x64: 0x22e0,
};

/// Ends in the slot of the menu, which is still empty in the first frames.
pub fn fe_item_select_menu_chain() -> PointerChain<BasePointer> {
    match is_32() {
        true => PointerChain {
            start: BasePointer::GameManagerImp,
            offsets: &[0xcc4, 0x88, 0x8, 0x1c, 0x18, 0x18],
        },
        false => PointerChain {
            start: BasePointer::GameManagerImp,
            offsets: &[0x22e0, 0x110, 0x10, 0x38, 0x30, 0x30],
        },
    }
}

pub mod game_data_manager_offsets {
    use veyveytool_memory::address::Offset;

    pub const INVENTORY: Offset = Offset {
        x86: 0x8,
        x64: 0x10,
    };

    /// The bag of the inventory that has the spells.
    pub const SPELL_BAG: Offset = Offset {
        x86: 0x8,
        x64: 0xd0,
    };

    pub const CLEARCOUNT_PTR: Offset = Offset {
        x86: 0x60,
        x64: 0xc0,
    };

    pub mod clearcount_ptr_offsets {
        use veyveytool_memory::address::Offset;

        pub const CLEARCOUNT: Offset = Offset {
            x86: 0x68,
            x64: 0x68,
        };
    }
}
