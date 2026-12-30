//! The app icon as a little character. What it does in a [`Mood`] is a plain
//! function of time; springs lead from one mood to the next.
use super::motion::Spring;
use super::{ACCENT, mix};
use gpui_kit::prelude::*;
use gpui_kit::*;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// The app can show a custom icon. Setup always has the same picture.
pub trait Picture {
    fn picture(&self, radius: Pixels, grayscale: bool) -> impl Styled + IntoElement;
}

impl Picture for Arc<Image> {
    fn picture(&self, radius: Pixels, grayscale: bool) -> impl Styled + IntoElement {
        img(self.clone())
            .rounded(radius)
            .object_fit(ObjectFit::Fill)
            .grayscale(grayscale)
    }
}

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
    fn values(self) -> [f32; 4] {
        [self.x, self.height, self.width, self.opacity]
    }

    fn plus(self, by: [f32; 4]) -> Self {
        Self {
            x: self.x + by[0],
            height: (self.height + by[1]).max(0.),
            width: self.width + by[2],
            opacity: self.opacity + by[3],
        }
    }
}

/// A jump that starts at 0 and ends at 1: crouch, fly, land.
fn jump(at: f32, height: f32) -> Pose {
    const CROUCH: f32 = 0.2;
    const LAND: f32 = 0.8;
    let pose = Pose::default();
    if at < CROUCH {
        let bend = (at / CROUCH * PI).sin().powi(2);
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
            width: 1. - 0.08 * (flight * TAU).sin().powi(2),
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

    /// `since` counts the seconds of this mood and `clock` all of them.
    fn pose(self, since: f32, clock: f32) -> Pose {
        const HOP: f32 = 0.74;
        const CHEER: f32 = 1.05;
        let rest = self.rest();
        match self {
            Self::Idle => bob(clock),
            Self::Hopping => jump(since / HOP % 1., 34.),
            Self::Cheering if since < CHEER => jump(since / CHEER, 84.),
            Self::Cheering => {
                let settled = ((since - CHEER) / 0.9).min(1.);
                let settled = settled * settled * (3. - 2. * settled);
                let (still, bobbing) = (Pose::default(), bob(clock));
                Pose {
                    height: mix(still.height, bobbing.height, settled),
                    width: mix(still.width, bobbing.width, settled),
                    ..still
                }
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
        }
    }
}

/// The mascot from frame to frame.
pub struct Mascot {
    mood: Mood,
    since: f32,
    clock: f32,
    pose: Pose,
    /// How fast each value of the pose changes, per second.
    speed: [f32; 4],
    /// What's left of the last mood: how far the pose is from this one's.
    carried: [Spring; 4],
    /// Seconds since it was poked, while it still hops from that.
    poked: Option<f32>,
    /// Pops in when the window opens.
    size: Spring,
    /// Shifts a little toward the mouse.
    drawn: Spring,
    /// From awake to asleep.
    asleep: Spring,
}

impl Mascot {
    pub fn new(mood: Mood) -> Self {
        Self {
            mood,
            since: 0.,
            clock: 0.,
            pose: mood.pose(0., 0.),
            speed: [0.; 4],
            carried: [Spring::new(0., 16., 1.); 4],
            poked: None,
            size: Spring::new(0.3, 15., 0.5),
            drawn: Spring::new(0., 7., 1.),
            asleep: Spring::new(0., 6., 1.),
        }
    }

    /// Goes on by `elapsed` seconds. `mouse` is where the mouse is, from -1 at
    /// the left edge of the window to 1 at the right.
    pub fn advance(&mut self, mood: Mood, elapsed: f32, mouse: f32) {
        if elapsed <= 0. {
            return;
        }
        self.clock += elapsed;
        self.since += elapsed;
        if mood != self.mood {
            (self.mood, self.since, self.poked) = (mood, 0., None);
            self.carry_over();
        }
        for spring in &mut self.carried {
            spring.follow(0., elapsed);
        }
        self.size.follow(1., elapsed);
        self.drawn.follow(6. * mouse.clamp(-1., 1.), elapsed);
        let asleep = if mood == Mood::Asleep { 1. } else { 0. };
        self.asleep.follow(asleep, elapsed);

        let mut pose = mood.pose(self.since, self.clock);
        if let Some(since) = &mut self.poked {
            const TIME: f32 = 0.7;
            *since += elapsed;
            let hop = jump((*since / TIME).min(1.), 40.);
            pose.height += hop.height;
            pose.width *= hop.width;
            if *since >= TIME {
                self.poked = None;
            }
        }
        let pose = pose.plus(self.carried.map(|spring| spring.at));
        let (from, to) = (self.pose.values(), pose.values());
        self.speed = std::array::from_fn(|i| (to[i] - from[i]) / elapsed);
        self.pose = pose;
    }

    /// Begins the new mood at the place and speed of the last one.
    fn carry_over(&mut self) {
        const MOMENT: f32 = 0.004;
        let now = self.mood.pose(0., self.clock).values();
        let soon = self.mood.pose(MOMENT, self.clock + MOMENT).values();
        let before = self.pose.values();
        for (i, spring) in self.carried.iter_mut().enumerate() {
            let speed = (soon[i] - now[i]) / MOMENT;
            spring.launch(before[i] - now[i], self.speed[i] - speed);
        }
    }

    /// A hop for whoever clicks it, unless it's busy or asleep.
    pub fn poke(&mut self) {
        let free = matches!(self.mood, Mood::Idle | Mood::Worried | Mood::Cheering);
        if free && self.poked.is_none() {
            self.poked = Some(0.);
        }
    }

    /// Without motion.
    pub fn rest(&mut self, mood: Mood) {
        self.mood = mood;
        self.pose = mood.rest();
        self.size.rest(1.);
        self.asleep.rest(if mood == Mood::Asleep { 1. } else { 0. });
    }

    /// Draws it with everything `scale` times as large.
    pub fn stage(&self, icon: &impl Picture, scale: f32) -> Div {
        let pose = self.pose;
        let x = pose.x + self.drawn.at;
        let size = SIZE * self.size.at.max(0.);
        let (width, height) = (size * pose.width, size / pose.width);
        let center = super::SIZE.0 / 2. + x * scale;
        // The shadow gets smaller and fainter the higher the mascot is.
        let near = 1. / (1. + pose.height / 60.);
        let shadow = size * 0.86 * pose.width * (0.55 + 0.45 * near);
        let asleep = self.asleep.at.clamp(0., 1.);
        let glow = mix(0.28, 0.05, asleep);
        let at = |value: f32| px(value * scale);
        let picture = |grayscale| {
            icon.picture(at(30.), grayscale)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
        };
        let ground = div()
            .absolute()
            .top(at(GROUND + 9.))
            .left(px(center - shadow * scale / 2.))
            .w(at(shadow))
            .h(px(2.))
            .rounded_full()
            .shadow(vec![
                BoxShadow::new(
                    px(0.),
                    px(0.),
                    ACCENT.rgb().opacity(0.5 * near * pose.opacity).into(),
                )
                .blur_radius(at(9.))
                .spread_radius(px(1.)),
            ]);
        let body = div()
            .absolute()
            .top(at(GROUND - pose.height - height))
            .left(px(center - width * scale / 2.))
            .w(at(width))
            .h(at(height))
            .rounded(at(30.))
            .shadow(vec![
                BoxShadow::new(px(0.), at(6.), ACCENT.rgb().opacity(glow).into())
                    .blur_radius(at(70.)),
            ])
            .child(picture(false).opacity(pose.opacity))
            .when(asleep > 0., |body| {
                body.child(picture(true).opacity(asleep * pose.opacity))
            });
        div()
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(at(STAGE_HEIGHT))
            .child(ground)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{Mascot, Mood, SIZE};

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
            let mut last = mood.pose(0., 0.);
            for frame in 0..1200 {
                let time = frame as f32 * FRAME;
                let pose = mood.pose(time, time);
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
    fn one_mood_flows_into_the_next() {
        const FRAME: f32 = 1. / 120.;
        for (first, then) in MOODS
            .iter()
            .flat_map(|first| MOODS.map(|then| (*first, then)))
        {
            // Whatever the first one is doing at the time.
            for frames in 60..160 {
                let mut mascot = Mascot::new(first);
                for _ in 0..frames {
                    mascot.advance(first, FRAME, 0.);
                }
                let mut last = mascot.pose;
                for _ in 0..240 {
                    mascot.advance(then, FRAME, 0.);
                    let pose = mascot.pose;
                    let step = (pose.height - last.height).abs() + (pose.x - last.x).abs();
                    assert!(step < 9.5, "{first:?} to {then:?}: {last:?} {pose:?}");
                    assert!((pose.width - last.width).abs() < 0.05);
                    assert!(pose.height >= 0. && (0.7..1.4).contains(&pose.width));
                    last = pose;
                }
                let goal = then.pose(mascot.since, mascot.clock);
                assert!((mascot.pose.height - goal.height).abs() < 0.1);
            }
        }
    }

    #[test]
    fn a_poke_is_one_hop() {
        let mut mascot = Mascot::new(Mood::Idle);
        mascot.advance(Mood::Idle, 1., 0.);
        mascot.poke();
        let highest = (0..60).fold(0f32, |highest, _| {
            mascot.advance(Mood::Idle, 1. / 60., 0.);
            highest.max(mascot.pose.height)
        });
        assert!(highest > 35.);
        assert!(mascot.poked.is_none() && mascot.pose.height <= 10.);
        mascot.advance(Mood::Hopping, 0.1, 0.);
        mascot.poke();
        assert!(mascot.poked.is_none());
    }
}
