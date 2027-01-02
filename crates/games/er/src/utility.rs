use {
    crate::{
        event,
        game_state::{self, StateFlag},
        offsets::{
            code_cave::CaveAddr,
            cs_flipper_imp, damage_manager, dl_user_input_manager_impl, game_data_man, game_man,
            map_dbg_flags,
            module_offsets::{BasePointer, Data, Hook, Patch},
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
        utils::{player_loaded_check, switch_both},
    },
    veyveytool_game::{toggle_command, unit_command, value_command},
    veyveytool_memory::{
        address::{Address, ChainReadExt, POINTER, Pointer},
        sys::{install_hook, read, read_pointer, sys_error::SysResult, write, write_bytes},
    },
};

unit_command!(Quitout {
    player_loaded_check()?;
    patch_bad_quit_message()?;
    Ok(ResolvedPtr::GameMan
        .get()
        .add_offset(game_man::QUITOUT)
        .write::<u8>(0x1)?)
});

fn patch_bad_quit_message() -> SysResult {
    write::<[u8; 2]>(Patch::BadQuitMessage, [0x90; 2])
}

/// The character's play time in milliseconds.
pub fn play_time() -> SysResult<u32> {
    (ResolvedPtr::GameDataMan.get())
        .add_offset(game_data_man::IGT)
        .read::<u32>()
}

const NG_EVENT_IDS: [u32; 8] = [50, 51, 52, 53, 54, 55, 56, 57];
value_command!(ClearCount, u32 {
    get: {
        ResolvedPtr::GameDataMan
            .get()
            .add_offset(game_data_man::NEW_GAME)
            .read::<u32>()
    }

    set(val): {
        player_loaded_check()?;
        ResolvedPtr::GameDataMan
            .get()
            .add_offset(game_data_man::NEW_GAME)
            .write::<u32>(val)?;

        let current_ng = ClearCount.get()?.clamp(0, 7);
        NG_EVENT_IDS
            .iter()
            .enumerate()
            .try_for_each(|(i, &id)| event::set_event(id, i == current_ng as usize))
    }
});

unit_command!(TriggerNewGame {
    player_loaded_check()?;
    Ok(ResolvedPtr::GameMan
        .get()
        .add_offset(game_man::start_new_game())
        .write::<u8>(0x1)?)
});

unit_command!(ForceSave {
    player_loaded_check()?;
    Ok(ResolvedPtr::GameMan
        .get()
        .add_offset(game_man::force_save())
        .write::<u8>(0x1)?)
});

value_command!(FpsCap, f32 {
    get: {
        read::<f32>(Patch::FpsCap.add(0x3))
            .map(|val| (1.0_f32 / val).round())
    }

    set(val): {
        anyhow::ensure!(val.is_finite() && val > 0.0, "Enter an FPS cap above 0");
        Ok(write::<f32>(Patch::FpsCap.add(0x3), 1.0_f32 / val)?)
    }
});

toggle_command!(DisableLogos {
    is: {
        read::<[u8; 2]>(Patch::NoLogo)
            .map(|val| val != [0x74, 0x53])
    }

    set(state): {
        match state {
            false => write_bytes(Patch::NoLogo, &[0x74, 0x53])?,
            true => write_bytes(Patch::NoLogo, &[0x90, 0x90])?,
        }
        Ok(())
    }
});

toggle_command!(FreezeWorld {
    is: {
        read::<[u8; 2]>(Patch::PauseWorld)
            .map(|val| val != [0x0f, 0x84])
    }

    set(state): {
        match state {
            false => write_bytes(Patch::PauseWorld, &[0x0f, 0x84])?,
            true => write_bytes(Patch::PauseWorld, &[0x0f, 0x85])?,
        }
        Ok(())
    }
});

toggle_command!(MuteMusic {
    is: {
        read::<[u8; 4]>(Patch::MuteMusic)
            .map(|val| val != [0x0f, 0xb6, 0x48, 0x04])
    }

    set(state): {
        match state {
            false => write_bytes(Patch::MuteMusic, &[0x0f, 0xb6, 0x48, 0x04])?,
            true => write_bytes(Patch::MuteMusic, &[0x31, 0xc9, 0x90, 0x90])?,
        }
        Ok(())
    }
});

toggle_command!(DrawHitboxes {
    is: {
        Ok(game_state::is_flag(StateFlag::Hitboxes))
    }

    set(state): {
        game_state::set_flag(StateFlag::Hitboxes, state)?;
        if game_state::is_loaded() {
            DrawHitboxes.set_in_game(state)?;
        }
        Ok(())
    }
});

impl DrawHitboxes {
    pub fn get_in_game(&self) -> SysResult<bool> {
        ResolvedPtr::DamageManager
            .get()
            .add_offset(damage_manager::hitbox_view_a())
            .read::<u8>()
            .map(|val| val != 0x0)
    }
    pub fn set_in_game(&self, state: bool) -> SysResult {
        ResolvedPtr::DamageManager
            .get()
            .add_offset(damage_manager::hitbox_view_a())
            .write::<u8>(state as u8)
    }
}

toggle_command!(ShowAllGraces {
    is: {
        read::<u8>(Data::MapDbgFlags.add(map_dbg_flags::SHOW_ALL_GRACES))
            .map(|val| val != 0x0)
    }

    set(state): {
        Ok(write::<u8>(Data::MapDbgFlags.add(map_dbg_flags::SHOW_ALL_GRACES), state as u8)?)
    }
});

toggle_command!(ShowAllMaps {
    is: {
        read::<u8>(Data::MapDbgFlags.add(map_dbg_flags::SHOW_ALL_MAPS))
            .map(|val| val != 0x0)
    }

    set(state): {
        Ok(write::<u8>(Data::MapDbgFlags.add(map_dbg_flags::SHOW_ALL_MAPS), state as u8)?)
    }
});

toggle_command!(StutterFix {
    is: {
        Ok(game_state::is_flag(StateFlag::StutterFix))
    }

    set(state): {
        game_state::set_flag(StateFlag::StutterFix, state)?;
        if game_state::is_loaded() {
            StutterFix.set_in_game(state)?;
        }
        Ok(())
    }
});

impl StutterFix {
    pub fn get_in_game(&self) -> SysResult<bool> {
        ResolvedPtr::DlUserInputManagerImpl
            .get()
            .add_offset(dl_user_input_manager_impl::STEAM_INPUT)
            .read::<u8>()
            .map(|val| val != 0x0)
    }
    pub fn set_in_game(&self, state: bool) -> SysResult {
        ResolvedPtr::DlUserInputManagerImpl
            .get()
            .add_offset(dl_user_input_manager_impl::STEAM_INPUT)
            .write::<u8>(state as u8)
    }
}

toggle_command!(EffectsFpsFix {
    is: { crate::effects::is_fixed() }
    set(state): { Ok(crate::effects::fix(state)?) }
});

toggle_command!(FastDialogue {
    is: { Ok(game_state::is_flag(StateFlag::FastDialogue)) }
    set(state): {
        if game_state::is_loaded() {
            crate::dialogue::set_fast(state)?;
        }
        Ok(game_state::set_flag(StateFlag::FastDialogue, state)?)
    }
});

toggle_command!(NoMenuDelay {
    is: { Ok(game_state::is_flag(StateFlag::NoMenuDelay)) }
    set(state): {
        if game_state::is_loaded() {
            crate::scanned::skip_menu_delay(state)?;
        }
        Ok(game_state::set_flag(StateFlag::NoMenuDelay, state)?)
    }
});

/// Whether the game hands out achievements.
fn awards_achievements() -> SysResult<Pointer> {
    read_pointer(BasePointer::CsTrophyImp)
        .read_ptr(0x8)
        .add_offset(0x4c)
}
toggle_command!(DisableAchievements {
    is: { awards_achievements().read::<u8>().map(|val| val == 0) }
    set(state): { Ok(awards_achievements().write::<u8>(!state as u8)?) }
});

value_command!(GameSpeed, f32 {
    get: {
        ResolvedPtr::CsFlipperImp
            .get()
            .add_offset(cs_flipper_imp::game_speed())
            .read::<f32>()
    }

    set(val): {
        anyhow::ensure!(val.is_finite() && val >= 0.0, "The game speed can't be negative");
        Ok(ResolvedPtr::CsFlipperImp
            .get()
            .add_offset(cs_flipper_imp::game_speed())
            .write::<f32>(val)?)
    }
});

toggle_command!(MapInCombat {
    is: {
        read::<u8>(Patch::OpenMap).map(|val| val != 0x74)
    }

    set(state): {
        Ok(switch_both(
            state,
            |on| write::<u8>(Patch::OpenMap, if on { 0xeb } else { 0x74 }),
            |on| write_bytes(Patch::CloseMap, if on { &[0x90; 3] } else { &[0xff, 0x50, 0x60] }),
        )?)
    }
});

toggle_command!(TravelInDungeons {
    is: {
        read::<[u8; 5]>(Patch::CanFastTravel)
            .map(|val| val != [0x84, 0xc0, 0x0f, 0x94, 0xc0])
    }

    set(state): {
        match state {
            true => write_bytes(Patch::CanFastTravel, &[0xb0, 0x01, 0x90, 0x90, 0x90])?,
            false => write_bytes(Patch::CanFastTravel, &[0x84, 0xc0, 0x0f, 0x94, 0xc0])?,
        }
        Ok(())
    }
});

const AREA_MESSAGE_BYTES: [u8; 3] = [0x48, 0x8b, 0xcb];
toggle_command!(DisableAreaWelcomeMessage {
    is: {
        read::<[u8; 3]>(Patch::DisableAreaWelcomeMessage)
            .map(|val| val != AREA_MESSAGE_BYTES)
    }

    set(state): {
        let bytes = if state { [0xeb, 0x6, 0x90] } else { AREA_MESSAGE_BYTES };
        Ok(write::<[u8; 3]>(Patch::DisableAreaWelcomeMessage, bytes)?)
    }
});

macro_rules! impl_control_toggle {
    ($struct_name:ident, $control_flag:path) => {
    toggle_command!($struct_name {
            is: {
                is_control_disabled($control_flag)
            }

            set(state): {
                set_control($control_flag, state)
            }
        });
    };
}

impl_control_toggle!(DisableRoll, CaveAddr::DisableRollFlag);
impl_control_toggle!(DisableJump, CaveAddr::DisableJumpFlag);
impl_control_toggle!(DisableBackstep, CaveAddr::DisableBackstepFlag);

fn install_action_hook() -> SysResult {
    let location = CaveAddr::ActionHook;

    let mut fun = ASM.get_function("action_hook");

    fun.patch::<POINTER>("roll_flag", CaveAddr::DisableRollFlag);
    fun.patch::<POINTER>("jump_flag", CaveAddr::DisableJumpFlag);
    fun.patch::<POINTER>("backstep_flag", CaveAddr::DisableBackstepFlag);

    install_hook(&fun.bytes, location, Hook::SetRequestedAction, 5)
}

fn is_control_disabled(flag: impl Address) -> SysResult<bool> {
    read::<u8>(flag).map(|val| val != 0x0)
}

fn set_control(flag: impl Address, state: bool) -> anyhow::Result<()> {
    if state {
        install_action_hook()?;
    }
    Ok(write::<u8>(flag, state as u8)?)
}

toggle_command!(GuaranteedDrop {
    is: { crate::scanned::GUARANTEED_DROP.is() }
    set(state): { crate::scanned::GUARANTEED_DROP.set(state) }
});

toggle_command!(FullShopLineup {
    is: { crate::scanned::FULL_SHOP_LINEUP.is() }
    set(state): { crate::scanned::FULL_SHOP_LINEUP.set(state) }
});

toggle_command!(DrawPlayerSound {
    is: { crate::scanned::DRAW_PLAYER_SOUND.is() }
    set(state): {
        if state {
            crate::scanned::prepare_debug_text()?;
        }
        crate::scanned::DRAW_PLAYER_SOUND.set(state)
    }
});

toggle_command!(HideCharacters {
    is: { crate::scanned::groups_hidden(crate::scanned::group::CHARACTERS) }
    set(state): { crate::scanned::hide_groups(crate::scanned::group::CHARACTERS, state) }
});

toggle_command!(HideMap {
    is: { crate::scanned::map_hidden() }
    set(state): { crate::scanned::hide_map(state) }
});

toggle_command!(HideMelina {
    is: { Ok(game_state::is_flag(StateFlag::HideMelina)) }
    set(state): {
        if game_state::is_loaded() {
            match state {
                true => crate::melina::hide()?,
                false => crate::melina::show()?,
            }
        }
        Ok(game_state::set_flag(StateFlag::HideMelina, state)?)
    }
});

toggle_command!(DrawLowHit {
    is: { crate::scanned::hit_drawn(crate::scanned::HitDraw::Low) }
    set(state): { crate::scanned::draw_hits(crate::scanned::HitDraw::Low, state) }
});

toggle_command!(DrawHighHit {
    is: { crate::scanned::hit_drawn(crate::scanned::HitDraw::High) }
    set(state): { crate::scanned::draw_hits(crate::scanned::HitDraw::High, state) }
});

toggle_command!(DrawRagdolls {
    is: { crate::scanned::hit_drawn(crate::scanned::HitDraw::Ragdoll) }
    set(state): { crate::scanned::draw_hits(crate::scanned::HitDraw::Ragdoll, state) }
});

toggle_command!(DrawPoiseBars {
    is: { crate::scanned::poise_bars() }
    set(state): { crate::scanned::set_poise_bars(state) }
});

value_command!(CollisionDrawMode, u32 (display = "Collision Draw Mode") {
    get: { Ok(u32::from(crate::scanned::collision_mode()?)) }
    set(mode): {
        let max = crate::scanned::MAX_COLLISION_MODE;
        let mode = u8::try_from(mode).ok().filter(|mode| *mode <= max);
        let mode = mode.ok_or_else(|| anyhow::anyhow!("Collision draw mode goes from 0 to {max}"))?;
        crate::scanned::set_collision_mode(mode)
    }
});

toggle_command!(DrawNavigationRoute {
    is: { crate::scanned::flag(crate::scanned::navigation_route()?) }
    set(state): { crate::scanned::set_flag(crate::scanned::navigation_route()?, state) }
});

toggle_command!(AllTargetingView (display = "Targeting View (All Enemies)") {
    is: { crate::scanned::flag(crate::scanned::targeting_view()?) }
    set(state): { crate::scanned::set_flag(crate::scanned::targeting_view()?, state) }
});

toggle_command!(DisableEvents {
    is: { crate::scanned::flag(crate::scanned::events_disabled()?) }
    set(state): { crate::scanned::set_flag(crate::scanned::events_disabled()?, state) }
});

/// Field area and map debug offsets grew after 2.0.1.
fn after_2_0_1() -> bool {
    use veyveytool_memory::game_version::EldenRingVersion;
    veyveytool_memory::attached::version::<EldenRingVersion>()
        .is_none_or(|version| version > EldenRingVersion::Version2_0_1)
}

fn map_tiles(second: bool) -> SysResult<u64> {
    let offset = match (after_2_0_1(), second) {
        (false, false) => 0x60c,
        (false, true) => 0x60e,
        (true, false) => 0x61c,
        (true, true) => 0x61e,
    };
    Ok(u64::from(ResolvedPtr::FieldArea.get()?) + offset)
}

fn minimap() -> SysResult<u64> {
    use veyveytool_memory::game_version::EldenRingVersion::{self, *};
    let offset = match veyveytool_memory::attached::version::<EldenRingVersion>() {
        Some(version) if version <= Version1_6_0 => 0x7f098,
        Some(version) if version <= Version2_0_1 => 0xb3918,
        _ => 0xb3368,
    };
    Ok(u64::from(ResolvedPtr::FieldArea.get().read_ptr(0x10)?) + offset)
}

toggle_command!(DrawMapTiles {
    is: { crate::scanned::flag(map_tiles(false)?) }
    set(state): { crate::scanned::set_flag(map_tiles(false)?, state) }
});

toggle_command!(DrawMapTilesDetail (display = "Draw Map Tiles (Detail)") {
    is: { crate::scanned::flag(map_tiles(true)?) }
    set(state): {
        if state {
            crate::scanned::prepare_debug_text()?;
        }
        crate::scanned::set_flag(map_tiles(true)?, state)
    }
});

toggle_command!(DrawDebugMinimap (display = "Draw Debug Minimap") {
    is: { crate::scanned::flag(minimap()?) }
    set(state): {
        if state {
            crate::scanned::prepare_debug_text()?;
        }
        crate::scanned::set_flag(minimap()?, state)
    }
});

fn tiles_on_map() -> u64 {
    let offset: i32 = if after_2_0_1() { 6 } else { 5 };
    u64::from(Data::MapDbgFlags.add(offset))
}

toggle_command!(ShowMapTiles (display = "Show Tiles On Map") {
    is: { crate::scanned::flag(tiles_on_map()) }
    set(state): { crate::scanned::set_flag(tiles_on_map(), state) }
});

toggle_command!(DrawEvents {
    is: { crate::scanned::flag(crate::scanned::events_drawn()?) }
    set(state): { crate::scanned::draw_events(state) }
});

toggle_command!(NoMapPopups (display = "No Map Acquired Popups") {
    is: { crate::scanned::NO_MAP_POPUP.is() }
    set(state): { crate::scanned::NO_MAP_POPUP.set(state) }
});

/// TarnishedTool's default reach for the reduced targeting view, in meters.
const DEFAULT_TARGET_VIEW_DISTANCE: f32 = 100.;

toggle_command!(ReducedTargetingView (display = "Reduced Targeting View") {
    is: { crate::scanned::REDUCED_TARGET_VIEW.is() }
    set(state): {
        if state && crate::scanned::target_view_distance()? == 0. {
            crate::scanned::set_target_view_distance(DEFAULT_TARGET_VIEW_DISTANCE)?;
        }
        crate::scanned::REDUCED_TARGET_VIEW.set(state)
    }
});

value_command!(TargetingViewDistance, f32 (display = "Targeting View Distance") {
    get: { crate::scanned::target_view_distance() }
    set(distance): { crate::scanned::set_target_view_distance(distance) }
});
