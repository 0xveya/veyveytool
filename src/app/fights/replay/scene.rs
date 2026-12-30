//! A recorded try with everything that is drawn of it, worked out for each of its frames.
use super::{
    super::{
        film::{self, FADES, LINE, STRENGTH, followed},
        map::Leg,
    },
    plan::legs,
    versions::{Places, Version, Wanted},
};
use crate::app::{
    inspector::{Bodies, Motion},
    stage::{Bones, Pose},
};
use anyhow::{Context as _, Result, ensure};
use std::{collections::HashMap, path::Path, sync::Arc};
use veyveytool_core::fights::attacks::recap::Recap;
use veyveytool_fights::{Ticks, movement};
use veyveytool_inspector::model::{
    Blast, Camera, Figure, Mat4, Model, Overlay, Trail, Vec3, Volume,
};
use veyveytool_simulation::{
    capsule::Capsule,
    recorded::{Posed, Weapon, posed},
};
use veyveytool_thumbnails::steps;

const SECOND: f32 = 10_000_000.;
/// How long the player's body shows that they were hit, in seconds.
const HURTS: f32 = 0.25;
/// How long before it can hit the trail of a blade begins, in seconds.
const LEAD: f32 = 0.12;
/// How long the line behind something that flies is, in seconds.
const TAIL: f32 = 0.08;
/// What moves less than this in all doesn't fly, in metres.
const STILL: f32 = 0.1;
/// How far the ground goes on around both, in metres.
const AROUND: f32 = 5.;
/// The camera takes in every pose this far apart.
const STEP: Ticks = 1_000_000;

fn seconds(from: Ticks, until: Ticks) -> f32 {
    (until as f64 - from as f64) as f32 / SECOND
}

pub(super) struct Scene {
    moments: Vec<Moment>,
    /// What the weapons of the boss went over right before each time.
    trail: Vec<(Ticks, [Vec3; 4])>,
    /// Where the body of the boss is when it stands still.
    rest: Vec3,
    /// How far both went from where the attack began, in metres.
    reach: f32,
    /// Both from above during each attack.
    pub legs: Vec<Leg>,
    /// Has both in view while the attack goes on that it is about.
    pub camera: Camera,
    /// What it would have been like with the other versions of that attack.
    pub versions: Vec<Version>,
}

/// Capsules by their ends and how thick they are.
pub(super) type LineUp = Vec<([Vec3; 2], f32)>;

struct Moment {
    at: Ticks,
    bones: Arc<Vec<Mat4>>,
    root: Mat4,
    player: LineUp,
    /// What can hit, or thin lines where that will be next.
    weapons: LineUp,
    /// In the space of the model.
    shots: Vec<Blast>,
}

/// What is known about a try.
pub(super) struct Recording<'a> {
    /// Has where everyone was.
    pub file: &'a Path,
    /// The number of everything that was shot by anyone but the player, with the bullet that
    /// it is in the game's files.
    pub shots: HashMap<u32, u32>,
    pub recap: &'a Recap,
    /// Whether the map follows the boss, so that other tries can be on it, too.
    pub follows: bool,
    /// The other versions of the attack.
    pub versions: Vec<Wanted>,
}

/// The colors that depend on the theme.
pub(super) struct Colors {
    pub player: [u8; 3],
    pub hurt: [u8; 3],
    /// What hits.
    pub hits: [u8; 3],
}

fn part(capsule: &Capsule, home: &Mat4) -> ([Vec3; 2], f32) {
    (
        capsule.ends.map(|end| home.transform_point3(end)),
        capsule.radius,
    )
}

/// What can hit, or thin lines where that will be next.
pub(super) fn line_up(weapons: &[Weapon], home: &Mat4) -> LineUp {
    let shapes = weapons.iter().flat_map(|weapon| {
        weapon.shape.iter().map(|shape| {
            let (ends, radius) = part(shape, home);
            (ends, if weapon.wait > 0. { LINE } else { radius })
        })
    });
    shapes.collect()
}

/// Where something is on its way from `b` to `c`, which it goes through in a curve (a
/// Catmull-Rom spline) with the places before and after.
fn on_the_way([a, b, c, d]: [Vec3; 4], part: f32) -> Vec3 {
    let (squared, cubed) = (part * part, part * part * part);
    let bends = (2. * a - 5. * b + 4. * c - d) * squared + (3. * (b - c) + d - a) * cubed;
    b + ((c - a) * part + bends) / 2.
}

/// How a part of a weapon goes from one frame to the next.
pub(super) struct Way {
    /// Where its ends are in both and in those around them.
    ends: [[Vec3; 2]; 4],
    /// Whether it could already hit in the first one.
    pub is_hitting: bool,
}

impl Way {
    fn at(&self, part: f32) -> [Vec3; 2] {
        [0, 1].map(|end| on_the_way(self.ends.map(|ends| ends[end]), part))
    }

    /// Where its ends are after each of so many parts of the way.
    pub fn parts(&self, count: usize) -> impl Iterator<Item = (f32, [Vec3; 2])> {
        let parts = (1..=count).map(move |part| part as f32 / count as f32);
        parts.map(|part| (part, self.at(part)))
    }

    /// Into how many it has to be divided so that there are no gaps in what is within `radius`
    /// of it.
    pub fn steps(&self, radius: f32) -> usize {
        let [_, from, to, _] = &self.ends;
        steps(from, to, radius)
    }
}

/// How a part of the weapon in a strike gets to where it is in the `nth` frame. `None` when it
/// wasn't there before.
pub(super) fn between(frames: &[Posed], nth: usize, strike: usize, place: usize) -> Option<Way> {
    let animation = frames[nth].boss.animation;
    let part = |nth: Option<usize>| {
        let frame = frames.get(nth?)?;
        let is_same = frame.boss.animation == animation;
        let mut weapons = frame.weapons.iter().filter(|_| is_same);
        let weapon = weapons.find(|weapon| weapon.strike == strike)?;
        Some((weapon.shape.get(place)?.ends, weapon.wait))
    };
    let (before, wait) = part(nth.checked_sub(1))?;
    let (now, _) = part(Some(nth))?;
    let earlier = part(nth.checked_sub(2)).map_or(before, |(ends, _)| ends);
    let later = part(Some(nth + 1)).map_or(now, |(ends, _)| ends);
    Some(Way {
        ends: [earlier, before, now, later],
        is_hitting: wait <= 0.,
    })
}

/// The surfaces that blades went over, while they can hit and right before. Balls have none.
fn swept(frames: &[Posed], home: &Mat4) -> Vec<(Ticks, [Vec3; 4])> {
    const SHORT: f32 = 0.1;
    /// A fast blade goes far from one frame to the next.
    const PARTS: usize = 4;
    let mut trail = Vec::new();
    for (nth, now) in frames.iter().enumerate() {
        for weapon in now.weapons.iter().filter(|weapon| weapon.wait <= LEAD) {
            for (place, shape) in weapon.shape.iter().enumerate() {
                if shape.ends[0].distance(shape.ends[1]) < SHORT {
                    continue;
                }
                let Some(way) = between(frames, nth, weapon.strike, place) else {
                    continue;
                };
                let placed = |ends: [Vec3; 2]| ends.map(|end| home.transform_point3(end));
                let mut before = placed(way.at(0.));
                trail.extend(way.parts(PARTS).map(|(_, ends)| {
                    let [next_from, next_to] = placed(ends);
                    let [from, to] = std::mem::replace(&mut before, [next_from, next_to]);
                    (now.at, [from, to, next_to, next_from])
                }));
            }
        }
    }
    trail
}

/// Everything that was shot in one of the frames, with where it was each time.
#[derive(Default)]
pub(super) struct Shots {
    all: Vec<(Volume, Vec<(Ticks, Vec3)>)>,
}

impl Shots {
    fn new(frames: &[Posed], home: &Mat4, model: &Model, ids: &HashMap<u32, u32>) -> Self {
        let mut ways: HashMap<u32, Vec<(Ticks, Vec3)>> = HashMap::new();
        for frame in frames {
            for (thing, place) in &frame.others {
                let place = home.transform_point3(*place);
                ways.entry(*thing).or_default().push((frame.at, place));
            }
        }
        let all = ways.into_iter().filter_map(|(thing, way)| {
            let bullet = i32::try_from(*ids.get(&thing)?).ok()?;
            Some((model.volume(bullet)?, way))
        });
        Self { all: all.collect() }
    }

    /// Those that are there or were a moment ago.
    pub fn at(&self, at: Ticks) -> impl Iterator<Item = Blast> {
        self.all.iter().filter_map(move |(volume, way)| {
            let begun = way.partition_point(|(seen, _)| *seen <= at);
            let (last, center) = *way.get(begun.checked_sub(1)?)?;
            let first = way[0];
            let flies = first.1.distance(way[way.len() - 1].1) > STILL;
            let left = match begun == way.len() && at > last {
                true if flies => 0.,
                true => Volume::left(seconds(last, at)),
                false => 1.,
            };
            let tail = way[..begun].iter();
            let tail = tail
                .rev()
                .find(|(seen, _)| seconds(*seen, last) >= TAIL)
                .or(way.first())
                .filter(|_| flies);
            (left > 0.).then(|| Blast {
                center,
                radius: volume.radius(seconds(first.0, last)),
                color: volume.color,
                alpha: left,
                from: tail.map(|(_, place)| *place),
            })
        })
    }
}

/// Where a shot was and is, and how far around it hits.
pub(super) struct Passed {
    pub ends: [Vec3; 2],
    pub radius: f32,
}

impl Shots {
    /// What each of them went over between the last two frames.
    pub fn passed(&self, at: Ticks) -> impl Iterator<Item = Passed> {
        self.all.iter().filter_map(move |(volume, way)| {
            let now = way.binary_search_by_key(&at, |(seen, _)| *seen).ok()?;
            let (_, before) = way[now.saturating_sub(1)];
            Some(Passed {
                ends: [before, way[now].1],
                radius: volume.radius(seconds(way[0].0, at)),
            })
        })
    }
}

impl Scene {
    /// `camera` looks from the wanted side. `param` is the form of the boss that `motion`
    /// shows.
    pub fn new(
        (bodies, param): (&mut Bodies, u32),
        motion: &Motion,
        recorded: Recording,
        camera: Camera,
    ) -> Result<Self> {
        let Recording {
            file,
            shots,
            recap,
            follows,
            versions,
        } = recorded;
        let movement = std::fs::read(file).with_context(|| format!("Read {}", file.display()))?;
        let movement = movement::read(&movement)?;
        let fighters = bodies.fighters(param)?;
        let fighters = fighters.context("The boss isn't in the game's files")?;
        let during = recap.from..=recap.until;
        let turning = fighters.boss.at_rest();
        let frames = posed(&movement, recap.thing, &fighters, turning, &during);
        // As if the boss began the attack at the origin, so that it is seen from the side that
        // the attack by itself was.
        let begun = frames.iter().find(|frame| frame.at >= recap.begun);
        let begun = begun.or(frames.last());
        let home = begun.context("The recording has nothing of it")?;
        let home = home.boss.matrix().inverse();
        let shots = Shots::new(&frames, &home, &motion.model, &shots);
        let legs = legs(&frames, (&shots, &home), recap, follows);
        let leg = legs.iter().find(|leg| leg.is_it);
        let versions = versions.iter().filter_map(|wanted| {
            let places = Places {
                home: &home,
                leg: leg?,
            };
            Version::new(wanted, &movement, (&fighters, motion), recap, places)
        });
        let versions = versions.collect();
        let mut last: Option<Arc<Vec<Mat4>>> = None;
        let moments = frames.iter().filter_map(|frame| {
            let boss = &frame.boss;
            let bones = fighters
                .boss
                .bones(boss.animation, boss.time, &frame.turns)
                .or_else(|| last.clone())?;
            last = Some(bones.clone());
            let root = home * frame.place;
            let back = root.inverse();
            let shots = shots.at(frame.at).map(|shot| Blast {
                center: back.transform_point3(shot.center),
                from: shot.from.map(|from| back.transform_point3(from)),
                ..shot
            });
            Some(Moment {
                at: frame.at,
                bones,
                root,
                player: frame.player.iter().map(|one| part(one, &home)).collect(),
                weapons: line_up(&frame.weapons, &home),
                shots: shots.collect(),
            })
        });
        let moments: Vec<Moment> = moments.collect();
        ensure!(!moments.is_empty(), "The boss has no poses for it");
        let places = moments.iter().flat_map(|moment| {
            let player = moment.player.iter().map(|(ends, _)| ends[0]);
            player.chain([moment.root.w_axis.truncate()])
        });
        let away = places.map(|place| place.x.abs().max(place.z.abs()));
        Ok(Self {
            reach: away.fold(0., f32::max),
            legs,
            camera: framing(&moments, motion, recap, camera),
            trail: swept(&frames, &home),
            rest: motion.rest,
            moments,
            versions,
        })
    }

    /// The last frame that there was at some time.
    fn moment(&self, at: Ticks) -> &Moment {
        let later = self.moments.partition_point(|moment| moment.at <= at);
        &self.moments[later.saturating_sub(1)]
    }

    /// Puts everything but the boss on the overlay. Returns how the boss stands.
    pub fn show(&self, at: Ticks, recap: &Recap, colors: &Colors, overlay: &mut Overlay) -> Pose {
        let moment = self.moment(at);
        // A hit is noted a bit before the frame in which it shows.
        let is_hurt =
            (recap.hits.iter()).any(|hit| *hit <= moment.at && seconds(*hit, moment.at) < HURTS);
        let player = Figure {
            color: if is_hurt { colors.hurt } else { colors.player },
            is_solid: true,
            parts: moment.player.clone(),
        };
        let weapons = Figure {
            color: colors.hits,
            is_solid: false,
            parts: moment.weapons.clone(),
        };
        overlay.floor = overlay.floor.max(self.reach + AROUND);
        overlay.figures = vec![player, weapons];
        overlay.blasts.clone_from(&moment.shots);
        let trail = self.trail.iter().filter_map(|(swept, corners)| {
            let age = seconds(*swept, moment.at);
            let is_there = (0. ..FADES).contains(&age);
            is_there.then_some((*corners, STRENGTH * (1. - age / FADES)))
        });
        overlay.trail = Trail {
            color: colors.hits,
            parts: trail.collect(),
        };
        Pose {
            bones: Bones::Placed(moment.bones.clone()),
            root: moment.root,
            rest: self.rest,
        }
    }
}

/// `camera` moved so that both are in view from when the attack or the first of several begins
/// until the last time that it, or the last of them, can hit.
fn framing(moments: &[Moment], motion: &Motion, recap: &Recap, camera: Camera) -> Camera {
    let attack = recap.attacks.iter().rfind(|section| section.is_it);
    let blows = attack.and_then(|one| one.blows.iter().map(|blow| blow.1).max());
    let until = blows.or(attack.map(|one| one.until));
    let until = until.unwrap_or(recap.begun).max(recap.begun + STEP);
    let model = &motion.model;
    let parts = model.parts(&motion.data);
    let nth = film::every(model);
    let mut next = recap.begun;
    let mut points: Vec<Vec3> = Vec::new();
    for moment in moments {
        if moment.at < next || moment.at > until {
            continue;
        }
        next = moment.at + STEP;
        let focus = model.rig.focus(&moment.bones, moment.root);
        let still = followed(&camera, focus - motion.rest);
        let body = model.rig.posed(parts, &moment.bones, moment.root, nth);
        let player = moment.player.iter().flat_map(|(ends, _)| *ends);
        points.extend(body.into_iter().chain(player).map(|point| point - still));
    }
    film::framing(camera, points)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veyveytool_simulation::swings::Figure as Body;

    #[test]
    fn a_blade_leaves_a_trail_while_it_hits_and_right_before() {
        let blade = |x: f32, long: f32| Capsule {
            ends: [Vec3::X * x, Vec3::new(x, long, 0.)],
            radius: 0.1,
        };
        let frame = |at, animation, wait, x| Posed {
            at,
            boss: Body {
                animation,
                ..Body::default()
            },
            place: Mat4::IDENTITY,
            turns: Vec::new(),
            weapons: vec![
                Weapon {
                    strike: 0,
                    wait,
                    shape: vec![blade(x, 2.)],
                },
                // It has no blade.
                Weapon {
                    strike: 1,
                    wait,
                    shape: vec![blade(x, 0.)],
                },
            ],
            player: [blade(0., 0.); 18],
            feet: Vec3::ZERO,
            others: Vec::new(),
        };
        let frames = [
            frame(1, 3000, 0.5, 1.),
            frame(2, 3000, 0.4, 2.),
            frame(3, 3000, 0.05, 3.),
            frame(4, 3000, 0., 4.),
            // Another attack, whose weapon is somewhere else.
            frame(5, 3001, 0., 9.),
        ];
        let trail = swept(&frames, &Mat4::from_translation(Vec3::X * 10.));
        // From where to where it goes after each frame.
        let ways = trail.chunk_by(|(one, _), (other, _)| one == other);
        let ways = ways.map(|parts| {
            let (first, last) = (parts[0], parts[parts.len() - 1]);
            assert!(parts.windows(2).all(|two| two[0].1[3] == two[1].1[0]));
            (first.0, first.1[0].x, last.1[3].x)
        });
        assert_eq!(ways.collect::<Vec<_>>(), [(3, 12., 13.), (4, 13., 14.)]);
    }
}
