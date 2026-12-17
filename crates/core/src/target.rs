use veyveytool_games::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};
#[derive(Clone, Default)]
pub struct Target {
    pub name: String,
    pub model: Option<u32>,
    pub think_param: Option<i32>,
    pub health: Option<Gauge>,
    pub poise: Option<Gauge>,
    pub resistances: Vec<ResistanceMeter>,
    /// Damage taken per hit type, 1.0 is full damage.
    pub defenses: Vec<(&'static str, f32)>,
    pub effects: Vec<Effect>,
    pub acts: Vec<u32>,
    pub battle_id: Option<u32>,
    pub repeating_act: Option<u32>,
    pub posture: Option<Gauge>,
    pub timer: Option<f32>,
    pub last_act: Option<String>,
    pub animation: Option<String>,
    pub distance: Option<f32>,
}

#[derive(Clone)]
pub struct ResistanceMeter {
    pub label: &'static str,
    /// The Dark Souls meter setting that shows it; other games always show it.
    pub kind: Option<crate::ds1_practice::Meter>,
    pub gauge: Option<Gauge>,
    pub immune: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Effect {
    pub id: u32,
    /// Seconds left, `None` while it lasts indefinitely.
    pub time_left: Option<f32>,
}

/// A character's special effects, newest first as the game keeps them.
pub fn elden_ring_effects(
    chr: &mut veyveytool_games::eldenring::chr_ins::ChrIns,
) -> anyhow::Result<Vec<Effect>> {
    Ok(chr
        .active_effects()?
        .into_iter()
        .map(|e| Effect {
            id: e.id,
            time_left: (e.duration > 0. && e.time_left >= 0.).then_some(e.time_left),
        })
        .collect())
}

/// The player's active effects, for the Elden Ring effect browser.
pub fn player_effects(game: Game) -> Vec<Effect> {
    match game {
        Game::EldenRing => veyveytool_games::eldenring::player::player()
            .map_err(anyhow::Error::from)
            .and_then(|mut player| elden_ring_effects(&mut player))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[derive(Clone)]
pub struct Gauge {
    pub current: f32,
    pub max: f32,
    pub fraction_digits: usize,
}

impl Gauge {
    fn new(current: f32, max: f32, fraction_digits: usize) -> Option<Self> {
        (current.is_finite() && max.is_finite() && max > 0.0).then_some(Self {
            current,
            max,
            fraction_digits,
        })
    }
}

pub fn read(game: Game) -> Option<Target> {
    match game {
        Game::DarkSouls1 => {
            use veyveytool_game::command::ValueCommand;
            darksouls1::target::pointer().ok()?;
            let resistances = darksouls1::target::resistances().ok();
            Some(Target {
                name: "Locked target".into(),
                battle_id: darksouls1::target::battle_id().ok(),
                health: Gauge::new(
                    darksouls1::target::TargetHp.get().ok()? as f32,
                    darksouls1::target::TargetMaxHp.get().ok()? as f32,
                    0,
                ),
                poise: resistances
                    .as_ref()
                    .and_then(|r| Gauge::new(r.poise.current, r.poise.max, 1)),
                timer: resistances.as_ref().map(|r| r.poise_timer.max(0.0)),
                resistances: resistances
                    .map(|r| {
                        use crate::ds1_practice::Meter;
                        [
                            (Meter::Poison, r.poison),
                            (Meter::Toxic, r.toxic),
                            (Meter::Bleed, r.bleed),
                        ]
                        .into_iter()
                        .map(|(kind, r)| ResistanceMeter {
                            label: kind.label(),
                            kind: Some(kind),
                            gauge: Gauge::new(r.current, r.max, 0),
                            immune: r.immune,
                        })
                        .collect()
                    })
                    .unwrap_or_default(),
                repeating_act: darksouls1::target::repeating_act()
                    .ok()
                    .flatten()
                    .filter(|act| darksouls1::target::battle_id().ok() == Some(act.battle_id))
                    .map(|act| act.act),
                ..Target::default()
            })
        }
        Game::DarkSouls2 => {
            let mut target = darksouls2::target::target().ok()?;
            let distance = darksouls2::player::player()
                .ok()
                .and_then(|mut player| target.get_distance(&mut player).ok());
            Some(Target {
                name: target.name_from_chr_id().into(),
                health: Gauge::new(
                    target.get_hp().ok()? as f32,
                    target.max_hp().ok()? as f32,
                    0,
                ),
                poise: target
                    .poise()
                    .ok()
                    .zip(target.max_poise().ok())
                    .and_then(|(current, max)| Gauge::new(current, max, 1)),
                posture: target
                    .posture()
                    .ok()
                    .zip(target.max_posture().ok())
                    .and_then(|(current, max)| Gauge::new(current, max, 0)),
                last_act: target.last_act().map(|value| value.to_string()),
                distance,
                ..Target::default()
            })
        }
        Game::DarkSouls3 => {
            let mut target = darksouls3::target::target().ok()?;
            let poise = target.poise().ok();
            Some(Target {
                name: target.name_from_chr_id().into(),
                health: Gauge::new(
                    target.get_hp().ok()? as f32,
                    target.get_max_hp().ok()? as f32,
                    0,
                ),
                poise: poise
                    .as_ref()
                    .and_then(|poise| Gauge::new(poise.current, poise.max, 1)),
                timer: poise.map(|poise| poise.timer),
                ..Target::default()
            })
        }
        Game::Bloodborne => {
            let mut target = bloodborne::target::target().ok()?;
            Some(Target {
                name: target.name_from_chr_id().into(),
                health: Gauge::new(
                    target.get_hp().ok()? as f32,
                    target.max_hp().ok()? as f32,
                    0,
                ),
                last_act: target.last_act().ok().map(|value| value.to_string()),
                animation: target
                    .current_animation()
                    .ok()
                    .map(|value| value.to_string()),
                ..Target::default()
            })
        }
        Game::EldenRing => {
            let mut target = eldenring::target::target().ok()?;
            let distance = eldenring::player::player()
                .ok()
                .and_then(|mut player| target.get_distance(&mut player).ok());
            let effects = elden_ring_effects(&mut target).unwrap_or_default();
            let mut info = Target {
                name: target.name_from_chr_id().into(),
                model: target.chr_id().ok().and_then(|id| id.try_into().ok()),
                think_param: target.npc_think_param_id().ok(),
                health: Gauge::new(
                    target.get_current_hp().ok()? as f32,
                    target.get_max_hp().ok()? as f32,
                    0,
                ),
                poise: target
                    .get_current_poise()
                    .ok()
                    .zip(target.get_max_poise().ok())
                    .and_then(|(current, max)| Gauge::new(current, max, 1)),
                timer: target.get_poise_timer().ok().map(f32::abs),
                last_act: target.get_last_act().ok().map(|value| value.to_string()),
                animation: target
                    .get_current_animation()
                    .ok()
                    .map(|value| value.to_string()),
                distance,
                effects,
                ..Target::default()
            };
            // Same guard as above, so every value comes from one enemy.
            info.resistances = eldenring::target::resistances(&mut target)
                .map(|meters| {
                    ["Poison", "Scarlet Rot", "Bleed", "Frost", "Sleep"]
                        .into_iter()
                        .zip(meters)
                        .map(|(label, r)| ResistanceMeter {
                            label,
                            kind: None,
                            gauge: Gauge::new(r.current as f32, r.max as f32, 0),
                            immune: r.immune,
                        })
                        .collect()
                })
                .unwrap_or_default();
            info.defenses = eldenring::target::defenses(&mut target)
                .map(|values| {
                    [
                        "Standard",
                        "Slash",
                        "Strike",
                        "Thrust",
                        "Magic",
                        "Fire",
                        "Lightning",
                        "Holy",
                    ]
                    .into_iter()
                    .zip(values)
                    .filter(|(_, v)| v.is_finite())
                    .collect()
                })
                .unwrap_or_default();
            Some(info)
        }
    }
}
