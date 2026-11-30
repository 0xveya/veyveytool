use gubtool_bindings::{Game, bloodborne, darksouls1, darksouls2, darksouls3, eldenring};
#[derive(Clone, Default)]
pub struct Target {
    pub name: String,
    pub health: Option<Gauge>,
    pub poise: Option<Gauge>,
    pub current_poise: Option<f32>,
    pub posture: Option<Gauge>,
    pub timer: Option<f32>,
    pub last_act: Option<String>,
    pub animation: Option<String>,
    pub distance: Option<f32>,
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
            use shared::command::ValueCommand;
            darksouls1::target::pointer().ok()?;
            Some(Target {
                name: "Locked target".into(),
                health: Gauge::new(
                    darksouls1::target::TargetHp.get().ok()? as f32,
                    darksouls1::target::TargetMaxHp.get().ok()? as f32,
                    0,
                ),
                current_poise: darksouls1::target::TargetPoise.get().ok(),
                timer: darksouls1::target::TargetPoiseTimer
                    .get()
                    .ok()
                    .map(|value| value.max(0.0)),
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
            Some(Target {
                name: target.name_from_chr_id().into(),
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
                ..Target::default()
            })
        }
    }
}
