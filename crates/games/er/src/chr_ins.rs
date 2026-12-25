use {
    crate::{
        ai::add_cool_time,
        emevd,
        mem::*,
        obj_refs::TARGET,
        offsets::{
            self,
            chr_ins::*,
            code_cave::CaveAddr,
            module_offsets::{BasePointer, Function},
            world_chr_man,
        },
        pointer_cache::ResolvedPtr,
        resources::ASM,
    },
    anyhow::ensure,
    std::time::Duration,
    veyveytool_game::{
        command::NOTHING_TO_REPEAT,
        effects::{self, ActiveEffect},
        pointer_cache::{PointerCache, PointerKey},
    },
    veyveytool_memory::asm::DWORD,
    veyveytool_memory::{
        address::{ChainReadExt, POINTER, Pointer},
        sys::{call::Arg, read, read_pointer, sys_error::SysResult, write_address},
    },
};

pub struct ChrIns {
    pub base: Pointer,
    pub pointers: PointerCache<ResolvedChrPtr>,
}

impl ChrIns {
    pub(crate) fn flags(&self) -> SysResult<Pointer> {
        Ok(self.base + offsets::chr_ins::debug_flags())
    }

    /// The game's live effect chain.
    pub fn active_effects(&mut self) -> anyhow::Result<Vec<ActiveEffect>> {
        let mut effects = Vec::new();
        self.any_effect(|effect| {
            effects.push(effect);
            false
        })?;
        Ok(effects)
    }

    fn any_effect(&mut self, matches: impl FnMut(ActiveEffect) -> bool) -> anyhow::Result<bool> {
        let first = self
            .get_ptr(ResolvedChrPtr::SpecialEffect)
            .read_ptr(speffect_offsets::HEAD)?;
        effects::any::<0x4c>(first, &SPEFFECT_ENTRY, matches)
    }

    pub fn get_current_hp(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(data_offsets::HEALTH)
            .read::<i32>()
    }

    pub fn get_max_hp(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(data_offsets::MAX_HEALTH)
            .read::<i32>()
    }

    pub fn set_hp(&mut self, val: i32) -> SysResult {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(data_offsets::HEALTH)
            .write::<i32>(val)
    }

    pub fn get_hp_pct(&mut self) -> SysResult<f32> {
        let current = self.get_current_hp()?;
        let max = self.get_max_hp()?;
        if max == 0 {
            return Ok(0.0);
        }
        Ok((current as f32 / max as f32) * 100.0)
    }

    pub fn set_hp_pct(&mut self, pct: f32) -> anyhow::Result<()> {
        let hp = veyveytool_game::health::from_percent(pct, self.get_max_hp()?)?;
        Ok(self.set_hp(hp)?)
    }

    pub fn set_no_death(&mut self, state: bool) -> SysResult {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(offsets::chr_ins::data_flags())
            .set_bit(bit_flags::NO_DEATH, state)
    }

    pub fn is_no_death(&mut self) -> SysResult<bool> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(offsets::chr_ins::data_flags())
            .is_bit_set(bit_flags::NO_DEATH)
    }

    pub fn set_no_damage(&mut self, state: bool) -> SysResult {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(offsets::chr_ins::data_flags())
            .set_bit(bit_flags::NO_DAMAGE, state)
    }

    pub fn is_no_damage(&mut self) -> SysResult<bool> {
        self.get_ptr(ResolvedChrPtr::DataModule)
            .add_offset(offsets::chr_ins::data_flags())
            .is_bit_set(bit_flags::NO_DAMAGE)
    }

    pub fn get_max_poise(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(super_armor_offsets::MAX_POISE)
            .read::<f32>()
    }

    pub fn get_current_poise(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(super_armor_offsets::CURRENT_POISE)
            .read::<f32>()
    }

    pub fn get_poise_timer(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::SuperArmorModule)
            .add_offset(super_armor_offsets::POISE_TIMER)
            .read::<f32>()
    }

    pub fn get_current_animation(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::TimeActModule)
            .add_offset(time_act_offsets::ANIMATION_ID)
            .read::<i32>()
    }

    pub fn get_last_act(&mut self) -> SysResult<u8> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::last_act())
            .read::<u8>()
    }

    pub fn set_repeat_last_act(&mut self, state: bool) -> anyhow::Result<()> {
        let val = if state { self.get_last_act()? } else { 0x0 };
        ensure!(!state || val != 0, NOTHING_TO_REPEAT);
        Ok(self
            .get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::force_act())
            .write::<u8>(val)?)
    }

    pub fn is_repeat_act(&mut self) -> SysResult<bool> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::force_act())
            .read::<u8>()
            .map(|val| val != 0x0)
    }

    /// The act it is made to repeat.
    pub fn repeating_act(&mut self) -> SysResult<Option<u8>> {
        let act = self
            .get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::force_act())
            .read::<u8>()?;
        Ok((act != 0).then_some(act))
    }

    pub fn repeat_act(&mut self, act: u8) -> SysResult {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::force_act())
            .write::<u8>(act)
    }

    /// Makes the AI run `act` once: repeats it until the AI reports it as its
    /// last act (at most 5 s). Repeating is turned off again however the wait
    /// ends; a wait error wins over a cleanup error.
    pub fn force_act(&mut self, act: u8) -> anyhow::Result<()> {
        const TIMEOUT: Duration = Duration::from_secs(5);
        self.repeat_act(act)?;
        let start = std::time::Instant::now();
        let waited = loop {
            match self.get_last_act() {
                Ok(last) if last == act => break Ok(()),
                Err(e) => break Err(anyhow::Error::from(e)),
                Ok(_) if start.elapsed() > TIMEOUT => {
                    break Err(anyhow::anyhow!(
                        "The enemy didn't start act {act} within {TIMEOUT:?}"
                    ));
                }
                Ok(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let cleared = self.set_repeat_last_act(false);
        waited.and(cleared)
    }

    pub fn set_disable_ai(&mut self, state: bool) -> SysResult {
        self.get_ptr(ResolvedChrPtr::CtrlFlags)
            .set_bit(bit_flags::DISABLE_AI, state)
    }

    pub fn is_disable_ai(&mut self) -> SysResult<bool> {
        self.get_ptr(ResolvedChrPtr::CtrlFlags)
            .is_bit_set(bit_flags::DISABLE_AI)
    }

    pub fn get_animation_speed(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::BehaviourModule)
            .add_offset(behavior_offsets::ANIMATION_SPEED)
            .read::<f32>()
    }

    pub fn set_animation_speed(&mut self, val: f32) -> SysResult {
        self.get_ptr(ResolvedChrPtr::BehaviourModule)
            .add_offset(behavior_offsets::ANIMATION_SPEED)
            .write::<f32>(val)
    }

    pub fn local_coords(&mut self) -> SysResult<[f32; 3]> {
        self.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(offsets::chr_ins::physics_offsets::COORDS)
            .read::<[f32; 3]>()
    }

    /// The angle it faces, where 0 is -Z. It's the player's map angle too.
    pub fn facing(&mut self) -> SysResult<f32> {
        let [_, y, _, w] = self
            .get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(offsets::chr_ins::physics_offsets::ORIENTATION)
            .read::<[f32; 4]>()?;
        Ok(2. * y.atan2(w))
    }

    pub fn hurtbox_radius(&mut self) -> SysResult<f32> {
        self.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(offsets::chr_ins::physics_offsets::HURT_CAPSULE_RADIUS)
            .read::<f32>()
    }

    pub fn get_distance(&mut self, other: &mut ChrIns) -> SysResult<f32> {
        let self_pos = self.local_coords()?;
        let other_pos = other.local_coords()?;
        let distance = ((other_pos[0] - self_pos[0]).powi(2)
            + (other_pos[1] - self_pos[1]).powi(2)
            + (other_pos[2] - self_pos[2]).powi(2))
        .sqrt();
        Ok(distance - self.hurtbox_radius()? - other.hurtbox_radius()?)
    }

    pub fn block_id(&mut self) -> SysResult<u32> {
        read::<u32>(self.base + offsets::chr_ins::BLOCK_ID)
    }

    pub fn set_local_coords(&mut self, coords: [f32; 3]) -> SysResult {
        self.get_ptr(ResolvedChrPtr::PhysicsModule)
            .add_offset(offsets::chr_ins::physics_offsets::COORDS)
            .write(coords)
    }

    pub fn set_speffect(&mut self, speffect_id: u32) -> anyhow::Result<()> {
        let args = [Arg::Ptr(self.base), Arg::U32(speffect_id)];

        run_game_function(Function::SetSpeffect, &args)
    }

    pub fn remove_speffect(&mut self, speffect_id: u32) -> anyhow::Result<()> {
        let speffect_ptr = self.get_ptr(ResolvedChrPtr::SpecialEffect)?;
        let args = [Arg::Ptr(speffect_ptr), Arg::U32(speffect_id)];

        run_game_function(Function::RemoveSpeffect, &args)
    }

    /// Walks the same guarded chain as [`active_effects`](Self::active_effects).
    pub fn has_speffect(&mut self, speffect_id: u32) -> anyhow::Result<bool> {
        self.any_effect(|effect| effect.id == speffect_id)
    }

    pub fn reset_position(&mut self) -> anyhow::Result<()> {
        emevd::reset_character_position(self.entity_id()?)
    }

    pub fn add_cool_time(&mut self, animation_id: u32) -> anyhow::Result<()> {
        let ai_think = self.get_ptr(ResolvedChrPtr::AiThink)?;
        add_cool_time(ai_think, animation_id)
    }

    pub fn force_animation_playback(
        &mut self,
        animation_id: u32,
        should_loop: bool,
        should_wait_for_completion: bool,
        ignore_wait_for_transition: bool,
    ) -> anyhow::Result<()> {
        emevd::force_animation_playback(
            self.entity_id()?,
            animation_id,
            should_loop,
            should_wait_for_completion,
            ignore_wait_for_transition,
        )
    }

    pub fn set_as_target(self) -> SysResult {
        let owner = self.pointers.owner();
        if owner != veyveytool_memory::attached::generation() {
            return Err(veyveytool_memory::sys::sys_error::SysError::NotAttached);
        }
        write_address(CaveAddr::SavedTargetPointer, self.base)?;
        TARGET.replace_at(owner, self)
    }

    pub fn chr_id(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ins::CHR_ID)
    }

    pub fn handle(&mut self) -> SysResult<Pointer> {
        read_pointer(self.base + offsets::chr_ins::HANDLE)
    }

    pub fn entity_id(&mut self) -> SysResult<u32> {
        read::<u32>(self.base + offsets::chr_ins::entity_id())
    }

    pub fn npc_think_param_id(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::AiThink)
            .add_offset(ai_think_offsets::NPC_THINK_PARAM_ID)
            .read::<i32>()
    }
}

impl ChrIns {
    pub fn new(pointer: Pointer) -> Self {
        ChrIns {
            base: pointer,
            pointers: PointerCache::new_with_base(pointer),
        }
    }

    pub fn from_handle(handle: Pointer) -> Option<Self> {
        if handle == 0 {
            return None;
        }

        let pool_index = ((handle.address >> 20) & 0xff) as i32;
        let slot_index = (handle.address & 0xfffff) as i32;
        let pointer = ResolvedPtr::WorldChrMan
            .get()
            .read_ptr(world_chr_man::chr_set_pool() + pool_index * 8)
            .read_ptr(world_chr_man::chr_set_offsets::CHR_SET_ENTRIES)
            .read_ptr(slot_index * 16)
            .unwrap_or_default();
        if pointer != 0 {
            Some(Self::new(pointer))
        } else {
            None
        }
    }

    pub fn from_entity_id(entity_id: u32) -> anyhow::Result<Self> {
        let mut fun = ASM.get_function("chr_ins_from_entity_id");

        fun.patch::<POINTER>("world_chr_man", BasePointer::WorldChrMan);
        fun.patch::<DWORD>("entity_id", entity_id);
        fun.patch::<POINTER>("fn_chr_ins", Function::GetChrInsByEntityId);
        fun.patch::<POINTER>("looked_up", CaveAddr::LookedUpEntityId);

        run_custom_function(fun)?;

        let pointer = read_pointer(CaveAddr::LookedUpEntityId)?;
        ensure!(!pointer.is_null(), "Character {entity_id} is not loaded");
        Ok(Self::new(pointer))
    }

    pub fn get_ptr(&mut self, pointer: ResolvedChrPtr) -> SysResult<Pointer> {
        self.pointers.lookup(pointer)
    }
}

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, strum::EnumCount)]
pub enum ResolvedChrPtr {
    Modules,
    DataModule,
    SuperArmorModule,
    TimeActModule,
    BehaviourModule,
    PhysicsModule,
    RideModule,
    SpecialEffect,
    ComManipulator,
    AiThink,
    ChrCtrl,
    CtrlFlags,
}

impl PointerKey for ResolvedChrPtr {
    veyveytool_game::pointer_key_index!();

    fn lookup(
        cache: &mut PointerCache<Self>,
        key: Self,
        base: Option<Pointer>,
    ) -> SysResult<Pointer>
    where
        Self: Sized,
    {
        let base = base.unwrap();

        match key {
            ResolvedChrPtr::Modules => read_pointer(base + offsets::chr_ins::MODULES),
            ResolvedChrPtr::DataModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_DATA_MODULE),
            ResolvedChrPtr::SuperArmorModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_SUPER_ARMOR_MODULE),
            ResolvedChrPtr::TimeActModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_TIME_ACT_MODULE),
            ResolvedChrPtr::BehaviourModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_BEHAVIOR_MODULE),
            ResolvedChrPtr::PhysicsModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_PHYSICS_MODULE),
            ResolvedChrPtr::RideModule => cache
                .lookup(ResolvedChrPtr::Modules)
                .read_ptr(offsets::chr_ins::CHR_RIDE_MODULE),
            ResolvedChrPtr::SpecialEffect => read_pointer(base + offsets::chr_ins::SPECIAL_EFFECT),
            ResolvedChrPtr::ComManipulator => {
                read_pointer(base + offsets::chr_ins::com_manipulator())
            }
            ResolvedChrPtr::AiThink => cache.lookup(ResolvedChrPtr::ComManipulator).read_ptr(0xc0),
            ResolvedChrPtr::ChrCtrl => read_pointer(base + offsets::chr_ins::CHR_CTRL),
            ResolvedChrPtr::CtrlFlags => cache
                .lookup(ResolvedChrPtr::ChrCtrl)
                .read_ptr(0xc8)
                .add_offset(0x24),
        }
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        veyveytool_memory::{
            game_version::{EldenRingVersion, GameVersion},
            testing::FakeGame,
        },
    };

    const CHR: u64 = 0x5000_0000;
    const EFFECTS: u64 = 0x6000_0000;
    const FIRST: u64 = 0x7000_0000;
    const SECOND: u64 = 0x7000_1000;

    /// A character with two effects; `last_next` is where the second points.
    fn game(last_next: u64) -> FakeGame {
        let mut game = FakeGame::new(GameVersion::EldenRing(EldenRingVersion::Version2_7_2));
        game.put(CHR + offsets::chr_ins::SPECIAL_EFFECT as u64, EFFECTS)
            .put(EFFECTS + speffect_offsets::HEAD as u64, FIRST);
        for (node, id, next) in [(FIRST, 10u32, SECOND), (SECOND, 20, last_next)] {
            game.put(node + SPEFFECT_ENTRY.id, id)
                .put(node + SPEFFECT_ENTRY.next, next)
                .put(node + SPEFFECT_ENTRY.time_left, 1.5f32)
                .put(node + SPEFFECT_ENTRY.duration, 3.0f32);
        }
        game
    }

    #[test]
    fn walks_the_effect_chain() {
        let (effects, _) = game(0).run(|| ChrIns::new(Pointer::from(CHR)).active_effects());
        let effects = effects.unwrap();
        assert_eq!(effects.iter().map(|e| e.id).collect::<Vec<_>>(), [10, 20]);
        assert_eq!(effects[1].time_left, 1.5);
        assert_eq!(effects[1].duration, 3.0);
    }

    #[test]
    fn its_orientation_gives_the_angle_it_faces() {
        use offsets::chr_ins::{CHR_PHYSICS_MODULE, MODULES, physics_offsets};
        const MODULE_LIST: u64 = 0x6100_0000;
        const PHYSICS: u64 = 0x6200_0000;
        let mut game = game(0);
        let half = 1.735f32 / 2.;
        game.put(CHR + MODULES as u64, MODULE_LIST)
            .put(MODULE_LIST + CHR_PHYSICS_MODULE as u64, PHYSICS)
            .put(
                PHYSICS + physics_offsets::ORIENTATION as u64,
                [0f32, half.sin(), 0., half.cos()],
            );
        let (facing, _) = game.run(|| ChrIns::new(Pointer::from(CHR)).facing());
        assert!((facing.unwrap() - 1.735).abs() < 1e-5);
    }

    #[test]
    fn a_looping_chain_is_an_error() {
        let (effects, _) = game(FIRST).run(|| ChrIns::new(Pointer::from(CHR)).active_effects());
        assert!(effects.is_err());
    }

    /// The game calls the functions in front of the flags.
    #[test]
    fn debug_flags_come_after_the_function_pointers() {
        for (version, flags) in [
            (EldenRingVersion::Version2_6_2, 0x530),
            (EldenRingVersion::Version2_7_0, 0x538),
            (EldenRingVersion::Version2_7_2, 0x538),
        ] {
            let mut game = FakeGame::new(GameVersion::EldenRing(version));
            game.put(CHR + flags - 8, 0x1_403f_9060u64);
            game.put(CHR + flags, 0u64);
            let (set, game) = game.run(|| {
                let character = ChrIns::new(Pointer::from(CHR));
                character.flags().set_bit(bit_flags::NO_HIT, true)
            });
            set.unwrap();
            let after = game.bytes(CHR + flags - 8, 16).unwrap();
            assert_eq!(after[..8], 0x1_403f_9060u64.to_le_bytes(), "{version:?}");
            assert_eq!(after[8..], 8u64.to_le_bytes(), "{version:?}");
        }
    }
}
