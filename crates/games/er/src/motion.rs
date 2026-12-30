//! What the player's animations are.
//!
//! The numbers and what they stand for come from the player's behavior file in the
//! game (`chr/c0000.behbnd.dcx`), which names every animation, such as
//! `RollingLightFront` for 27100 or `AttackBothHeavy1End` for 32505. Weapons, skills
//! and spells have their own versions of an animation, a multiple of a million higher.
use veyveytool_fights::{
    player::{Doing, Motion},
    rules::{FLASK, PHYSICK, SKILL, SPELL},
    weapons::With,
};

const VERSION: i32 = 1_000_000;

/// The versions of the skills that parry: Parry, Buckler Parry, Carian Retaliation,
/// Storm Wall, Golden Parry and Thops's Barrier. They are the only ones with a time in
/// which the game lets the player parry.
const PARRIES: [i32; 6] = [692, 693, 695, 696, 697, 699];

/// What an animation of the player is, `None` for one that doesn't change what they
/// do, such as moving their eyes, taking another weapon or a gesture.
pub fn motion(animation: i32) -> Option<Motion> {
    use Doing::*;
    let number = animation.rem_euclid(VERSION);
    let does = |doing| {
        Some(Motion {
            doing,
            name: None,
            goes_on: false,
        })
    };
    let attack = |name| {
        Some(Motion {
            doing: Attacking,
            name: Some(name),
            goes_on: false,
        })
    };
    let drink = |name| {
        Some(Motion {
            doing: UsingItem,
            name: Some(name),
            goes_on: false,
        })
    };
    match number {
        0..=9 => does(Standing),
        // Torches and guarding without moving.
        30..=199 => does(Guarding),
        // Knocked into the air, and hitting the ground.
        4010..=4049 | 4060..=4079 | 4110..=4199 | 4260..=4279 => does(Reeling),
        4000..=4199 => does(Jumping),
        4200..=4299 => does(Standing),
        5000..=5999 | 17_000..=18_999 | 19_500..=19_599 => does(Reeling),
        19_000..=19_099 if number % 10 == 2 => does(Standing),
        19_100..=19_199 => does(Standing),
        19_600..=19_699 => does(Backstepping),
        19_000..=19_899 | 23_000..=23_999 => does(Guarding),
        20_200..=20_299 => does(Sprinting),
        20_000..=21_999 | 26_000..=26_999 => does(Walking),
        22_000..=22_999 => does(Standing),
        27_000..=27_099 => does(Backstepping),
        // From 27500 on it is the roll after being knocked down.
        27_100..=27_999 => does(Rolling),
        30_000..=39_999 => Some(weapon_attack(number)),
        // Skills that roll, such as Quickstep.
        40_080..=40_089 | 40_180..=40_189 | 40_580..=40_589 | 40_680..=40_689 => Some(Motion {
            doing: Rolling,
            name: Some(SKILL),
            goes_on: false,
        }),
        40_000..=44_999 if PARRIES.contains(&animation.div_euclid(VERSION)) => attack("Parry"),
        40_000..=44_999 | 45_800..=45_999 => attack(SKILL),
        45_000..=45_799 | 47_000..=48_999 => attack(SPELL),
        145_000..=149_999 | 345_000..=349_999 => attack(SPELL),
        50_110..=50_113 => drink(FLASK),
        50_210 => drink(PHYSICK),
        50_000..=55_999 | 150_000..=155_999 | 250_000..=250_999 | 350_000..=359_999 => {
            does(UsingItem)
        }
        // Grabbed by an enemy, or hit on Torrent.
        70_000..=79_999 | 105_000..=119_999 => does(Reeling),
        101_000..=129_999 => does(Riding),
        202_100..=202_199 => does(Walking),
        202_000..=202_999 => does(Jumping),
        300_000..=326_999 => does(Crouching),
        327_000..=327_999 => does(Rolling),
        // Standing up again while standing, walking, running and sprinting.
        390_001 | 390_200..=390_299 | 390_400..=390_499 | 390_600..=390_699 => does(Standing),
        390_000..=390_999 => does(Crouching),
        _ => None,
    }
}

/// Which hands an attack is done with. `None` when its animation doesn't tell, such as that of
/// a skill or a shot.
pub fn with(animation: i32) -> Option<With> {
    match animation.rem_euclid(VERSION) / 1000 {
        30 | 31 => Some(With::Right),
        32 | 33 => Some(With::TwoHanded),
        34 => Some(With::Each),
        35 => Some(With::Left),
        _ => None,
    }
}

fn weapon_attack(number: i32) -> Motion {
    let (weapon, kind) = (number / 1000, number % 1000);
    // Whoever holds a heavy attack until it is charged never sees its end.
    let ends = matches!(kind, 500..=649) && kind % 10 == 5;
    let lands = matches!((weapon, kind), (31 | 33, 70..=89 | 270..=289) | (34, 570..=589));
    let bounces = matches!(kind, 900..) && matches!(weapon, 31 | 33 | 35);
    let name = match (weapon, kind) {
        (31 | 33 | 35, 900..) => None,
        (30 | 32, 0..=99 | 900..=909 | 950..=999) => Some("R1"),
        (30 | 32, 200..=209) => Some("Running R1"),
        (30 | 32, 210..=219) => Some("Running R2"),
        (30 | 32, 300..=309 | 910..=919) => Some("Rolling R1"),
        (30 | 32, 310..=319) => Some("Crouch R1"),
        (30 | 32, 400..=409) => Some("Backstep R1"),
        (30 | 32, 500..=649) if ends => Some("R2"),
        (30 | 32, 500..=649) => Some("Charged R2"),
        (30 | 32, 700..=709 | 930..=939) => Some("Guard counter"),
        (32, 100..=149) => Some("L1"),
        (31 | 33, 0..=99) => Some("Jumping R1"),
        (31 | 33, 200..=299) => Some("Jumping R2"),
        (31, 700..=799) => Some("Critical hit"),
        (34 | 35, 0..=99) => Some("L1"),
        (34, 200..=209) => Some("Running L1"),
        (34, 300..=309 | 910..=919) => Some("Rolling L1"),
        (34, 310..=319) => Some("Crouch L1"),
        (34, 400..=409) => Some("Backstep L1"),
        (34, 500..=599) => Some("Jumping L1"),
        (36 | 37, _) => Some("Shot"),
        (38 | 39, _) => Some("Attack on Torrent"),
        _ => None,
    };
    Motion {
        doing: Doing::Attacking,
        name,
        goes_on: ends || lands || bounces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names are the ones in the game's behavior file.
    #[test]
    fn animations_are_what_the_game_calls_them() {
        let doing = |animation| motion(animation).map(|motion| motion.doing);
        for (animation, wanted) in [
            (0, Doing::Standing),          // Idle
            (110, Doing::Guarding),        // GuardOnHeavyIdle
            (4010, Doing::Reeling),        // FallLoopFaceUp
            (5450, Doing::Reeling),        // DamageLv4_ExLargeFront
            (19_020, Doing::Guarding),     // GuardStartSmall
            (19_022, Doing::Standing),     // GuardEndSmallMove
            (19_120, Doing::Standing),     // GuardEndSmall
            (19_500, Doing::Reeling),      // GuardBreakM
            (19_600, Doing::Backstepping), // BackStepLightGuardOn
            (20_100, Doing::Walking),      // RunFrontLight
            (20_200, Doing::Sprinting),    // DashFrontLight
            (22_100, Doing::Standing),     // RunStopFront
            (27_000, Doing::Backstepping), // BackStepLight
            (27_110, Doing::Rolling),      // RollingMediumFront
            (27_500, Doing::Rolling),      // EStepDownFrontLeft
            (50_110, Doing::UsingItem),    // ItemDrinkStart
            (105_000, Doing::Reeling),     // RideDamage
            (120_200, Doing::Riding),      // RideDash
            (202_020, Doing::Jumping),     // Jump_F_Direction_Front
            (202_115, Doing::Walking),     // Jump_Land_To_Run
            (320_000, Doing::Crouching),   // Stealth_Move_Front_Light
            (327_100, Doing::Rolling),     // Stealth_Rolling_Front
            (390_300, Doing::Crouching),   // RunFront_to_Stealth_Light
            (390_400, Doing::Standing),    // RunFront_from_Stealth_Light
        ] {
            assert_eq!(doing(animation), Some(wanted), "{animation}");
        }
        // HandChangeRightFromWaist, and a gesture.
        assert_eq!([doing(29_021), doing(80_000)], [None, None]);
    }

    #[test]
    fn an_attack_is_named_by_its_buttons_whatever_the_weapon() {
        let name = |animation| motion(animation).unwrap().name;
        // AttackBothHeavy1Start and AttackBothHeavy1End, with fists.
        assert_eq!(name(42_032_500), Some("Charged R2"));
        assert_eq!(name(42_032_505), Some("R2"));
        let end = motion(42_032_505).unwrap();
        assert!(end.goes_on && !motion(42_032_510).unwrap().goes_on);
        // AttackRightLight2, AttackBothLightStealth, AttackDualRight1.
        assert_eq!(name(23_030_010), Some("R1"));
        assert_eq!(name(23_032_310), Some("Crouch R1"));
        assert_eq!(name(23_034_000), Some("L1"));
        let hands = [23_030_010, 23_032_310, 23_034_000].map(with);
        let wanted = [With::Right, With::TwoHanded, With::Each].map(Some);
        assert_eq!(hands, wanted);
        // JumpAttack_F_Hard_Both, and landing with it.
        assert_eq!(name(42_033_240), Some("Jumping R2"));
        assert_eq!(name(42_033_270), Some("Jumping R2"));
        assert!(motion(42_033_270).unwrap().goes_on);
        // Repelled_Wall_Both leaves the attack its name.
        assert_eq!(motion(42_033_900).unwrap().name, None);
        // SwordArtsOneShot and SwordArtsRolling_Front of a skill.
        assert_eq!(name(604_040_000), Some("Skill"));
        assert_eq!(motion(604_040_080).unwrap().doing, Doing::Rolling);
        // Buckler Parry is a skill that every category allows.
        assert_eq!(name(693_040_000), Some("Parry"));
    }
}
