use {
    crate::{
        mem::run_game_function,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
    },
    veyveytool_memory::{
        address::{Address, Pointer},
        sys::{
            call::{Arg, Convention},
            write_args,
        },
    },
};

#[repr(C, packed)]
#[derive(Clone, Copy, bytemuck::NoUninit)]
pub struct SpEffect {
    effect_id: u32,
    quantity: u32,
    float_value: f32,
    effect_type: u8,
    param_1: u8,
    param_2: u8,
    param_3: u8,
}

pub fn apply_speffect(chr_speffect_ctrl: Pointer, speffect: SpEffect) -> anyhow::Result<()> {
    write_args(CaveAddr::SpEffectStruct, &[speffect])?;

    let args = [
        Arg::Ptr(chr_speffect_ctrl),
        Arg::Ptr(CaveAddr::SpEffectStruct.ptr()),
    ];

    run_game_function(Function::ApplySpeffect, &args, Convention::Thiscall)
}

impl SpEffect {
    /// One the way items and bonfires give it.
    pub const fn new(effect_id: u32) -> Self {
        Self {
            effect_id,
            quantity: 1,
            float_value: -1.0,
            effect_type: 0x19,
            param_1: 0x2,
            param_2: 0x0,
            param_3: 0x0,
        }
    }
}

pub const RESTORE_HUMANITY: SpEffect = SpEffect::new(60151000);
pub const REST: SpEffect = SpEffect::new(110000010);
