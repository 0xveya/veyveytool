use super::Message;
use gubtool_bindings::{Game, bloodborne, darksouls2, darksouls3, eldenring};
use iced::{
    Element, Fill,
    widget::{column, progress_bar, row, text},
};

#[derive(Default)]
pub struct Target {
    name: String,
    health: Option<Gauge>,
    poise: Option<Gauge>,
    posture: Option<Gauge>,
    timer: Option<f32>,
    last_act: Option<String>,
    animation: Option<String>,
    distance: Option<f32>,
}

struct Gauge {
    current: f32,
    max: f32,
    fraction_digits: usize,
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

pub fn view(snapshot: Option<&Target>, connected: bool) -> Element<'_, Message> {
    let Some(target) = snapshot else {
        return text(if connected {
            "No target locked on."
        } else {
            "Attach to view live target data."
        })
        .size(14)
        .into();
    };
    let mut meters = column![text(&target.name).size(20)].spacing(7).width(Fill);
    for (label, gauge) in [
        ("Health", &target.health),
        ("Poise", &target.poise),
        ("Posture", &target.posture),
    ] {
        if let Some(Gauge {
            current,
            max,
            fraction_digits,
        }) = gauge
        {
            let digits = *fraction_digits;
            meters = meters.push(
                row![
                    text(label).width(72).size(13),
                    progress_bar(0.0..=*max, current.clamp(0.0, *max)).girth(7),
                    text(format!("{current:.digits$} / {max:.digits$}"))
                        .width(110)
                        .size(13),
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
    }
    let properties = [
        target
            .timer
            .map(|value| format!("Reset timer  {value:.2} s")),
        target
            .last_act
            .as_ref()
            .map(|value| format!("Last act  {value}")),
        target
            .animation
            .as_ref()
            .map(|value| format!("Animation  {value}")),
        target.distance.map(|value| format!("Distance  {value:.2}")),
    ];
    let details = row(properties
        .into_iter()
        .flatten()
        .map(|label| text(label).size(13).into()))
    .spacing(14)
    .wrap();
    meters.push(details).into()
}
