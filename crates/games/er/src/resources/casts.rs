//! Who fights for a boss, by the parameters that recorded fights know them by.
use super::entity_ids::*;

/// The NPC parameter of each body in the table of phases, as the maps place it.
pub const NPC_PARAMS: &[(u32, u32)] = &[
    (MARGIT_BOSS, 21_300_014),
    (GODRICK, 47_500_014),
    (RADAHN, 47_300_040),
    (RENNALA_P1, 20_300_024),
    (RENNALA_P2, 20_310_024),
    (LORETTA_MANOR, 32_520_921),
    (LORETTA_HALIGTREE, 32_520_054),
    (DTS_BOSS, 32_500_033),
    (MORGOTT, 21_300_534),
    (GODFREY, 47_200_070),
    (HOARAH_LOUX, 47_210_070),
    (NIALL, 30_500_051),
    (FIRE_GIANT_P1, 47_600_050),
    (FIRE_GIANT_P2, 47_601_050),
    (CLERGYMAN, 21_100_072),
    (MALIKETH, 21_101_072),
    (MOHG_LOB, 48_000_068),
    (FORTISSAX, 45_110_066),
    (ASTEL, 46_200_062),
    (NOBLE_MANOR, 35_700_038),
    (NOBLE_DUO, 35_700_172),
    (APOSTLE_DUO, 35_600_172),
    (PLACIDUSAX, 45_200_072),
    (GOD_SERPENT, 47_100_038),
    (RYKARD, 47_101_038),
    (MALENIA, 21_200_056),
    (RADAGON, 21_900_078),
    (ELDEN_BEAST, 22_000_078),
    (DANCING_LION, 52_100_088),
    (RELLANA, 53_000_082),
    (GAIUS, 50_000_092),
    (SCADUTREE_P1, 52_300_096),
    (SCADUTREE_P1_HEALTH, 52_300_196),
    (SCADUTREE_P2, 52_300_296),
    (SCADUTREE_P2_HEALTH, 52_300_496),
    (SCADUTREE_P3, 52_300_396),
    (SCADUTREE_P3_HEALTH, 52_300_596),
    (PUTRESCENT_KNIGHT, 50_200_087),
    (MIDRA_P1, 50_500_086),
    (MIDRA_P2, 50_510_086),
    (ROMINA, 50_300_094),
    (METYR, 52_000_097),
    (MESSMER_P1, 51_300_099),
    (MESSMER_P2, 51_301_099),
    (CONSORT_P1, 52_200_089),
    (CONSORT_P2, 52_201_089),
    (BAYLE, 51_200_085),
];

/// Bosses that are one fight and come one after the other, by the flag of that
/// fight. The table of phases has them apart.
pub const IN_A_ROW: &[(u32, &[(&str, u32)])] = &[(
    19000800,
    &[("Radagon", RADAGON), ("Elden Beast", ELDEN_BEAST)],
)];

/// Those who fight for a boss that is never seen and only has the health bar, by the
/// flag of the fight.
pub const STAND_INS: &[(u32, &[u32])] = &[
    // Godskin Duo.
    (13000850, &[35_600_172, 35_700_172]),
    // Dragonkin Soldier of Nokstella.
    (12010800, &[46_500_060, 46_500_160]),
    // The Erdtree Avatar in the Mountaintops, of which there are several.
    (1052560800, &[48_100_150]),
];

/// Those who fight beside a boss as a part of its attacks, by the flag of the fight.
pub const HELPERS: &[(u32, &[u32])] = &[
    // The large serpent that Messmer turns into, and the small ones.
    (21010800, &[51_400_099, 51_410_099]),
    // Putrescent Knight.
    (22000800, &[50_200_187]),
];
