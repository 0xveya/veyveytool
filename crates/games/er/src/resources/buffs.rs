//! Which effects are buffs that a player gives themselves.

/// The effects that food, greases, aromatics and other items, the tears of the
/// wondrous physick and spells leave on whoever uses them, each named after what
/// gives it. From `EquipParamGoods`, `Magic`, `Bullet` and `SpEffectParam` in the
/// game's `regulation.bin`.
///
/// What only gives light, such as the lantern and Starlight, isn't here. Neither is
/// anything that is over at once, or that harms, such as the blood that some spells
/// cost. The left ones of two numbers for a grease are for the right hand.
#[rustfmt::skip]
const BUFFS: &[i64] = &[
    // Greases.
    3_140, 3_144, // Freezing Grease
    3_142, 3_146, // Drawstring Freezing Grease
    3_150, 3_154, // Soporific Grease
    3_152, 3_156, // Drawstring Soporific Grease
    3_160, 3_162, // Fire Grease
    3_161, 3_163, // Drawstring Fire Grease
    3_165, 3_167, // Lightning Grease
    3_166, 3_168, // Drawstring Lightning Grease
    3_170, 3_172, // Magic Grease
    3_171, 3_173, // Drawstring Magic Grease
    3_175, 3_179, // Poison Grease
    3_177, 3_181, // Drawstring Poison Grease
    3_185, 3_187, // Holy Grease
    3_186, 3_188, // Drawstring Holy Grease
    3_190, 3_194, // Blood Grease
    3_192, 3_196, // Drawstring Blood Grease
    3_260, 3_262, // Dragonwound Grease
    3_310, 3_314, // Rot Grease
    3_312, 3_316, // Drawstring Rot Grease
    3_375, 3_376, // Holy Water Grease
    102_310, 102_314, // Eternal Sleep Grease
    102_312, 102_316, // Drawstring Eternal Sleep Grease
    501_690, 501_691, // Shield Grease
    20_501_400, 20_501_402, // Messmerfire Grease
    20_501_401, 20_501_403, // Drawstring Messmerfire Grease
    20_501_410, 20_501_412, // Dragonbolt Grease
    20_501_411, 20_501_413, // Drawstring Dragonbolt Grease
    20_501_420, 20_501_422, // Royal Magic Grease
    20_501_421, 20_501_423, // Drawstring Royal Magic Grease
    20_501_430, 20_501_432, // Golden Grease
    20_501_431, 20_501_433, // Drawstring Golden Grease
    20_501_480, 20_501_481, // Dragon Communion Grease
    20_501_620, 20_501_622, // Festive Grease
    // Food and other items.
    3_360, // Warming Stone
    3_910, // Spellproof Dried Liver
    3_920, // Fireproof Dried Liver
    3_930, // Lightningproof Dried Liver
    3_950, // Exalted Flesh
    3_953, // Pickled Turtle Neck
    3_960, // Immunizing Cured Meat
    3_961, // Invigorating Cured Meat
    3_962, // Clarifying Cured Meat
    3_963, // Dappled Cured Meat
    3_970, // Silver-Pickled Fowl Foot
    3_971, // Gold-Pickled Fowl Foot
    19_980, // Rock Heart
    19_981, // Priestess Heart
    500_820, // Boiled Crab
    500_830, // Boiled Prawn
    501_180, // Holyproof Dried Liver
    501_220, // Deathsbane Jerky
    501_290, // Starlight Shards
    501_310, // Immunizing White Cured Meat
    501_320, // Invigorating White Cured Meat
    501_330, // Clarifying White Cured Meat
    501_340, // Dappled White Cured Meat
    501_350, // Deathsbane White Jerky
    502_100, 502_102, // Soft Cotton
    503_311, // Frenzyflame Stone
    503_320, // Scriptstone
    503_355, // Baldachin's Blessing
    503_361, // Radiant Baldachin's Blessing
    503_500, 503_501, // Uplifting Aromatic
    503_520, // Ironjar Aromatic
    503_550, // Bloodboil Aromatic
    20_500_910, // Lulling Branch
    20_501_100, // Dragon Communion Flesh
    20_501_105, // Dragonscale Flesh
    20_501_110, // Fingerprint Nostrum
    20_501_120, // Spellproof Pickled Liver
    20_501_130, // Fireproof Pickled Liver
    20_501_140, // Lightningproof Pickled Liver
    20_501_150, // Holyproof Pickled Liver
    20_501_160, // Opaline Pickled Liver
    20_501_170, // Well-Pickled Turtle Neck
    20_501_201, 20_501_202, // Scorpion Stew
    20_501_206, 20_501_207, // Gourmet Scorpion Stew
    20_501_210, 20_501_212, // Sacred Bloody Flesh
    20_501_220, // Silver Horn Tender
    20_501_230, // Golden Horn Tender
    20_502_100, // Ancient Dragon's Blessing
    20_503_170, // Golden Vow
    20_503_310, // Sunwarmth Stone
    // Tears in the physick.
    3_500, // Crimsonspill Crystal Tear
    3_501, // Greenspill Crystal Tear
    3_507, // Opaline Bubbletear
    3_512, // Crimson Bubbletear
    3_515, // Strength-knot Crystal Tear
    3_516, // Dexterity-knot Crystal Tear
    3_517, // Intelligence-knot Crystal Tear
    3_518, // Faith-knot Crystal Tear
    3_519, // Leaden Hardtear
    3_554, 3_555, 3_556, 3_557, // Thorny Cracked Tear
    3_580, // Crimsonwhorl Bubbletear
    3_604, // Speckled Hardtear
    102_000, // Deflecting Hardtear
    102_360, // Viridian Hidden Tear
    511_009, // Crimsonburst Crystal Tear
    511_010, // Greenburst Crystal Tear
    511_011, // Opaline Hardtear
    511_012, // Winged Crystal Tear
    511_014, // Spiked Cracked Tear
    511_015, // Windy Crystal Tear
    511_019, // Twiggy Cracked Tear
    511_026, // Stonebarb Cracked Tear
    511_027, // Purifying Crystal Tear
    511_028, // Flame-Shrouding Cracked Tear
    511_029, // Magic-Shrouding Cracked Tear
    511_030, // Lightning-Shrouding Cracked Tear
    511_031, // Holy-Shrouding Cracked Tear
    511_060, // Cerulean Hidden Tear
    511_074, 511_075, 511_080, // Ruptured Crystal Tear
    20_511_010, // Crimsonburst Dried Tear
    20_511_020, // Crimson-Sapping Cracked Tear
    20_511_030, // Cerulean-Sapping Cracked Tear
    20_511_040, // Oil-Soaked Tear
    20_511_050, // Bloodsucking Cracked Tear
    20_511_060, // Glovewort Crystal Tear
    // Spells.
    1_446_000, // Scholar's Armament
    1_447_000, // Scholar's Shield
    1_449_000, // Frozen Armament
    1_466_000, // Unseen Blade
    1_467_000, 1_467_002, 1_467_005, // Unseen Form
    1_605_000, // Flame Grant Me Strength
    1_606_000, // Flame Protect Me
    1_626_000, // Black Flame Blade
    1_627_000, // Black Flame's Protection
    1_632_000, // Bloodflame Blade
    1_633_000, // Barrier of Gold
    1_634_000, // Protection of The Erdtree
    1_643_000, 1_643_001, // Blessing's Boon
    1_643_100, 1_643_101, // Blessing of The Erdtree
    1_645_000, // Flame Fortification
    1_646_000, // Magic Fortification
    1_647_000, // Lightning Fortification
    1_648_000, // Divine Fortification
    1_649_000, // Lord's Divine Fortification
    1_651_000, 1_651_002, // Assassin's Approach
    1_660_000, // Golden Vow
    1_674_000, // Immutable Shield
    1_676_000, // Law of Causality
    1_677_000, // Order's Blade
    1_685_000, // Bestial Vitality
    1_696_000, // Electrify Armament
    1_697_000, 1_697_001, // Vyke's Dragonbolt
    1_697_100, // Dragonbolt Blessing
    1_723_000, // Poison Armament
    1_733_000, // Howl of Shabriri
    1_790_000, 1_790_010, // Fire's Deadly Sin
    1_790_300, // Golden Light Fortification
    21_490_000, // Mantle of Thorns
    21_691_000, // Dragonbolt of Florissax
    21_692_000, 21_692_010, // Electrocharge
];

/// Whether an effect on the player is a buff from an item or a spell.
pub fn is_buff(effect: i64) -> bool {
    BUFFS.contains(&effect)
}
