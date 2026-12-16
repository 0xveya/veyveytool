use {
    crate::{
        mem::run_custom_function,
        offsets::{
            code_cave::{event_cave::EventCaveAddr, hook_cave::HookCaveAddr},
            module_offsets::{BasePointer, Function},
        },
        pointer_cache::ResolvedPtr,
        resources::{ASM, bosses::Boss},
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_game::{command::ToggleCommand, impl_event_logger, toggle_command},
    veyveytool_memory::{
        address::{ChainReadExt, POINTER, Pointer},
        read_pointer_from_slice,
        slice_ops::read_from_slice,
        sys::{
            install_hook_and_patch_return_offset, is_bit_set, read, read_pointer,
            sys_error::SysResult, write, write_bytes,
        },
    },
};

pub fn set_event_flag(event_id: u32, state: bool) -> anyhow::Result<()> {
    let mut fun = ASM.get_function("set_event");
    fun.patch::<POINTER>("sprj_event_flag_man_ptr", BasePointer::SprjEventFlagMan);
    fun.patch::<DWORD>("event_id", event_id);
    fun.patch::<DWORD>("state", state as u32);
    fun.patch::<POINTER>("fn_set_event", Function::SetEvent);
    run_custom_function(fun)
}

pub fn get_event_flag(event_id: u32) -> SysResult<bool> {
    let lookup = lookup_event_flag(event_id)?;
    if let Some((ptr, offset)) = lookup {
        let mask = 1u8 << ((!offset) & 7);
        is_bit_set(ptr, mask)
    } else {
        Ok(false)
    }
}

struct SprjEventFlagMan {
    stride: u32,
    row_stride: u32,
    storage: Pointer,
    root: Pointer,
}

impl SprjEventFlagMan {
    pub fn get() -> SysResult<Self> {
        let buffer = ResolvedPtr::SprjEventFlagMan.get().read::<[u8; 0x40]>()?;
        let s = Self {
            stride: read_from_slice::<u32>(&buffer, 0x1c)?,
            row_stride: read_from_slice::<u32>(&buffer, 0x20)?,
            storage: read_pointer_from_slice!(buffer, 0x28),
            root: read_pointer_from_slice!(buffer, 0x38),
        };
        Ok(s)
    }
}

struct EventLookupNode {
    left_child: Pointer,
    right_child: Pointer,
    is_leaf: bool,
    block_idx: u32,
    storage_type: i32,
    storage_idx: u32,
    storage_pointer: Pointer,
}

impl EventLookupNode {
    pub fn read_at(ptr: Pointer) -> SysResult<Self> {
        let buffer = read::<[u8; 0x40]>(ptr)?;
        let s = Self {
            left_child: read_pointer_from_slice!(buffer, 0x0),
            right_child: read_pointer_from_slice!(buffer, 0x10),
            is_leaf: read_from_slice::<u8>(&buffer, 0x19)? != 0,
            block_idx: read_from_slice::<u32>(&buffer, 0x20)?,
            storage_type: read_from_slice::<i32>(&buffer, 0x28)?,
            storage_idx: read_from_slice::<u32>(&buffer, 0x30)?,
            storage_pointer: read_pointer_from_slice!(buffer, 0x30),
        };
        Ok(s)
    }
}

fn lookup_event_flag(event_id: u32) -> SysResult<Option<(Pointer, u32)>> {
    let manager = SprjEventFlagMan::get()?;

    if manager.stride == 0 {
        return Ok(None);
    }

    let index = event_id / manager.stride;

    let mut current_node_ptr = read_pointer(manager.root + 8)?;
    let mut candidate: Option<EventLookupNode> = None;

    loop {
        let node = EventLookupNode::read_at(current_node_ptr)?;

        if node.is_leaf {
            break;
        }

        if node.block_idx < index {
            current_node_ptr = node.right_child
        } else {
            current_node_ptr = node.left_child;
            candidate = Some(node)
        }
    }

    let Some(resolved_node) = candidate else {
        return Ok(None);
    };

    if resolved_node.block_idx > index {
        return Ok(None);
    }

    let storage = match resolved_node.storage_type {
        1 => manager.storage + (manager.row_stride * resolved_node.storage_idx) as i32,
        2 => resolved_node.storage_pointer,
        _ => return Ok(None),
    };

    if storage.is_null() {
        return Ok(None);
    }

    let event_offset = event_id - index * manager.stride;

    Ok(Some((storage + (event_offset as i32 >> 3), event_offset)))
}

impl_event_logger!(
    BbEventLogger,
    "bloodborne",
    EventCaveAddr::EventLogWriteIdx,
    EventCaveAddr::EventLogBuffer
);

const EVENT_LOG_HOOK_ORIGINAL: [u8; 6] = [0x41, 0x89, 0xd0, 0x8b, 0x4f, 0x1c];
toggle_command!(StartEventLogger {
    is: {
        read::<[u8; 6]>(Function::SetEvent)
            .map(|bytes| bytes != EVENT_LOG_HOOK_ORIGINAL)
    }
    set(state): {
        match state {
            true => {
                let mut fun = ASM.get_function("event_log");
                fun.patch::<POINTER>("write_index", EventCaveAddr::EventLogWriteIdx);
                fun.patch::<POINTER>("buffer", EventCaveAddr::EventLogBuffer);
                install_hook_and_patch_return_offset(fun, HookCaveAddr::EventLog, Function::SetEvent, 6)?;
            }
            false => write_bytes(Function::SetEvent, &EVENT_LOG_HOOK_ORIGINAL)?,
        }
        Ok(())
    }
});

toggle_command!(NightTime {
    is: {
        get_event_flag(5901)
    }

    set(state): {
        set_event_flag(5901, state)
    }
});

toggle_command!(BloodMoon {
    is: {
        get_event_flag(5902)
    }

    set(state): {
        set_event_flag(5902, state)
    }
});

impl Boss {
    pub fn is_alive(&self) -> bool {
        !get_event_flag(self.death_flag).unwrap_or_default()
    }
}
