//! What the player holds, and what of it they attack with.

/// The items in the right and the left hand, 0 for none.
pub type Hands = [i64; 2];

/// What someone attacks with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Wielded {
    One {
        weapon: i64,
        /// Whether they hold it in both hands.
        two_handed: bool,
    },
    /// Both together or one after the other, or nobody knows which of them.
    Both(Hands),
}

impl Wielded {
    pub fn has(self, weapon: i64) -> bool {
        match self {
            Self::One { weapon: one, .. } => one == weapon,
            Self::Both(hands) => hands.contains(&weapon),
        }
    }
}

/// How the player holds what they have in their hands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grip {
    #[default]
    OneHanded,
    /// The left weapon in both hands, or the right one.
    Left,
    Right,
}

/// Which hands an attack is done with, as far as its animation tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    Right,
    Left,
    /// Each hand has its own weapon.
    Each,
    TwoHanded,
}

/// What the player holds at some moment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub hands: Hands,
    pub grip: Grip,
}

impl Held {
    /// What is in both hands.
    fn gripped(self) -> Option<i64> {
        let [right, left] = self.hands;
        match self.grip {
            Grip::OneHanded => None,
            Grip::Left => Some(left),
            Grip::Right => Some(right),
        }
    }

    /// Every weapon once, or 0 when both hands are empty.
    pub fn weapons(self) -> impl Iterator<Item = i64> {
        let [right, left] = self.hands;
        let second = (left != 0 && left != right).then_some(left);
        let first = (right != 0 || second.is_none()).then_some(right);
        first.into_iter().chain(second)
    }

    /// What an attack is done with. `with` is what its animation tells.
    pub fn wielded(self, with: Option<With>) -> Wielded {
        let one = |weapon, two_handed| Wielded::One { weapon, two_handed };
        let [right, left] = self.hands;
        match (with, self.gripped()) {
            (Some(With::Right), _) => one(right, false),
            (Some(With::Left), _) => one(left, false),
            (_, Some(weapon)) => one(weapon, true),
            _ if left == 0 => one(right, false),
            _ if right == 0 => one(left, false),
            _ => Wielded::Both(self.hands),
        }
    }

    /// Whether they can attack with this without holding anything in another way first.
    pub fn is_ready(self, wielded: Wielded) -> bool {
        match (wielded, self.gripped()) {
            (
                Wielded::One {
                    weapon,
                    two_handed: true,
                },
                Some(gripped),
            ) => weapon == gripped,
            (
                Wielded::One {
                    weapon,
                    two_handed: false,
                },
                None,
            ) => self.hands.contains(&weapon),
            (Wielded::Both(hands), None) => hands == self.hands,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAGGER: i64 = 1;
    const FIST: i64 = 2;

    #[test]
    fn an_attack_is_done_with_the_weapon_that_its_animation_or_the_grip_tells() {
        let held = |hands, grip| Held { hands, grip };
        let pair = [DAGGER, FIST];
        let one = |weapon, two_handed| Wielded::One { weapon, two_handed };
        for (held, with, wielded) in [
            (
                held(pair, Grip::Left),
                Some(With::TwoHanded),
                one(FIST, true),
            ),
            (
                held(pair, Grip::Right),
                Some(With::TwoHanded),
                one(DAGGER, true),
            ),
            (
                held(pair, Grip::OneHanded),
                Some(With::Right),
                one(DAGGER, false),
            ),
            (
                held(pair, Grip::OneHanded),
                Some(With::Left),
                one(FIST, false),
            ),
            (
                held(pair, Grip::OneHanded),
                Some(With::Each),
                Wielded::Both(pair),
            ),
            // A skill can be that of either, unless one is all there is.
            (held(pair, Grip::OneHanded), None, Wielded::Both(pair)),
            (held(pair, Grip::Left), None, one(FIST, true)),
            (held([DAGGER, 0], Grip::OneHanded), None, one(DAGGER, false)),
            // The player already lets go of the other one, which is noted a moment later.
            (
                held(pair, Grip::Left),
                Some(With::Right),
                one(DAGGER, false),
            ),
        ] {
            assert_eq!(held.wielded(with), wielded, "{held:?} {with:?}");
        }
    }

    #[test]
    fn a_weapon_is_ready_in_the_grip_that_the_attack_needs() {
        let ready = |grip| {
            let hands = [DAGGER, FIST];
            [(DAGGER, false), (FIST, false), (DAGGER, true), (FIST, true)]
                .map(|(weapon, two_handed)| Wielded::One { weapon, two_handed })
                .map(|one| Held { hands, grip }.is_ready(one))
        };
        assert_eq!(ready(Grip::OneHanded), [true, true, false, false]);
        assert_eq!(ready(Grip::Left), [false, false, false, true]);
    }

    #[test]
    fn empty_hands_are_no_weapon_unless_both_are() {
        let weapons = |hands| {
            let held = Held {
                hands,
                ..Held::default()
            };
            held.weapons().collect::<Vec<_>>()
        };
        assert_eq!(weapons([DAGGER, FIST]), [DAGGER, FIST]);
        assert_eq!(weapons([FIST, FIST]), [FIST]);
        assert_eq!(weapons([0, FIST]), [FIST]);
        assert_eq!(weapons([DAGGER, 0]), [DAGGER]);
        assert_eq!(weapons([0, 0]), [0]);
    }
}
