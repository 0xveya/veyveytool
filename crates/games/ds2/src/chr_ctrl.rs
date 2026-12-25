use {
    crate::{
        enemy::{self, act_logger},
        offsets::{
            self,
            chr_ctrl::{boss_operator_offsets, chr_ai_manipulator_offsets},
            code_cave::CaveAddr,
        },
        speffect::{SpEffect, apply_speffect},
    },
    anyhow::{Context, ensure},
    veyveytool_game::{
        command::NOTHING_TO_REPEAT,
        pointer_cache::{PointerCache, PointerKey},
    },
    veyveytool_memory::{
        address::{ChainReadExt, Pointer},
        sys::{read, read_pointer, sys_error::SysResult, write, write_address},
    },
};

pub struct ChrCtrl {
    pub base: Pointer,
    pub pointers: PointerCache<ResolvedChrPtr>,
}

#[derive(Clone, Copy, Debug)]
pub struct Resistance {
    pub current: f32,
    pub max: f32,
    pub immune: bool,
}

impl ChrCtrl {
    pub fn get_hp(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ctrl::HEALTH)
    }

    pub fn set_hp(&mut self, val: i32) -> SysResult {
        let max = self.max_hp()?;
        write::<i32>(self.base + offsets::chr_ctrl::HEALTH, val.min(max))
    }

    pub fn get_hp_pct(&mut self) -> SysResult<f32> {
        let current = self.get_hp()?;
        let max = self.max_hp()?;
        if max == 0 {
            return Ok(0.0);
        }
        Ok((current as f32 / max as f32) * 100.0)
    }

    pub fn set_hp_pct(&mut self, pct: f32) -> anyhow::Result<()> {
        let hp = veyveytool_game::health::from_percent(pct, self.max_hp()?)?;
        Ok(self.set_hp(hp)?)
    }

    pub fn get_min_hp(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ctrl::MIN_HEALTH)
    }

    pub fn set_min_hp(&mut self, val: i32) -> SysResult {
        write::<i32>(self.base + offsets::chr_ctrl::MIN_HEALTH, val)
    }

    pub fn max_hp(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ctrl::MAX_HEALTH)
    }

    /// The most health that hollowing leaves.
    pub fn hollowed_max_hp(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ctrl::HOLLOWED_MAX_HEALTH)
    }

    pub fn stamina(&mut self) -> SysResult<i32> {
        read::<i32>(self.base + offsets::chr_ctrl::STAMINA)
    }

    pub fn set_stamina(&mut self, val: i32) -> SysResult {
        write::<i32>(self.base + offsets::chr_ctrl::STAMINA, val)
    }

    /// How fast it moves, 1.0 is normal.
    pub fn speed(&mut self) -> SysResult<f32> {
        read::<f32>(self.base + offsets::chr_ctrl::SPEED)
    }

    pub fn set_speed(&mut self, val: f32) -> anyhow::Result<()> {
        ensure!(val.is_finite() && val >= 0., "The speed can't be negative");
        Ok(write::<f32>(self.base + offsets::chr_ctrl::SPEED, val)?)
    }

    pub fn set_no_hit(&mut self, state: bool) -> SysResult {
        let flags = self.get_ptr(ResolvedChrPtr::Flags)?;
        let now = read::<u8>(flags)?;
        write::<u8>(flags, if state { now | 1 } else { now & !1 })
    }

    /// Poison, toxic and bleed.
    pub fn resistances(&mut self) -> SysResult<[Resistance; 3]> {
        // Each is what's there, a value between, and the most.
        let [poison, _, max_poison, bleed, _, max_bleed] =
            read::<[f32; 6]>(self.base + offsets::chr_ctrl::POISON)?;
        let [toxic, _, max_toxic] = read::<[f32; 3]>(self.base + offsets::chr_ctrl::TOXIC)?;
        let [.., against_poison, against_bleed] = self.percent_resisted()?;
        let meter = |current, max, percent| Resistance {
            current,
            max,
            immune: percent == 100,
        };
        Ok([
            meter(poison, max_poison, against_poison),
            meter(toxic, max_toxic, against_poison),
            meter(bleed, max_bleed, against_bleed),
        ])
    }

    /// Damage taken from magic, lightning, fire and dark, 1.0 is full damage.
    pub fn defenses(&mut self) -> SysResult<[f32; 4]> {
        let [magic, lightning, fire, dark, ..] = self.percent_resisted()?;
        Ok([magic, lightning, fire, dark].map(|percent| 1. - percent as f32 / 100.))
    }

    fn percent_resisted(&mut self) -> SysResult<[i32; 6]> {
        self.get_ptr(ResolvedChrPtr::Params)
            .add_offset(offsets::chr_ctrl::RESISTANCES)
            .read()
    }

    pub fn is_no_death(&mut self) -> bool {
        self.get_min_hp().map(|val| val == 1).unwrap_or_default()
    }

    pub fn set_no_death(&mut self, state: bool) -> SysResult {
        let val = if state { 1 } else { -99999 };
        self.set_min_hp(val)
    }

    pub fn coords(&mut self) -> SysResult<[f32; 3]> {
        read::<[f32; 3]>(self.base + offsets::chr_ctrl::COORDS)
    }

    /// The angle it faces, as [`crate::camera::player`] gives yours.
    pub fn facing(&mut self) -> SysResult<Option<f32>> {
        let [x, _, z] = read::<[f32; 3]>(self.base + offsets::chr_ctrl::FORWARD)?;
        let faces = (0.9..1.1).contains(&x.hypot(z));
        Ok(faces.then(|| (-x).atan2(-z)))
    }

    pub fn get_distance(&mut self, other: &mut ChrCtrl) -> SysResult<f32> {
        let self_pos = self.coords()?;
        let other_pos = other.coords()?;
        Ok(((other_pos[0] - self_pos[0]).powi(2)
            + (other_pos[1] - self_pos[1]).powi(2)
            + (other_pos[2] - self_pos[2]).powi(2))
        .sqrt())
    }

    pub fn chr_id(&mut self) -> SysResult<i32> {
        self.get_ptr(ResolvedChrPtr::Params)
            .add_offset(offsets::chr_ctrl::CHR_ID)
            .read::<i32>()
    }

    pub fn poise(&mut self) -> SysResult<f32> {
        read::<f32>(self.base + offsets::chr_ctrl::POISE)
    }

    pub fn max_poise(&mut self) -> SysResult<f32> {
        read::<f32>(self.base + offsets::chr_ctrl::MAX_POISE)
    }

    pub fn posture(&mut self) -> SysResult<f32> {
        read::<f32>(self.base + offsets::chr_ctrl::POSTURE)
    }

    pub fn max_posture(&mut self) -> SysResult<f32> {
        read::<f32>(self.base + offsets::chr_ctrl::MAX_POSTURE)
    }

    pub fn name_from_chr_id(&mut self) -> &'static str {
        crate::resources::chr_names::CHR_NAMES
            .get(&self.chr_id().unwrap_or_default())
            .map_or("", |v| *v)
    }

    pub fn last_act(&mut self) -> Option<i32> {
        let chr_ai = self.get_ptr(ResolvedChrPtr::ChrAi).ok()?;
        act_logger().get(chr_ai.address)
    }

    pub fn repeat_action(&mut self, act_id: i32) -> SysResult {
        let chr_ai = self.get_ptr(ResolvedChrPtr::ChrAi)?;
        write_address(CaveAddr::ForceActChrAi, chr_ai)?;
        write::<i32>(CaveAddr::ForceActId, act_id)?;
        write::<u8>(CaveAddr::ForceActFlag, 0x1)
    }

    pub fn apply_speffect(&mut self, speffect: SpEffect) -> anyhow::Result<()> {
        let speffect_ctrl = self.get_ptr(ResolvedChrPtr::SpEffectCtrl)?;
        apply_speffect(speffect_ctrl, speffect)
    }

    pub fn repeat_last_action(&mut self, state: bool) -> anyhow::Result<()> {
        if state {
            let act = self.last_act().context(NOTHING_TO_REPEAT)?;
            self.repeat_action(act)?;
        } else {
            write::<u8>(CaveAddr::ForceActFlag, 0x0)?;
        }
        Ok(())
    }

    /// The id of the attack it is made to repeat.
    pub fn repeated_action(&mut self) -> SysResult<Option<i32>> {
        if !self.is_action_repeating()? {
            return Ok(None);
        }
        read::<i32>(CaveAddr::ForceActId).map(Some)
    }

    pub fn is_action_repeating(&mut self) -> SysResult<bool> {
        let chr_ai = self.get_ptr(ResolvedChrPtr::ChrAi)?;
        Ok(read::<u8>(CaveAddr::ForceActFlag).map(|val| val == 0x1)?
            && read::<u64>(CaveAddr::ForceActChrAi).map(|chr| chr == chr_ai)?)
    }

    pub fn is_ai_disabled(&mut self) -> SysResult<bool> {
        let chr_ai = self.get_ptr(ResolvedChrPtr::ChrAi)?;
        enemy::is_chr_ai_disabled(chr_ai)
    }

    pub fn set_disable_ai(&mut self, state: bool) -> SysResult {
        let chr_ai = self.get_ptr(ResolvedChrPtr::ChrAi)?;
        enemy::set_disable_chr_ai(chr_ai, state)
    }
}

impl ChrCtrl {
    pub fn new(pointer: Pointer) -> Self {
        ChrCtrl {
            base: pointer,
            pointers: PointerCache::new_with_base(pointer),
        }
    }

    pub fn is_valid_chr(&mut self) -> SysResult<bool> {
        if self.base == 0 {
            return Ok(false);
        }

        let health = self.get_hp()?;
        let max_health = self.max_hp()?;
        Ok(health >= 0
            && max_health > 0
            && health < 10000000
            && max_health < 10000000
            && (health as f32) < (max_health as f32) * 1.5)
    }

    pub fn get_ptr(&mut self, pointer: ResolvedChrPtr) -> SysResult<Pointer> {
        self.pointers.lookup(pointer)
    }
}

#[derive(Debug, Hash, Eq, PartialEq, Clone, Copy, strum::EnumCount)]
pub enum ResolvedChrPtr {
    Stats,
    Params,
    BossOperator,
    ChrAiManipulator,
    ChrAi,
    SpEffectCtrl,
    Flags,
    Position,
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
            ResolvedChrPtr::Stats => read_pointer(base + offsets::chr_ctrl::STATS_PTR),
            ResolvedChrPtr::Params => read_pointer(base + offsets::chr_ctrl::PARAMS_PTR),
            ResolvedChrPtr::SpEffectCtrl => {
                read_pointer(base + offsets::chr_ctrl::CHR_SPEFFECT_CTRL)
            }
            ResolvedChrPtr::Flags => read_pointer(base + offsets::chr_ctrl::FLAGS_PTR),
            ResolvedChrPtr::Position => read_pointer(base + offsets::chr_ctrl::POSITION_CTRL),
            ResolvedChrPtr::BossOperator => read_pointer(base + offsets::chr_ctrl::BOSS_OPERATOR),
            ResolvedChrPtr::ChrAiManipulator => cache
                .lookup(ResolvedChrPtr::BossOperator)
                .read_ptr(boss_operator_offsets::CHR_AI_MANIPULATOR),
            ResolvedChrPtr::ChrAi => cache
                .lookup(ResolvedChrPtr::ChrAiManipulator)
                .read_ptr(chr_ai_manipulator_offsets::CHR_AI),
        }
    }
}
