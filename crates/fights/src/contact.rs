//! One contact of an attack, projectile or hazard with a character.

/// What the player is called in an attempt. Everyone else gets a number when
/// they first appear, and keeps it until the attempt ends.
pub const PLAYER: u32 = 0;

#[derive(Clone, Debug, PartialEq)]
pub struct Contact {
    /// `None` when no character did it, such as for a hazard.
    pub attacker: Option<u32>,
    pub victim: u32,
    /// In the game's attack parameters, see `player_table`.
    pub attack: u32,
    /// Whether `attack` is one of the player's attack parameters instead of the
    /// enemies'.
    pub player_table: bool,
    /// Whether the game treated it as a hit.
    pub landed: bool,
    /// All of it, also what No Death kept from the health.
    pub damage: i32,
    pub stamina_damage: i32,
    /// How strongly the victim reacts, 0 for not at all.
    pub stagger: u8,
    /// `None` when it wasn't seen.
    pub hp_before: Option<i32>,
    /// Which of its code the game worked this out from, relative to the exe.
    /// Hazards come from another place than attacks.
    pub caller: u32,
    /// Two switches of the game's damage code whose meaning isn't known, in the
    /// lowest two bytes.
    pub switches: u32,
    /// The game's own record, whose other fields can be understood later.
    pub record: Vec<u8>,
}

impl Contact {
    /// Whether it counts as the player being hit. What a boss's body or a push
    /// does without damage or a stagger doesn't, nor does what players do to
    /// themselves or what still strikes them after they died.
    pub fn hits_player(&self) -> bool {
        self.victim == PLAYER
            && self.attacker != Some(PLAYER)
            && self.hp_before != Some(0)
            && (self.landed || self.damage > 0 || self.stagger > 0)
    }

    /// Whether the player would have died of it without No Death.
    pub fn kills_player(&self) -> bool {
        self.victim == PLAYER
            && self.damage > 0
            && self.hp_before.is_some_and(|hp| self.damage >= hp)
    }
}

#[cfg(test)]
pub(crate) fn contact(attacker: Option<u32>, victim: u32, damage: i32) -> Contact {
    Contact {
        attacker,
        victim,
        attack: 0,
        player_table: attacker == Some(PLAYER),
        landed: damage > 0,
        damage,
        stamina_damage: 0,
        stagger: 0,
        hp_before: Some(1000),
        caller: 0,
        switches: 0,
        record: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staggers_count_without_damage_but_pushes_do_not() {
        let push = contact(Some(1), PLAYER, 0);
        assert!(!push.hits_player());
        let roar = Contact {
            stagger: 7,
            ..push.clone()
        };
        assert!(roar.hits_player());
        assert!(contact(None, PLAYER, 5).hits_player(), "a hazard");
        assert!(!contact(Some(PLAYER), PLAYER, 5).hits_player());
        assert!(!contact(Some(PLAYER), 1, 5).hits_player());
    }

    #[test]
    fn a_dead_player_is_not_hit_again() {
        let after = |hp_before| Contact {
            hp_before,
            ..contact(Some(1), PLAYER, 624)
        };
        assert!(!after(Some(0)).hits_player());
        assert!(after(Some(1)).hits_player());
        assert!(after(None).hits_player(), "nobody saw the health");
    }

    #[test]
    fn a_hit_of_all_the_health_kills() {
        assert!(contact(Some(1), PLAYER, 1000).kills_player());
        assert!(!contact(Some(1), PLAYER, 999).kills_player());
        assert!(!contact(Some(PLAYER), 1, 1000).kills_player());
    }
}
