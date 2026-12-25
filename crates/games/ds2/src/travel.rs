use {
    crate::{
        event, game_state,
        mem::*,
        offsets::{code_cave::CaveAddr, module_offsets::Function},
        pointer_cache::ResolvedPtr,
        resources::{bonfires::Bonfire, bosses::Boss},
        utils::player_loaded_check,
    },
    veyveytool_game::command::ToggleCommand,
    veyveytool_memory::{
        address::Address,
        sys::{
            call::{Arg, Convention},
            write_args,
        },
    },
};

const DEFAULT_TRANSITION_MODE: u32 = 6;
const DEFAULT_SPAWN_ANIM: u32 = 3;

#[repr(C, packed)]
#[derive(Clone, Copy, bytemuck::NoUninit)]
pub(crate) struct WarpRequest {
    kind: u32,
    transition_mode: u32,
    map_id: u32,
    unk_0c: i32,
    post_warp_demo_id: u32,
    spawn_anim: u32,
    payload: Payload,
    quaternion: [f32; 4],
    pre_warp_demo_id: u32,
    post_submit_flag: u8,
    post_submit_special_flag: u8,
    _pad: u16,
}

/// A position, or a bonfire id in the first word with the rest zeroed. Kept
/// as plain words (not a union) so every byte written to the game is defined.
#[repr(transparent)]
#[derive(Clone, Copy, bytemuck::NoUninit)]
struct Payload([u32; 4]);

impl Payload {
    fn id(id: u32) -> Self {
        Self([id, 0, 0, 0])
    }

    fn pos(pos: [f32; 4]) -> Self {
        Self(pos.map(f32::to_bits))
    }
}

enum WarpKind {
    Direct = 0,
    Bonfire = 3,
}

impl Default for WarpRequest {
    fn default() -> Self {
        Self {
            kind: 0,
            transition_mode: DEFAULT_TRANSITION_MODE,
            map_id: 0,
            unk_0c: -1,
            post_warp_demo_id: 0,
            spawn_anim: DEFAULT_SPAWN_ANIM,
            payload: Payload::id(0),
            quaternion: [0.0; 4],
            pre_warp_demo_id: 0,
            post_submit_flag: 0,
            post_submit_special_flag: 0,
            _pad: 0,
        }
    }
}

impl Boss {
    pub async fn warp(&self) -> anyhow::Result<()> {
        player_loaded_check()?;

        let request = WarpRequest {
            kind: WarpKind::Direct as u32,
            payload: Payload::pos(self.pos),
            quaternion: self.quaternion,
            map_id: self.map_id as u32,
            ..Default::default()
        };
        warp(request)?;

        if self.name == "Flexile Sentry" {
            game_state::wait_for_reload().await?;
            event::FlexileShipDocked.set(true)?;
        }

        Ok(())
    }
}

impl Bonfire {
    pub fn warp(&self) -> anyhow::Result<()> {
        player_loaded_check()?;

        let request = WarpRequest {
            kind: WarpKind::Bonfire as u32,
            map_id: self.map_id as u32,
            payload: Payload::id(self.bonfire_id),
            ..Default::default()
        };
        warp(request)
    }
}

/// A warp to a position in an area.
pub(crate) fn warp_to(map_id: u32, at: [f32; 4], quaternion: [f32; 4]) -> anyhow::Result<()> {
    player_loaded_check()?;
    warp(WarpRequest {
        kind: WarpKind::Direct as u32,
        payload: Payload::pos(at),
        quaternion,
        map_id,
        ..Default::default()
    })
}

fn warp(request: WarpRequest) -> anyhow::Result<()> {
    write_args(CaveAddr::WarpRequestStruct, &[request])?;

    let args = [
        Arg::Ptr(ResolvedPtr::WarpManager.get()?),
        Arg::Ptr(CaveAddr::WarpRequestStruct.ptr()),
    ];

    run_game_function(Function::Warp, &args, Convention::Thiscall)
}
