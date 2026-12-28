//! What the player held in a fight, and what it is called.
use super::book::Story;
use veyveytool_fights::{
    Ticks,
    contact::PLAYER,
    player::{Chain, Doing},
    record::{Event, Setup, Timed, Value},
    weapons::{Grip, Held, Wielded},
};
use veyveytool_games::eldenring;

/// "Iron Ball +3".
pub fn name(weapon: i64) -> String {
    eldenring::fight::weapon_name(weapon).unwrap_or_else(|| "Unarmed".into())
}

/// "Iron Ball, two-handed", or "Iron Ball, Flail" for both.
pub fn wielded_name(wielded: Wielded) -> String {
    match wielded {
        Wielded::One { weapon, two_handed } => match two_handed {
            true => format!("{}, two-handed", name(weapon)),
            false => name(weapon),
        },
        Wielded::Both([right, left]) if right == left && right != 0 => {
            format!("2 {}", name(right))
        }
        Wielded::Both(hands) => {
            let held = Held {
                hands,
                ..Held::default()
            };
            held.weapons().map(name).collect::<Vec<_>>().join(", ")
        }
    }
}

/// What the player held each time that it changed.
pub(super) fn held(events: &[Timed]) -> Vec<(Ticks, Held)> {
    /// The game's weapon for an empty hand.
    const UNARMED: i64 = 110_000;
    let mut weapons = [0; 6];
    let mut chosen = [0, 0];
    let mut grip = None;
    let mut held: Vec<(Ticks, Held)> = Vec::new();
    for Timed { at, event } in events {
        let Event::Changed {
            thing: PLAYER,
            value,
            detail,
            now,
        } = *event
        else {
            continue;
        };
        let is = |what: Setup| value == Value::Setup && detail == what as i64;
        let slot = usize::try_from(detail).ok();
        if is(Setup::RightWeapon) {
            chosen[0] = now;
        } else if is(Setup::LeftWeapon) {
            chosen[1] = now;
        } else if is(Setup::Grip) {
            let new = match now {
                2 => Grip::Left,
                3 => Grip::Right,
                _ => Grip::OneHanded,
            };
            // It was the same until it was first noted.
            if grip.replace(new).is_none() {
                held.iter_mut().for_each(|(_, held)| held.grip = new);
            }
        } else if value == Value::Equipment
            && let Some(slot) = slot.and_then(|slot| weapons.get_mut(slot))
        {
            *slot = match now {
                ..=0 | UNARMED => 0,
                weapon => weapon,
            };
        } else {
            continue;
        }
        // The game keeps the first left weapon, the first right one, and so on.
        let hand =
            |hand: usize, first: usize| weapons.get(chosen[hand].clamp(0, 2) as usize * 2 + first);
        let now = Held {
            hands: [hand(0, 1), hand(1, 0)].map(|weapon| weapon.copied().unwrap_or(0)),
            grip: grip.unwrap_or_default(),
        };
        match held.last_mut() {
            Some((last, held)) if *last == *at => *held = now,
            Some((_, held)) if *held == now => {}
            _ => held.push((*at, now)),
        }
    }
    held
}

impl Story {
    /// What the player attacked with in a row of attacks.
    pub fn wielded(&self, chain: &Chain) -> Wielded {
        let all = self.player.all();
        let from = all.partition_point(|did| did.at < chain.at);
        let attacks = all[from..].iter().take_while(|did| did.at <= chain.last);
        let attacks = attacks.filter(|did| did.doing == Doing::Attacking);
        let mut wielded = attacks.map(|did| {
            let with = eldenring::motion::with(did.animation);
            self.held(did.at).wielded(with)
        });
        let several = Wielded::Both(self.held(chain.at).hands);
        let first = wielded.next().unwrap_or(several);
        match wielded.all(|other| other == first) {
            true => first,
            false => several,
        }
    }
}
