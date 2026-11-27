use super::Message;
use crate::app::control_button;
use gubtool_bindings::{Game, bloodborne, darksouls2, darksouls3, eldenring};
use iced::{
    Border, Color, Element, Fill, Theme,
    widget::{button, column, container, grid, progress_bar, row, text},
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Overview,
    Poise,
    Activity,
}

impl Panel {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Poise, Self::Activity];

    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Target health",
            Self::Poise => "Poise tracker",
            Self::Activity => "Target activity",
        }
    }
}

fn meter<'a>(label: &'static str, gauge: Option<&Gauge>, color: Color) -> Element<'a, Message> {
    let (current, max, digits) =
        gauge.map_or((0.0, 1.0, 0), |g| (g.current, g.max, g.fraction_digits));
    column![
        row![
            text(label).size(14).width(Fill),
            text(if gauge.is_some() {
                format!("{current:.digits$} / {max:.digits$}")
            } else {
                "— / —".into()
            })
            .size(18)
            .font(iced::Font::MONOSPACE),
        ]
        .align_y(iced::Center),
        progress_bar(0.0..=max, current.clamp(0.0, max))
            .girth(18)
            .style(move |theme: &Theme| {
                let mut style = progress_bar::primary(theme);
                style.bar = color.into();
                style
            }),
    ]
    .spacing(10)
    .into()
}

pub fn pop_out(panel: Panel) -> Element<'static, Message> {
    iced::widget::tooltip(
        button(
            iced::widget::svg(iced::widget::svg::Handle::from_memory(include_bytes!(
                "../../assets/pop-out.svg"
            )))
            .width(18)
            .height(18),
        )
        .padding([2, 8])
        .style(control_button)
        .on_press(Message::PopOut(panel)),
        text("Pop out").size(12),
        iced::widget::tooltip::Position::Bottom,
    )
    .into()
}

pub fn panel(
    snapshot: Option<&Target>,
    connected: bool,
    panel: Panel,
    show_pop_out: bool,
) -> Element<'_, Message> {
    let mut title = row![text(panel.label()).size(17).width(Fill)].align_y(iced::Center);
    if show_pop_out {
        title = title.push(pop_out(panel));
    }
    let mut content = column![title].spacing(14);
    content = content.push(
        text(snapshot.map_or(
            if connected {
                "No target locked on"
            } else {
                "Attach to view target data"
            },
            |target| target.name.as_str(),
        ))
        .size(14),
    );
    match panel {
        Panel::Overview => {
            let gauge = snapshot.and_then(|target| target.health.as_ref());
            let fraction = gauge.map_or(1.0, |g| g.current / g.max);
            let color = if fraction < 0.25 {
                Color::from_rgb8(235, 96, 104)
            } else if fraction < 0.5 {
                Color::from_rgb8(240, 189, 108)
            } else {
                Color::from_rgb8(133, 209, 159)
            };
            content = content.push(meter("Health", gauge, color));
        }
        Panel::Poise => {
            content = content.push(meter(
                "Poise",
                snapshot.and_then(|target| target.poise.as_ref()),
                Color::from_rgb8(200, 172, 238),
            ));
            if let Some(gauge) = snapshot.and_then(|target| target.posture.as_ref()) {
                content = content.push(meter(
                    "Posture",
                    Some(gauge),
                    Color::from_rgb8(239, 190, 110),
                ));
            }
            content = content.push(
                row![
                    text("Reset timer").size(14).width(Fill),
                    text(
                        snapshot
                            .and_then(|target| target.timer)
                            .filter(|value| value.is_finite())
                            .map_or_else(|| "—".into(), |value| format!("{value:.2} s"))
                    )
                    .size(20)
                    .font(iced::Font::MONOSPACE),
                ]
                .align_y(iced::Center),
            );
        }
        Panel::Activity => {
            let property = |label, value: Option<String>| {
                row![
                    text(label).size(14).width(Fill),
                    text(value.unwrap_or_else(|| "—".into()))
                        .size(16)
                        .font(iced::Font::MONOSPACE),
                ]
                .align_y(iced::Center)
            };
            content = content
                .push(property(
                    "Last act",
                    snapshot.and_then(|t| t.last_act.clone()),
                ))
                .push(property(
                    "Animation",
                    snapshot.and_then(|t| t.animation.clone()),
                ))
                .push(property(
                    "Distance",
                    snapshot.and_then(|t| t.distance).map(|v| format!("{v:.2}")),
                ));
        }
    }
    container(content)
        .padding(16)
        .width(Fill)
        .style(|_| container::Style {
            background: Some(Color::from_rgb8(19, 18, 22).into()),
            border: Border {
                color: Color::from_rgb8(49, 46, 54),
                width: 1.0,
                radius: 6.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

pub fn view(snapshot: Option<&Target>, connected: bool) -> Element<'_, Message> {
    grid(
        Panel::ALL
            .into_iter()
            .map(|kind| panel(snapshot, connected, kind, true)),
    )
    .fluid(290)
    .spacing(12)
    .into()
}
