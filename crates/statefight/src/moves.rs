//! The attacks an animation set holds. Their numbers say what they are:
//! `65121020` is the second hit of attack 12 with weapon set 65.
use std::collections::{BTreeMap, BTreeSet};

/// Added to an attack's number for the same attack begun with a dash.
pub const DASH: u32 = 100;

const SET: u64 = 1_000_000;
const ATTACK: u64 = 10_000;
/// Attacks from here on are not picked by number.
const ATTACKS: u32 = 30;
/// The numbers from here on ask for attack 10 onward as a combo.
const COMBOS: u32 = 50;

/// The attack a script asks for by `id`, if it is one.
pub fn number(id: u32) -> Option<u32> {
    match id {
        COMBOS..70 => Some(id - COMBOS + 10),
        id => (id < ATTACKS).then_some(id),
    }
}

/// What the number of an animation says beside the number of its attack: which
/// stance and which hit, `1020` of `65121020`. `None` if it is another attack.
pub fn hit_of(animation: u64, number: u32) -> Option<u64> {
    let attack = animation % SET / ATTACK;
    (attack == u64::from(number % DASH)).then_some(animation % ATTACK)
}

/// Attack number to the animations of its hits, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves(BTreeMap<u32, Vec<u32>>);

impl Moves {
    /// From every animation with the number of the clip it plays.
    pub fn new(animations: impl IntoIterator<Item = (u64, u64)>) -> Self {
        // Per stance (one-handed, two-handed, …), attack and hit.
        let mut found: BTreeMap<(u32, u64, u64), u32> = BTreeMap::new();
        for (id, clip) in animations {
            let Ok(animation) = u32::try_from(id) else {
                continue;
            };
            let (attack, part) = (clip % SET / ATTACK, clip % ATTACK);
            let (stance, part) = (part / 1000, part % 1000);
            let dash = part == 11;
            // Hits are 10, 20, 30, …; 50 is an attack of one piece. Others
            // are a combo's other ways and what comes after a shot.
            if attack >= u64::from(ATTACKS)
                || stance == 0
                || !(dash || part % 10 == 0 && (10..=60).contains(&part))
            {
                continue;
            }
            let number = attack as u32 + if dash { DASH } else { 0 };
            // The set of its own weapon counts more than the shared one.
            let slot = found.entry((number, stance, part)).or_insert(animation);
            *slot = animation.max(*slot);
        }
        let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut stances: BTreeMap<u32, (u64, u32)> = BTreeMap::new();
        for ((number, stance, _), animation) in found {
            let own = (stance, animation / SET as u32);
            if *stances.entry(number).or_insert(own) == own {
                out.entry(number).or_default().push(animation);
            }
        }
        // A dash only replaces the first hit.
        let dashes: Vec<u32> = out.keys().copied().filter(|n| *n >= DASH).collect();
        for dash in dashes {
            let rest = out.get(&(dash - DASH)).cloned().unwrap_or_default();
            if let Some(hits) = out.get_mut(&dash) {
                hits.extend(rest.into_iter().skip(1));
            }
        }
        Self(out)
    }

    /// The animations of an attack's hits.
    pub fn hits(&self, number: u32) -> &[u32] {
        self.0.get(&number).map(Vec::as_slice).unwrap_or_default()
    }

    /// Every animation of an attack with the attack's numbers. Steps and turns
    /// are numbered alike but nothing of them `hurts`.
    pub fn harmful(&self, hurts: impl Fn(u32) -> bool) -> BTreeMap<u32, Vec<u32>> {
        let set = |animation: u32| u64::from(animation) / SET;
        // The weapon sets each attack hits with.
        let armed: BTreeSet<(u32, u64)> = (self.0.iter())
            .flat_map(|(number, hits)| hits.iter().map(move |hit| (number % DASH, *hit)))
            .filter(|(_, hit)| hurts(*hit))
            .map(|(number, hit)| (number, set(hit)))
            .collect();
        let mut out: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for (number, hits) in &self.0 {
            // Most dashes are only listed: their attack begins as always.
            let skip = usize::from(*number >= DASH && !hits.first().is_some_and(|hit| hurts(*hit)));
            let number = number % DASH;
            for hit in hits[skip..]
                .iter()
                .filter(|hit| armed.contains(&(number, set(**hit))))
            {
                let numbers = out.entry(*hit).or_default();
                if !numbers.contains(&number) {
                    numbers.push(number);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_ask_for_attacks_and_combos_by_number() {
        assert_eq!(number(15), Some(15));
        assert_eq!(number(51), Some(11));
        // Up and down a ladder.
        assert_eq!(number(30), None);
        assert_eq!(number(100), None);
    }

    #[test]
    fn a_hit_is_what_is_left_of_the_number() {
        assert_eq!(hit_of(65_121_020, 12), Some(1020));
        assert_eq!(hit_of(75_091_050, 9), Some(1050));
        assert_eq!(hit_of(65_101_011, 10 + DASH), Some(1011));
        assert_eq!(hit_of(65_121_020, 13), None);
    }

    #[test]
    fn hits_come_in_order_with_the_weapons_own_animation() {
        let ids = [
            101010, 65101020, 65101010, 65101011, 65111120, 65111010, 65201010, 65201015, 7001,
            65112010,
        ];
        let moves = Moves::new(ids.map(|id| (id, id)));
        assert_eq!(moves.hits(10), [65101010, 65101020]);
        assert_eq!(moves.hits(10 + DASH), [65101011, 65101020]);
        // The other way a combo can go, and another stance, are left out.
        assert_eq!(moves.hits(11), [65111010]);
        assert_eq!(moves.hits(20), [65201010]);
        assert_eq!(moves.hits(7), [0; 0]);
    }

    #[test]
    fn steps_numbered_like_attacks_are_left_out() {
        let ids = [
            17011, 67011, 65061010, 65101010, 65101011, 65101020, 65121011,
        ];
        let moves = Moves::new(ids.map(|id| (id, id)));
        let harmful = moves.harmful(|id| matches!(id, 65061010 | 65101010 | 65121011));
        let harmful: Vec<_> = harmful.into_iter().collect();
        assert_eq!(
            harmful,
            [
                (65061010, vec![6]),
                (65101010, vec![10]),
                (65101020, vec![10]),
                (65121011, vec![12])
            ]
        );
    }
}
