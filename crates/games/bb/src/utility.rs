use {
    crate::pointer_cache::ResolvedPtr,
    veyveytool_game::{unit_command, value_command},
    veyveytool_memory::{address::ChainReadExt, sys::sys_error::SysResult},
};

value_command!(ClearCount, u32 {
    get: {
        ResolvedPtr::GameDataMan
            .get()
            .add_offset(0x68)
            .read::<u32>()
    }

    set(val): {
        Ok(ResolvedPtr::GameDataMan
            .get()
            .add_offset(0x68)
            .write::<u32>(val.min(7))?)
    }
});

unit_command!(Quitout {
    Ok(ResolvedPtr::GameMan
        .get()
        .add_offset(0x8)
        .write::<u8>(0x1)?)
});
