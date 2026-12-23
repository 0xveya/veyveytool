//! The app icon as a little character. Every movement is a plain function of
//! time, so any frame can be drawn on its own.
use super::ACCENT;
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Height of the part of the window the mascot has to itself.
pub const STAGE_HEIGHT: f32 = 296.;
const SIZE: f32 = 132.;
/// Where its feet are, from the top of the stage.
const GROUND: f32 = 238.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mood {
    /// Bobs and breathes.
    Idle,
    /// Leans back a little.
    Worried,
    Hopping,
    /// One big jump, then bobs.
    Cheering,
    /// Shakes and slumps.
    Dizzy,
    Asleep,
}

/// How the mascot looks at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub x: f32,
    /// Above the ground.
    pub height: f32,
    /// 1 is its own width; what it gains there it loses in height.
    pub width: f32,
    pub opacity: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            x: 0.,
            height: 0.,
            width: 1.,
            opacity: 1.,
        }
    }
}

impl Pose {
    fn blend(self, to: Self, at: f32) -> Self {
        let mix = |from: f32, to: f32| from + (to - from) * at;
        Self {
            x: mix(self.x, to.x),
            height: mix(self.height, to.height),
            width: mix(self.width, to.width),
            opacity: mix(self.opacity, to.opacity),
        }
    }
}

/// A jump that starts at 0 and ends at 1: crouch, fly, land.
fn jump(at: f32, height: f32) -> Pose {
    const CROUCH: f32 = 0.2;
    const LAND: f32 = 0.8;
    let pose = Pose::default();
    if at < CROUCH {
        let bend = (at / CROUCH * PI).sin();
        return Pose {
            width: 1. + 0.14 * bend,
            ..pose
        };
    }
    if at < LAND {
        let flight = (at - CROUCH) / (LAND - CROUCH);
        return Pose {
            height: height * 4. * flight * (1. - flight),
            // Stretched while fast, round at the top.
            width: 1. - 0.08 * (flight * TAU).sin().abs(),
            ..pose
        };
    }
    let landing = (at - LAND) / (1. - LAND);
    Pose {
        width: 1. + 0.18 * (landing * PI).sin() * (1. - landing),
        ..pose
    }
}

fn bob(clock: f32) -> Pose {
    Pose {
        height: 5. + 5. * (clock * 1.9).sin(),
        width: 1. + 0.012 * (clock * 1.9 + 1.).sin(),
        ..Pose::default()
    }
}

impl Mood {
    /// Without motion.
    pub fn rest(self) -> Pose {
        let pose = Pose::default();
        match self {
            Self::Worried => Pose {
                width: 1.05,
                ..pose
            },
            Self::Dizzy => Pose {
                width: 1.09,
                opacity: 0.85,
                ..pose
            },
            Self::Asleep => Pose {
                width: 1.12,
                opacity: 0.6,
                ..pose
            },
            Self::Idle | Self::Hopping | Self::Cheering => pose,
        }
    }

    /// `since` counts the seconds of this mood and `clock` all of them;
    /// `before` is the pose it began in.
    pub fn pose(self, since: f32, clock: f32, before: Pose) -> Pose {
        const HOP: f32 = 0.74;
        const CHEER: f32 = 1.05;
        const BLEND: f32 = 0.22;
        let rest = self.rest();
        let pose = match self {
            Self::Idle => bob(clock),
            Self::Hopping => jump(since / HOP % 1., 34.),
            Self::Cheering if since < CHEER => jump(since / CHEER, 84.),
            Self::Cheering => {
                let settled = ((since - CHEER) / 0.6).min(1.);
                Pose::default().blend(bob(clock), settled)
            }
            Self::Worried => Pose {
                x: 1.5 * (clock * 3.1).sin(),
                ..rest
            },
            Self::Dizzy => Pose {
                x: 13. * (since * 34.).sin() * (-since * 4.5).exp(),
                ..rest
            },
            Self::Asleep => Pose {
                width: rest.width + 0.018 * (clock * 1.3).sin(),
                ..rest
            },
        };
        before.blend(pose, (since / BLEND).min(1.))
    }
}

pub fn stage(icon: Arc<Image>, pose: Pose, mood: Mood) -> impl IntoElement {
    let (width, height) = (SIZE * pose.width, SIZE / pose.width);
    let left = (super::SIZE.0 - width) / 2. + pose.x;
    // The shadow gets smaller and fainter the higher the mascot is.
    let near = 1. / (1. + pose.height / 60.);
    let shadow = SIZE * 0.86 * pose.width * (0.55 + 0.45 * near);
    let glow = if mood == Mood::Asleep { 0.05 } else { 0.28 };
    div()
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(STAGE_HEIGHT))
        .child(
            div()
                .absolute()
                .top(px(GROUND + 9.))
                .left(px((super::SIZE.0 - shadow) / 2. + pose.x))
                .w(px(shadow))
                .h(px(2.))
                .rounded_full()
                .shadow(vec![
                    BoxShadow::new(
                        px(0.),
                        px(0.),
                        rgb(ACCENT).opacity(0.5 * near * pose.opacity).into(),
                    )
                    .blur_radius(px(9.))
                    .spread_radius(px(1.)),
                ]),
        )
        .child(
            div()
                .absolute()
                .top(px(GROUND - pose.height - height))
                .left(px(left))
                .w(px(width))
                .h(px(height))
                .rounded(px(30.))
                .shadow(vec![
                    BoxShadow::new(px(0.), px(6.), rgb(ACCENT).opacity(glow).into())
                        .blur_radius(px(70.)),
                ])
                .child(
                    img(icon)
                        .w(px(width))
                        .h(px(height))
                        .rounded(px(30.))
                        .object_fit(ObjectFit::Fill)
                        .grayscale(mood == Mood::Asleep)
                        .opacity(pose.opacity),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::{Mood, Pose, SIZE};

    const MOODS: [Mood; 6] = [
        Mood::Idle,
        Mood::Worried,
        Mood::Hopping,
        Mood::Cheering,
        Mood::Dizzy,
        Mood::Asleep,
    ];

    #[test]
    fn every_mood_moves_smoothly_and_stays_on_stage() {
        const FRAME: f32 = 1. / 120.;
        for mood in MOODS {
            let mut last = Pose::default();
            for frame in 0..1200 {
                let time = frame as f32 * FRAME;
                let pose = mood.pose(time, time, Pose::default());
                assert!((-0.01..=90.).contains(&pose.height), "{mood:?} {pose:?}");
                assert!((0.8..=1.25).contains(&pose.width), "{mood:?} {pose:?}");
                // Its top stays inside the window.
                assert!(super::GROUND - pose.height - SIZE / pose.width > 0.);
                let step = (pose.height - last.height).abs() + (pose.x - last.x).abs();
                assert!(step < 9., "{mood:?} jumps at {time}: {last:?} {pose:?}");
                assert!((pose.width - last.width).abs() < 0.05, "{mood:?} {time}");
                last = pose;
            }
        }
    }

    #[test]
    fn a_mood_begins_where_the_last_one_ended() {
        let before = Pose {
            x: 3.,
            height: 20.,
            width: 0.95,
            opacity: 0.7,
        };
        for mood in MOODS {
            assert_eq!(mood.pose(0., 12., before), before, "{mood:?}");
        }
    }
}
