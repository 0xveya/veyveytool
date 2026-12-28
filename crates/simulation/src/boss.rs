//! The way a boss goes while it attacks, from where it begins and where the player is.
use crate::moving::{Moves, PLAYER, Playing, Room, Stand, counting, wrapped};
use glam::Vec3;
use std::sync::Arc;

/// How a boss moves whatever it does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Build {
    /// How fast it turns while its animation doesn't say, in degrees per second.
    pub turns: f32,
    /// The room it takes up.
    pub room: Room,
    /// Whether the player stops it. One made of many bodies goes through them.
    pub is_one_body: bool,
}

/// A boss on its way.
#[derive(Clone, Debug)]
pub struct Boss {
    pub at: Stand,
    build: Build,
    playing: Playing,
    /// When the frame before began, in seconds of the animation.
    before: f32,
    /// The lunge that goes on, by its place among those of the animation, and how much
    /// further it takes the boss.
    lunge: Option<(usize, f32)>,
}

impl Boss {
    pub fn new(build: Build, at: Stand, playing: Playing) -> Self {
        /// About a frame. What begins in the first frame of an animation counts from there.
        const FRAME: f32 = 0.02;
        Self {
            at,
            build,
            before: playing.time - FRAME,
            playing,
            lunge: None,
        }
    }

    /// Goes over to some time of another animation.
    pub fn play(self, moves: Arc<Moves>, time: f32) -> Self {
        Self::new(self.build, self.at, self.playing.then(moves, time))
    }

    /// Goes on until some time of the animation. `player` is where the player was in the
    /// frame before.
    pub fn step(&mut self, until: f32, player: Vec3) {
        let moves = Arc::clone(&self.playing.moves);
        let from = self.playing.time;
        self.aim(&moves, player);
        let step = self.playing.step(until);
        let factor = self.lunge.map_or(1., |(_, factor)| factor);
        let way = step.way * Vec3::new(factor, 1., factor);
        let mut way = self.at.turned(way);
        if self.build.is_one_body && !self.passes(until - from) {
            way = self.build.room.stopped(self.at.place, way, PLAYER, player);
        }

        let turns = counting(&moves.turns, from, until).map(|event| moves.turns[event].does);
        let most = turns.unwrap_or(self.build.turns).to_radians() * (until - from);
        let beside = counting(&moves.aims, from, until).map(|event| moves.aims[event].does);
        let wanted = self.at.facing_to(player) - beside.unwrap_or(0.).to_radians();
        let left = wrapped(wanted - self.at.facing);
        let turn = left.clamp(-most.max(0.), most.max(0.));

        self.at.place += way;
        self.at.facing = wrapped(self.at.facing + step.turn + turn);
        self.before = from;
    }

    /// Whether it went through others in the last seconds.
    pub fn passes(&self, seconds: f32) -> bool {
        let until = self.playing.time;
        let mut passes = self.playing.moves.passes.iter();
        passes.any(|event| event.from < until && event.until > until - seconds)
    }

    /// A lunge is measured once, where the boss and the player were as it began.
    fn aim(&mut self, moves: &Moves, player: Vec3) {
        let lunge = counting(&moves.lunges, self.before, self.playing.time);
        self.lunge = lunge.map(|lunge| match self.lunge {
            Some(now) if now.0 == lunge => now,
            _ => {
                let factor = moves.lunges[lunge].does.factor(self.at.place, player);
                (lunge, factor)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moving::{During, Lunge};
    use glam::Vec4;
    use std::f32::consts::PI;
    use veyveytool_havok::RootMotion;

    const BUILD: Build = Build {
        turns: 90.,
        room: Room {
            radius: 0.55,
            height: 3.,
        },
        is_one_body: false,
    };

    /// Goes 2 m straight ahead in a second.
    fn charge() -> Moves {
        Moves {
            motion: Some(RootMotion {
                duration: 1.,
                samples: vec![Vec4::ZERO, Vec4::new(0., 0., -2., 0.)],
            }),
            ..Moves::default()
        }
    }

    fn during<T>(from: f32, until: f32, does: T) -> During<T> {
        During { from, until, does }
    }

    /// Where a boss that begins at 0 and looks along `z` is after each quarter of a second.
    fn goes(build: Build, moves: Moves, players: [Vec3; 4]) -> [Stand; 4] {
        let playing = Playing::new(Arc::new(moves), 0.);
        let mut boss = Boss::new(build, Stand::default(), playing);
        let mut quarters = 1..;
        players.map(|player| {
            boss.step(quarters.next().unwrap() as f32 / 4., player);
            boss.at
        })
    }

    #[test]
    fn it_turns_towards_the_player_as_fast_as_it_may() {
        let still = Moves {
            turns: vec![during(0.5, 0.75, 20.)],
            aims: vec![during(0.75, 1., 90.)],
            ..Moves::default()
        };
        let player = Vec3::new(3., 0., 0.);
        let facings = goes(BUILD, still, [player; 4]).map(|at| at.facing.to_degrees());
        // It turns 90° a second, but 20° a second in the last two frames, since an event also
        // counts in the frame that begins as it ends. In the last one it looks a quarter
        // beside the player, so it turns back.
        for (facing, expected) in facings.into_iter().zip([22.5, 45., 50., 45.]) {
            assert!((facing - expected).abs() < 1e-3, "{facings:?}");
        }
    }

    #[test]
    fn a_lunge_goes_by_where_the_player_was_as_it_began() {
        let lunge = Lunge {
            usual: 1.,
            least: 0.,
            most: 9.,
            short_of: 1.,
            side: 0.,
        };
        let moves = Moves {
            lunges: vec![during(0.2, 9., lunge)],
            ..charge()
        };
        let player = |z| Vec3::new(0., 0., z);
        // It is worked out after the first quarter, half a metre in: 3 m short of 1 m away.
        let ends = goes(BUILD, moves, [100., 4.5, 50., 50.].map(player));
        assert_eq!(ends.map(|at| at.place.z), [0.5, 2., 3.5, 5.]);
    }

    #[test]
    fn the_player_stops_it_unless_an_event_lets_it_through() {
        let build = Build {
            is_one_body: true,
            ..BUILD
        };
        let player = Vec3::new(0., 0., 2.25);
        let far = |moves| goes(build, moves, [player; 4]).map(|at| at.place.z);
        assert_eq!(far(charge()), [0.5, 1., 1.25, 1.25]);
        let through = Moves {
            passes: vec![during(0.8, 0.9, ())],
            ..charge()
        };
        assert_eq!(far(through), [0.5, 1., 1.25, 1.75]);
    }

    #[test]
    fn it_goes_the_way_it_looks() {
        let playing = Playing::new(Arc::new(charge()), 0.);
        let at = Stand {
            place: Vec3::ONE,
            facing: PI / 2.,
        };
        let build = Build { turns: 0., ..BUILD };
        let mut boss = Boss::new(build, at, playing);
        boss.step(1., Vec3::ZERO);
        let place = boss.at.place;
        assert!(place.distance(Vec3::new(3., 1., 1.)) < 1e-5, "{place}");
    }
}
