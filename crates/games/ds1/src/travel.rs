use {
    crate::{
        mem,
        offsets::{self, Offset},
        player,
    },
    std::sync::Mutex,
    veyveytool_game::{position, unit_command, value_command, warp::is_stopping},
    veyveytool_memory::{
        address::ChainReadExt,
        sys::{self, call::Arg, sys_error::SysResult},
    },
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub coords: [f32; 3],
    pub angle: f32,
    pub block: u32,
}

fn block() -> SysResult<u32> {
    player::pointer()
        .read_ptr(offsets::low(0x370))
        .read_ptr(0x10)
        .add_offset(0x288)
        .read()
}

pub fn position() -> SysResult<Position> {
    let physics = player::physics()?;
    Ok(Position {
        coords: sys::read(physics + 0x10u64)?,
        angle: sys::read(physics + 4u64)?,
        block: block()?,
    })
}

/// Physics coordinates and facing angle without the map block, which can't
/// be read while the player is off the ground.
pub fn coords() -> SysResult<([f32; 3], f32)> {
    let physics = player::physics()?;
    Ok((sys::read(physics + 0x10u64)?, sys::read(physics + 4u64)?))
}

/// Move the player within its map, keeping its facing.
pub fn set_coords(coords: [f32; 3]) -> anyhow::Result<()> {
    mem::ensure_game()?;
    anyhow::ensure!(
        coords.iter().all(|value| value.is_finite()),
        "position must be finite"
    );
    let physics = player::physics()?;
    let havok = mem::non_null(Ok(physics).read_ptr(0x38))
        .read_ptr(0x80)
        .read_ptr(0x30)
        .add_offset(0x30)?;
    sys::write(havok, coords)?;
    Ok(sys::write(physics + 0x10u64, coords)?)
}

pub fn set_position(position: Position) -> anyhow::Result<()> {
    mem::ensure_game()?;
    anyhow::ensure!(
        position.coords.iter().all(|value| value.is_finite()) && position.angle.is_finite(),
        "position must be finite"
    );
    anyhow::ensure!(
        block()? == position.block,
        "position belongs to a different map; warp there before restoring"
    );
    let physics = player::physics()?;
    let havok = mem::non_null(Ok(physics).read_ptr(0x38))
        .read_ptr(0x80)
        .read_ptr(0x30)
        .add_offset(0x30)?;
    sys::write(havok, position.coords)?;
    sys::write(physics + 0x10u64, position.coords)?;
    Ok(sys::write(physics + 4u64, position.angle)?)
}

struct SavedPosition {
    pid: u32,
    position: Position,
}
static SAVED: Mutex<[Option<SavedPosition>; 2]> = Mutex::new([None, None]);

pub(crate) fn clear_saved_positions() {
    *SAVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = [None, None];
}

pub fn save_position(slot: usize) -> anyhow::Result<()> {
    anyhow::ensure!(slot < 2, "position slot must be 0 or 1");
    SAVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)[slot] = Some(SavedPosition {
        pid: veyveytool_memory::attached::pid()?.as_u32(),
        position: position()?,
    });
    Ok(())
}

pub fn restore_position(slot: usize) -> anyhow::Result<()> {
    anyhow::ensure!(slot < 2, "position slot must be 0 or 1");
    let guard = SAVED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let saved = guard[slot]
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("position slot is empty"))?;
    anyhow::ensure!(
        saved.pid == veyveytool_memory::attached::pid()?.as_u32(),
        "position belongs to a previous game process"
    );
    let position = saved.position;
    drop(guard);
    go_to_position(position)
}

/// Moves the player within the same map; anywhere else warps there, which
/// takes a loading screen.
fn go_to_position(position: Position) -> anyhow::Result<()> {
    if block()? == position.block {
        return set_position(position);
    }
    warp_with_coords(
        block_bonfire(position.block)?,
        position.coords,
        position.angle,
    )
}

/// Where the player stands, to keep it.
pub fn here() -> anyhow::Result<position::Position> {
    ensure_character()?;
    let Position {
        coords,
        angle,
        block,
    } = position()?;
    let at = coords;
    position::Position { block, at, angle }.check()
}

/// Brings the player to a position that was kept.
pub fn go_to(saved: position::Position) -> anyhow::Result<()> {
    ensure_character()?;
    let saved = saved.check()?;
    go_to_position(Position {
        coords: saved.at,
        angle: saved.angle,
        block: saved.block,
    })
}

/// Warps need a loaded character; say so instead of a null pointer.
fn ensure_character() -> anyhow::Result<()> {
    mem::ensure_game()?;
    player::pointer()
        .map(drop)
        .map_err(|_| anyhow::anyhow!("Load a character before warping"))
}

pub fn warp(bonfire: u32) -> anyhow::Result<()> {
    use veyveytool_game::command::ToggleCommand;
    ensure_character()?;
    if crate::noclip::NoClip.is()? {
        crate::noclip::NoClip.set(false)?;
    }
    crate::repeat_act::disable()?;
    let game = mem::non_null(sys::read_pointer(Offset::GameMan.get()?))?;
    sys::write(game + (0xb34 - offsets::game_man_shift()), bonfire)?;
    let event = mem::non_null(sys::read_pointer(Offset::EventMan.get()?))?;
    mem::with_cave(|cave| {
        sys::write(cave + 0x2000u64, 0u64)?;
        mem::call_with(cave, Offset::Warp.get()?, &[Arg::Ptr(event), Arg::U32(1)])
    })
}

value_command!(LastBonfire, u32 {
    get: { mem::non_null(sys::read_pointer(Offset::GameMan.get()?)).add_offset(0xb34 - offsets::game_man_shift()).read() }
    set(val): { Ok(mem::non_null(sys::read_pointer(Offset::GameMan.get()?)).add_offset(0xb34 - offsets::game_man_shift()).write(val)?) }
});

veyveytool_game::value_command_set!(Warp, u32 { set(val): { warp(val) } });

unit_command!(SavePosition { save_position(0) });
unit_command!(RestorePosition { restore_position(0) });
unit_command!(SavePosition2 { save_position(1) });
unit_command!(RestorePosition2 { restore_position(1) });

unit_command!(UnlockBonfireWarps {
    let flags = mem::non_null(mem::non_null(sys::read_pointer(Offset::EventFlagMan.get()?)).read_ptr(0))?;
    // These packed flags use least-significant-bit numbering, unlike event IDs.
    sys::set_bit(flags + 0x5bu64, (1 << 1) | (1 << 5), true)?;
    let address = flags + 0x18u64;
    let mut value = sys::read::<u32>(address)?;
    for bit in [13, 20, 15, 8, 18, 9, 21, 22, 16, 7, 5, 3, 12, 10, 6, 17, 4, 19, 23, 14, 11] { value |= 1 << bit; }
    Ok(sys::write(address, value)?)
});

/// Warps to a bonfire and overrides its spawn coordinates during the loading transition.
pub fn warp_with_coords(bonfire: u32, coords: [f32; 3], angle: f32) -> anyhow::Result<()> {
    use veyveytool_game::command::ToggleCommand;
    ensure_character()?;
    anyhow::ensure!(
        coords.iter().all(|value| value.is_finite()) && angle.is_finite(),
        "position must be finite"
    );
    if crate::noclip::NoClip.is()? {
        crate::noclip::NoClip.set(false)?;
    }
    wait_for_load(true)?;
    crate::repeat_act::disable()?;
    mem::with_cave(|cave| {
        sys::write(cave + 0x2000u64, 0u64)?;
        let coordinates = cave + 0x1800u64;
        let rotation = cave + 0x1810u64;
        sys::write(coordinates, [coords[0], coords[1], coords[2], 1.0])?;
        sys::write(rotation, [0.0f32, angle, 0.0, 0.0])?;
        let hooks = [
            (
                Offset::WarpCoords,
                cave + 0x1840u64,
                coordinates,
                0xa80 - offsets::game_man_shift(),
            ),
            (
                Offset::WarpAngle,
                cave + 0x18c0u64,
                rotation,
                0xa90 - offsets::game_man_shift(),
            ),
        ];
        let hooks = hooks
            .into_iter()
            .map(|(hook, code, data, field)| {
                let hook = hook.get()?;
                let (original, bytes) = warp_hook(code, hook, data, field)?;
                Ok((code, hook, original, bytes))
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        let result = (|| {
            for (code, hook, original, bytes) in &hooks {
                mem::set_hook(*code, *hook, original, bytes, true)?;
            }
            let game = mem::non_null(sys::read_pointer(Offset::GameMan.get()?))?;
            sys::write(game + (0xb34 - offsets::game_man_shift()), bonfire)?;
            let event = mem::non_null(sys::read_pointer(Offset::EventMan.get()?))?;
            mem::call_with(cave, Offset::Warp.get()?, &[Arg::Ptr(event), Arg::U32(1)])?;
            wait_for_load(false)?;
            wait_for_arrival(coords)
        })();
        let removed = mem::remove_hooks(
            (hooks.iter()).map(|(code, hook, original, _)| (*code, *hook, original.as_slice())),
        );
        result.and(removed)
    })
}

/// Loads the current area again without moving the player, which rebuilds the
/// character. The last bonfire stays the same.
pub fn reload_area() -> anyhow::Result<()> {
    use veyveytool_game::command::ValueCommand;
    ensure_character()?;
    let position =
        position().map_err(|_| anyhow::anyhow!("Stand on the ground before reloading"))?;
    let bonfire = block_bonfire(position.block)?;
    let last = LastBonfire.get()?;
    let result = warp_with_coords(bonfire, position.coords, position.angle);
    LastBonfire.set(last)?;
    result?;
    // The game spawns the player a step back; repeated reloads would walk away.
    set_coords(position.coords)
}

fn block_bonfire(block: u32) -> anyhow::Result<u32> {
    BLOCK_BONFIRES
        .iter()
        .find(|(candidate, _)| *candidate == block)
        .map(|(_, bonfire)| *bonfire)
        .ok_or_else(|| anyhow::anyhow!("no bonfire for this map"))
}

fn warp_hook(
    code: veyveytool_memory::address::Pointer,
    hook: veyveytool_memory::address::Pointer,
    data: veyveytool_memory::address::Pointer,
    field: u64,
) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
    let field = u32::try_from(field)?;
    let mut original = vec![0x66, 0x0f, 0x7f, 0x80];
    original.extend_from_slice(&field.to_le_bytes());
    // Preserve flags and XMM15 around the replacement of the game's MOVDQA store.
    let mut bytes = vec![
        0x9c, 0x48, 0x83, 0xec, 0x10, 0x44, 0x0f, 0x11, 0x3c, 0x24, 0x44, 0x0f, 0x10, 0x3d, 0, 0,
        0, 0, 0x44, 0x0f, 0x11, 0xb8,
    ];
    bytes.extend_from_slice(&field.to_le_bytes());
    bytes.extend_from_slice(&[
        0x44, 0x0f, 0x10, 0x3c, 0x24, 0x48, 0x83, 0xc4, 0x10, 0x9d, 0xe9, 0, 0, 0, 0,
    ]);
    mem::relocate(&mut bytes, code, &[(14, 18, data), (37, 41, hook + 8u64)])?;
    Ok((original, bytes))
}

/// How long a warp may take to start and to finish loading. A hidden or
/// minimized game runs slowly, so this is generous.
const LOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Waits until the game is loaded (and done fading in) or unloaded.
fn wait_for_load(loaded: bool) -> anyhow::Result<()> {
    wait_for(loaded, None)
}

/// Waits until the game is loaded and the player stands at `coords`, or the
/// fade-in is over. A hidden game draws so few frames that its fade can take
/// longer than the load; arriving is what the warp hooks wait for.
fn wait_for_arrival(coords: [f32; 3]) -> anyhow::Result<()> {
    wait_for(true, Some(coords))
}

fn wait_for(loaded: bool, coords: Option<[f32; 3]>) -> anyhow::Result<()> {
    let arrived = |target: [f32; 3]| {
        position().is_ok_and(|p| {
            let d: f32 = p
                .coords
                .iter()
                .zip(target)
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            d < 4.
        })
    };
    let start = std::time::Instant::now();
    while start.elapsed() < LOAD_TIMEOUT {
        anyhow::ensure!(!is_stopping(), "veyveytool is closing");
        let menu = crate::utility::menu()?;
        let is_loaded = sys::read::<u32>(menu + 0x258u64)? != 0;
        let is_fading = sys::read::<u32>(menu + 0xb8u64)? != 0;
        let settled = !is_fading || coords.is_some_and(arrived);
        if is_loaded == loaded && (!loaded || settled) {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let seconds = LOAD_TIMEOUT.as_secs();
    if loaded {
        anyhow::bail!("Dark Souls Remastered was still loading after {seconds} s")
    }
    anyhow::bail!(
        "Dark Souls Remastered didn't start the warp within {seconds} s. Keep the game \
         window visible while warping; it may still warp to the bonfire."
    )
}

impl crate::resources::WarpLocation {
    pub fn warp(&self) -> anyhow::Result<()> {
        match self.coords {
            Some(coords) => warp_with_coords(self.bonfire, coords, self.angle),
            None => warp(self.bonfire),
        }
    }
}

const BLOCK_BONFIRES: &[(u32, u32)] = &[
    (218234880, 1322961),
    (234881024, 1402961),
    (234946560, 1412962),
    (251723776, 1512961),
    (268435456, 1602961),
    (201326592, 1202961),
    (167772160, 1002960),
    (167903232, 1022960),
    (302055424, 1812960),
    (201392128, 1212962),
    (184549376, 1102960),
    (251658240, 1502961),
    (218103808, 1302960),
    (218169344, 1312960),
    (285212672, 1702960),
    (167837696, 1012962),
];
