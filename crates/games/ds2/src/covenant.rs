use {
    crate::{chr_ctrl::ResolvedChrPtr, offsets::chr_ctrl::stats_offsets, player::player},
    strum::Display,
    veyveytool_memory::{address::ChainReadExt, sys::sys_error::SysResult},
};

pub struct Covenant;

impl std::fmt::Display for Covenant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Covenant: {}", Self.get().unwrap_or_default())
    }
}

impl Covenant {
    pub fn get(&self) -> SysResult<CovenantKind> {
        player()?
            .get_ptr(ResolvedChrPtr::Stats)
            .add_offset(stats_offsets::COVENANT)
            .read::<u8>()
            .map(|val| CovenantKind::try_from(val).unwrap_or_default())
    }

    pub fn set(&self, covenant: CovenantKind) -> SysResult {
        player()?
            .get_ptr(ResolvedChrPtr::Stats)
            .add_offset(stats_offsets::COVENANT)
            .write::<u8>(covenant as u8)
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Default, PartialEq, Display)]
#[strum(serialize_all = "title_case")]
pub enum CovenantKind {
    #[default]
    None = 0x0,
    HeirsOfTheSun = 0x1,
    BlueSentinels = 0x2,
    BrotherhoodOfBlood = 0x3,
    WayOfBlue = 0x4,
    RatKing = 0x5,
    BellKeepers = 0x6,
    DragonRemnants = 0x7,
    CompanyOfChampions = 0x8,
    PilgrimsOfDark = 0x9,
}

impl TryFrom<u8> for CovenantKind {
    type Error = ();
    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            0 => Ok(Self::None),
            1 => Ok(Self::HeirsOfTheSun),
            2 => Ok(Self::BlueSentinels),
            3 => Ok(Self::BrotherhoodOfBlood),
            4 => Ok(Self::WayOfBlue),
            5 => Ok(Self::RatKing),
            6 => Ok(Self::BellKeepers),
            7 => Ok(Self::DragonRemnants),
            8 => Ok(Self::CompanyOfChampions),
            9 => Ok(Self::PilgrimsOfDark),
            _ => Err(()),
        }
    }
}
