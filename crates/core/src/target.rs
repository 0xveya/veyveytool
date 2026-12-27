use anyhow::Context as _;
pub use veyveytool_game::phases::Choice;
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
    /// The act of its battle script it did last, where the game says so.
    pub act: Option<u32>,
    pub animation: Option<String>,
    pub distance: Option<f32>,
    /// Where you stand around it: degrees clockwise from its front.
    pub angle: Option<f32>,
    /// In the order they are fought, empty for most enemies.
    pub phases: Vec<Choice>,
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
    chr.active_effects().map(effects)
}

fn effects(active: Vec<veyveytool_game::effects::ActiveEffect>) -> Vec<Effect> {
    (active.into_iter())
        .map(|e| Effect {
            id: e.id,
            time_left: (e.duration > 0. && e.time_left >= 0.).then_some(e.time_left),
        })
        .collect()
}

/// Damage taken per hit type. The games only differ in the last one.
fn defenses(values: [f32; 8], last: &'static str) -> Vec<(&'static str, f32)> {
    [
        "Standard",
        "Slash",
        "Strike",
        "Thrust",
        "Magic",
        "Fire",
        "Lightning",
        last,
    ]
    .into_iter()
    .zip(values)
    .filter(|(_, v)| v.is_finite())
    .collect()
}

/// The player's active effects, in the games that can list them.
pub fn player_effects(game: Game) -> Vec<Effect> {
    match game {
        Game::DarkSouls1 => darksouls1::player::pointer()
            .map_err(anyhow::Error::from)
            .and_then(darksouls1::effect::active)
            .map(effects)
            .unwrap_or_default(),
        Game::EldenRing => veyveytool_games::eldenring::player::player()
            .map_err(anyhow::Error::from)
            .and_then(|mut player| elden_ring_effects(&mut player))
            .unwrap_or_default(),
        Game::DarkSouls3 => veyveytool_games::darksouls3::player::player()
            .map_err(anyhow::Error::from)
            .and_then(|mut player| player.active_effects())
            .map(effects)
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

/// What an enemy with this model is called.
pub fn name_of(game: Game, model: Option<u32>) -> Option<&'static str> {
    use veyveytool_names as names;
    let model = model?;
    // What people wrote about an enemy is kept under these names.
    let own = match game {
        Game::DarkSouls2 => (darksouls2::resources::chr_names::CHR_NAMES).get(&(model as i32)),
        Game::EldenRing => (eldenring::resources::chr_names::CHR_NAMES).get(&(model as i32)),
        _ => None,
    };
    let title = match game {
        Game::DarkSouls1 => names::Game::DarkSoulsRemastered,
        Game::DarkSouls2 => names::Game::DarkSouls2Scholar,
        Game::DarkSouls3 => names::Game::DarkSouls3,
        Game::EldenRing => names::Game::EldenRing,
        Game::Bloodborne => return None,
    };
    own.copied().or_else(|| names::character(title, model))
}

/// How far `you` are from an enemy, center to center.
fn between(enemy: [f32; 3], you: [f32; 3]) -> Option<f32> {
    let squares = enemy.iter().zip(you).map(|(a, b)| (a - b).powi(2));
    Some(squares.sum::<f32>().sqrt()).filter(|distance| distance.is_finite())
}

/// Degrees clockwise from the front of an enemy that faces `facing`, where 0
/// is -Z, to `you`.
fn around(enemy: [f32; 3], facing: f32, you: [f32; 3]) -> Option<f32> {
    let (x, z) = (you[0] - enemy[0], you[2] - enemy[2]);
    let angle = x.atan2(z) - facing - std::f32::consts::PI;
    Some(angle.to_degrees().rem_euclid(360.)).filter(|angle| angle.is_finite())
}

/// Whether the enemy you target can be made to repeat an act by its number.
pub fn repeats(game: Game) -> bool {
    game != Game::Bloodborne
}

/// Makes the enemy you target do `act` over and over, or pick by itself again.
/// Dark Souls does it with a [practice action](crate::ds1_practice::Action::RepeatAct).
pub fn repeat_act(game: Game, act: Option<u32>) -> anyhow::Result<()> {
    match game {
        Game::EldenRing => {
            let act = u8::try_from(act.unwrap_or(0))?;
            Ok(eldenring::target::target()?.repeat_act(act)?)
        }
        Game::DarkSouls3 => {
            let act = u8::try_from(act.unwrap_or(0))?;
            Ok(darksouls3::target::target()?.repeat_act(act)?)
        }
        Game::DarkSouls2 => {
            use darksouls2::target::{id_of, target};
            let Some(act) = act else {
                return target()?.repeat_last_action(false);
            };
            let id = id_of(act).context("This isn't an attack")?;
            Ok(target()?.repeat_action(id)?)
        }
        _ => anyhow::bail!("{game} has no way to repeat an act yet"),
    }
}

fn read_ds3() -> Option<Target> {
    let mut target = darksouls3::target::target().ok()?;
    let poise = target.poise().ok();
    let here = darksouls3::camera::player().ok();
    let places = target.place().ok().zip(here);
    // From edge to edge, like the enemy measures it.
    let radii = target.hit_radius().unwrap_or(0.)
        + (darksouls3::player::player().ok())
            .and_then(|mut player| player.hit_radius().ok())
            .unwrap_or(0.);
    let last_act = target.last_act().ok();
    let model = target.chr_id().ok().filter(|id| *id != 0);
    Some(Target {
        distance: places
            .and_then(|((there, _), (here, _))| between(there, here))
            .map(|distance| distance - radii),
        angle: places.and_then(|((there, facing), (here, _))| around(there, facing, here)),
        name: name_of(Game::DarkSouls3, model).unwrap_or_default().into(),
        model,
        health: Gauge::new(
            target.get_hp().ok()? as f32,
            target.get_max_hp().ok()? as f32,
            0,
        ),
        poise: poise
            .as_ref()
            .and_then(|poise| Gauge::new(poise.current, poise.max, 1)),
        timer: poise.map(|poise| poise.timer),
        last_act: last_act.map(|act| act.to_string()),
        act: last_act.map(u32::from),
        repeating_act: target.repeating_act().ok().flatten().map(u32::from),
        animation: target.animation().ok().map(|value| value.to_string()),
        effects: target.active_effects().map(effects).unwrap_or_default(),
        defenses: (target.defenses())
            .map(|values| defenses(values, "Dark"))
            .unwrap_or_default(),
        resistances: (target.resistances())
            .map(|meters| {
                ["Poison", "Toxic", "Bleed", "Frost"]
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
            .unwrap_or_default(),
        ..Target::default()
    })
}

/// The phases of the boss you target, none if it has only one.
pub fn phases(game: Game) -> anyhow::Result<Vec<Choice>> {
    match game {
        Game::DarkSouls1 => darksouls1::phases::current(),
        Game::DarkSouls2 => darksouls2::phases::current(),
        Game::DarkSouls3 => darksouls3::phases::current(),
        Game::Bloodborne => bloodborne::phases::current(),
        Game::EldenRing => eldenring::phases::current(),
    }
}

/// Puts the enemy you target into the phase with this name.
pub fn force_phase(game: Game, name: &str) -> anyhow::Result<()> {
    let command = (veyveytool_games::commands(game).get_command("target-phase"))
        .context("This game has no phases to choose from")?;
    crate::action::prepare(command, Some(name.into()))?()
}

pub fn read(game: Game) -> Option<Target> {
    let mut target = read_character(game)?;
    target.phases = phases(game).unwrap_or_default();
    Some(target)
}

fn read_character(game: Game) -> Option<Target> {
    match game {
        Game::DarkSouls1 => {
            use veyveytool_game::command::ValueCommand;
            let target = darksouls1::target::pointer().ok()?;
            let resistances = darksouls1::target::resistances().ok();
            let there = darksouls1::target::position().ok();
            let here = darksouls1::travel::coords().ok().map(|(at, _)| at);
            let places = there.zip(here);
            let facing = darksouls1::target::facing().ok();
            let model = darksouls1::target::chr_id().ok();
            Some(Target {
                name: name_of(game, model).unwrap_or("Locked target").into(),
                model,
                battle_id: darksouls1::target::battle_id().ok(),
                animation: darksouls1::target::animation()
                    .ok()
                    .map(|value| value.to_string()),
                distance: places.and_then(|(there, here)| between(there, here)),
                angle: (places.zip(facing))
                    .and_then(|((there, here), facing)| around(there, facing, here)),
                health: Gauge::new(
                    darksouls1::target::TargetHp.get().ok()? as f32,
                    darksouls1::target::TargetMaxHp.get().ok()? as f32,
                    0,
                ),
                poise: resistances
                    .as_ref()
                    .and_then(|r| Gauge::new(r.poise.current, r.poise.max, 1)),
                timer: resistances.as_ref().map(|r| r.poise_timer.max(0.0)),
                effects: darksouls1::effect::active(target)
                    .map(effects)
                    .unwrap_or_default(),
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
            let here = darksouls2::player::player().ok();
            let here = here.and_then(|mut player| player.coords().ok());
            let facing = target.facing().ok().flatten();
            let model = target.chr_id().ok().and_then(|id| id.try_into().ok());
            let angle = (target.coords().ok().zip(facing).zip(here))
                .and_then(|((there, facing), here)| around(there, facing, here));
            Some(Target {
                name: name_of(game, model).unwrap_or_default().into(),
                model,
                angle,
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
                act: target.last_act().and_then(darksouls2::target::attack_of),
                repeating_act: (target.repeated_action().ok().flatten())
                    .and_then(darksouls2::target::attack_of),
                defenses: (target.defenses())
                    .map(|taken| {
                        ["Magic", "Lightning", "Fire", "Dark"]
                            .into_iter()
                            .zip(taken)
                            .collect()
                    })
                    .unwrap_or_default(),
                resistances: (target.resistances())
                    .map(|meters| {
                        ["Poison", "Toxic", "Bleed"]
                            .into_iter()
                            .zip(meters)
                            .map(|(label, r)| ResistanceMeter {
                                label,
                                kind: None,
                                gauge: Gauge::new(r.current, r.max, 0),
                                immune: r.immune,
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
                distance,
                ..Target::default()
            })
        }
        Game::DarkSouls3 => read_ds3(),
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
            let you = eldenring::player::player().ok().map(|mut you| {
                let distance = target.get_distance(&mut you).ok();
                (distance, you.local_coords().ok())
            });
            let (distance, here) = you.unwrap_or_default();
            let angle = (target
                .local_coords()
                .ok()
                .zip(target.facing().ok())
                .zip(here))
            .and_then(|((there, facing), here)| around(there, facing, here));
            let effects = elden_ring_effects(&mut target).unwrap_or_default();
            let model = target.chr_id().ok().and_then(|id| id.try_into().ok());
            let mut info = Target {
                name: name_of(game, model).unwrap_or_default().into(),
                model,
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
                act: target.get_last_act().ok().map(u32::from),
                repeating_act: target.repeating_act().ok().flatten().map(u32::from),
                animation: target
                    .get_current_animation()
                    .ok()
                    .map(|value| value.to_string()),
                distance,
                angle,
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
                .map(|values| defenses(values, "Holy"))
                .unwrap_or_default();
            Some(info)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Game, around, between, name_of, repeat_act, repeats};
    use std::f32::consts::{FRAC_PI_2, PI};

    #[test]
    fn a_phase_can_be_forced_in_every_game() {
        for game in [
            Game::DarkSouls1,
            Game::DarkSouls2,
            Game::DarkSouls3,
            Game::Bloodborne,
            Game::EldenRing,
        ] {
            let commands = veyveytool_games::commands(game);
            for name in ["target-phase", "target-next-phase"] {
                assert!(commands.get_command(name).is_some(), "{name} in {game}");
            }
            let command = commands.get_command("target-phase").unwrap();
            assert!(crate::action::prepare(command, Some("Phase 2".into())).is_ok());
            assert!(crate::action::prepare(command, Some(" ".into())).is_err());
            assert!(crate::action::prepare(command, None).is_err());
        }
    }

    #[test]
    fn an_enemy_has_its_name_in_every_souls_game() {
        let name = |game, model| name_of(game, Some(model));
        assert_eq!(name(Game::DarkSouls1, 2240), Some("Capra Demon"));
        assert_eq!(name(Game::DarkSouls2, 1020), Some("Hollow Soldier"));
        assert_eq!(name(Game::DarkSouls3, 1090), Some("Pus of Man"));
        assert_eq!(name(Game::EldenRing, 2130), Some("Morgott, the Omen King"));
        assert_eq!(name(Game::DarkSouls3, 9999), None);
        assert_eq!(name_of(Game::DarkSouls3, None), None);
    }

    #[test]
    fn where_you_stand_is_clockwise_from_its_front() {
        let enemy = [10., 3., 20.];
        let side = |facing, [x, z]: [f32; 2]| {
            let you = [enemy[0] + x, 0., enemy[2] + z];
            around(enemy, facing, you).map(|angle| angle.round() % 360.)
        };
        // 0 faces -Z, half a turn +Z, where +X is to the right.
        assert_eq!(side(0., [0., -5.]), Some(0.));
        assert_eq!(side(0., [0., 5.]), Some(180.));
        assert_eq!(side(PI, [0., 5.]), Some(0.));
        assert_eq!(side(PI, [5., 0.]), Some(90.));
        assert_eq!(side(PI, [-5., 0.]), Some(270.));
        assert_eq!(side(FRAC_PI_2, [-5., 0.]), Some(0.));
        assert_eq!(side(f32::NAN, [5., 0.]), None);
        assert_eq!(between(enemy, [13., 3., 24.]), Some(5.));
    }

    #[test]
    fn only_some_games_can_repeat_an_act_by_number() {
        assert!(repeats(Game::EldenRing) && repeats(Game::DarkSouls1));
        assert!(!repeats(Game::Bloodborne));
        assert!(repeat_act(Game::Bloodborne, Some(1)).is_err());
        assert!(repeat_act(Game::EldenRing, Some(1000)).is_err(), "too big");
    }
}
