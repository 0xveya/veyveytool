//! Pictures that tell the attacks of an enemy apart: how it winds up for one, and the path
//! of what hits.
use std::collections::HashMap;

use veyveytool_inspector::model::{
    Animation, Camera, Mat4, Model, Target, Vec2, Vec3, root_motion,
};
use veyveytool_inspector::{Catalog, EnemyData, Event, FirstHit};

use crate::{BACKGROUND, share_of_body};

/// What hits, in RGB.
const HOT: [u8; 3] = [255, 150, 60];

/// Gives what hits another color in a picture where all else is grey.
pub fn recolor(bgra: &mut [u8], color: [u8; 3]) {
    if color == HOT {
        return;
    }
    let [red, _, blue] = HOT.map(f32::from);
    let changes: [f32; 3] =
        std::array::from_fn(|place| f32::from(color[place]) - f32::from(HOT[place]));
    for pixel in bgra.as_chunks_mut::<4>().0 {
        // Only that has more red than blue.
        let heat = (f32::from(pixel[2]) - f32::from(pixel[0])) / (red - blue);
        if heat > 0. {
            for (value, change) in pixel[..3].iter_mut().rev().zip(changes) {
                *value = (f32::from(*value) + change * heat).round() as u8;
            }
        }
    }
}
/// How bright the body is on average, at least. It has no colors, so that they stay for
/// what hits.
const BRIGHT: f32 = 100.;
/// The longest part of a hit that is drawn, in seconds. A spin or a flame can go on for much
/// longer, and would cover all of the picture.
const LONGEST: f32 = 0.6;
/// How long before it can hit the path begins.
const LEAD: f32 = 0.12;
/// How long after it was thrown something can take to show up.
const DELAY: f32 = 2.;
/// Steps in a second of the path of a swing, and of something that flies.
const FINE: f32 = 120.;
const COARSE: f32 = 30.;
/// Poses in a second that are compared to find a wind-up.
const POSES: f32 = 20.;

/// What there is to know about the attacks of one enemy.
pub struct Attacks {
    hits: HashMap<u64, FirstHit>,
    variation: Option<i32>,
    /// When each wind-up looks the least like the others. Empty until one is wanted.
    wind_ups: HashMap<u64, f32>,
}

impl Attacks {
    pub fn new(catalog: &Catalog, data: &EnemyData) -> Self {
        Self {
            hits: catalog.first_hits(data).unwrap_or_default(),
            variation: data.enemy.behavior_variation,
            wind_ups: HashMap::new(),
        }
    }

    pub fn hit(&self, animation: u64) -> Option<&FirstHit> {
        self.hits.get(&animation)
    }

    /// The moment before an attack hits at which it looks the least like the others.
    pub fn wind_up(&mut self, model: &Model, data: &EnemyData, animation: u64) -> Option<f32> {
        if self.wind_ups.is_empty() {
            self.wind_ups = wind_ups(model, data, &self.hits);
        }
        self.wind_ups.get(&animation).copied()
    }

    /// The path of what hits in an attack.
    pub fn path(&self, model: &Model, motion: &Animation, animation: u64) -> Option<Path> {
        let hit = self.hits.get(&animation)?;
        Some(Path::new(model, motion, hit, self.variation))
    }

    /// What hits in an attack, at a moment before or while it does.
    pub fn weapon(
        &self,
        model: &Model,
        motion: &Animation,
        animation: u64,
        time: f32,
    ) -> Vec<[Vec3; 2]> {
        let Some(hit) = self.hits.get(&animation) else {
            return Vec::new();
        };
        let shapes = shapes(model, motion, &hit.events, hit.from, self.variation);
        weapon(model, motion, &shapes, time)
    }
}

/// The dummy polys between which something hits, and how far around them.
type Shape = (i16, i16, f32);

/// The shapes of the `hits` that begin at a moment.
fn shapes(
    model: &Model,
    motion: &Animation,
    hits: &[Event],
    from: f32,
    variation: Option<i32>,
) -> Vec<Shape> {
    let (moment, target) = (from + 0.01, Target::USUAL);
    let active = model.active_at(hits, Some(motion), moment, variation, target, None);
    let shapes = active.hitboxes.iter();
    shapes.map(|one| (one.dmy1, one.dmy2, one.radius)).collect()
}

/// What a weapon went over between two moments of an animation.
#[derive(Clone, Copy, Debug)]
pub struct Sweep {
    /// The later one, in seconds.
    pub at: f32,
    /// Around the surface, from where the enemy began.
    pub corners: [Vec3; 4],
}

/// Everything that the weapons of an enemy go over while these events of an animation hit,
/// and right before.
pub fn sweeps(
    model: &Model,
    motion: &Animation,
    hits: &[Event],
    variation: Option<i32>,
) -> Vec<Sweep> {
    let mut sweeps = Vec::new();
    for hit in hits {
        let shapes = shapes(
            model,
            motion,
            std::slice::from_ref(hit),
            hit.start,
            variation,
        );
        // Some events have no end, but the animation has.
        let end = hit.end.min(motion.duration).max(hit.start);
        let mut before: Vec<[Vec3; 2]> = Vec::new();
        for (at, now) in weapons(model, motion, &shapes, (hit.start - LEAD).max(0.)..end) {
            let pairs = before.iter().zip(&now).filter(|(_, now)| !is_ball(**now));
            sweeps.extend(pairs.map(|(before, now)| Sweep {
                at,
                corners: swept(*before, *now),
            }));
            before = now;
        }
    }
    sweeps
}

/// Something that hits, from one end to the other at a moment.
#[derive(Clone, Copy, Debug)]
pub struct Blade {
    /// In seconds.
    pub at: f32,
    /// From where the enemy began.
    pub ends: [Vec3; 2],
    /// How far around them it hits.
    pub radius: f32,
}

/// In how many steps something that hits this far around it can go from one place to another
/// without gaps between them.
pub fn steps(from: &[Vec3; 2], to: &[Vec3; 2], radius: f32) -> usize {
    const MOST: f32 = 64.;
    let far = from[0].distance(to[0]).max(from[1].distance(to[1]));
    (far / (radius * 0.4).max(0.01)).ceil().clamp(1., MOST) as usize
}

/// Where the weapons of an enemy are while these events of an animation hit, so close together
/// that there are no gaps between them.
pub fn blades(
    model: &Model,
    motion: &Animation,
    hits: &[Event],
    variation: Option<i32>,
) -> Vec<Blade> {
    let mut blades = Vec::new();
    for hit in hits {
        let one = std::slice::from_ref(hit);
        // Some events have no end, but the animation has.
        let end = hit.end.min(motion.duration).max(hit.start);
        for shape in shapes(model, motion, one, hit.start, variation) {
            let shape = [shape];
            let [(.., radius)] = shape;
            let mut before: Option<(f32, Vec<[Vec3; 2]>)> = None;
            for (at, now) in weapons(model, motion, &shape, hit.start..end) {
                let (last, earlier) = before.unwrap_or_else(|| (at, now.clone()));
                for (from, to) in earlier.iter().zip(&now) {
                    let steps = steps(from, to, radius);
                    blades.extend((1..=steps).map(|step| {
                        let part = step as f32 / steps as f32;
                        Blade {
                            at: last + (at - last) * part,
                            ends: [0, 1].map(|end| from[end].lerp(to[end], part)),
                            radius,
                        }
                    }));
                }
                before = Some((at, now));
            }
        }
    }
    blades
}

/// Where these are at every moment of a stretch.
fn weapons<'a>(
    model: &'a Model,
    motion: &'a Animation,
    shapes: &'a [Shape],
    during: std::ops::Range<f32>,
) -> impl Iterator<Item = (f32, Vec<[Vec3; 2]>)> + 'a {
    let long = during.end - during.start;
    let steps = match shapes {
        [] => 0,
        _ => (long * FINE).max(1.) as usize,
    };
    (0..=steps).map(move |step| {
        let time = during.start + long * step as f32 / steps.max(1) as f32;
        (time, weapon(model, motion, shapes, time))
    })
}

/// The corners of what a blade goes over from one place to another.
fn swept([from, to]: [Vec3; 2], [next_from, next_to]: [Vec3; 2]) -> [Vec3; 4] {
    [from, to, next_to, next_from]
}

/// Where these are at a moment, each from one end to the other.
fn weapon(model: &Model, motion: &Animation, shapes: &[Shape], time: f32) -> Vec<[Vec3; 2]> {
    let bones = model.rig.bones_at(Some(motion), time);
    let root = root_motion(Some(motion), time);
    let places = |dummy: i16| match dummy {
        0.. => model.rig.dummies(&bones, dummy % 1000),
        _ => Vec::new(),
    };
    let ends = |&(from, to, _): &Shape| {
        let (from, to) = (places(from), places(to));
        // An enemy with many heads or arms can have a dummy poly many times.
        let ends = from.into_iter().take(4).enumerate();
        ends.map(|(nth, end)| {
            let other = to.get(nth).or(to.first()).copied().unwrap_or(end);
            [end, other].map(|end| root.transform_point3(end))
        })
        .collect::<Vec<_>>()
    };
    shapes.iter().flat_map(ends).collect()
}

/// Whether what hits is a ball and not a blade.
fn is_ball([from, to]: [Vec3; 2]) -> bool {
    from.distance(to) < 0.1
}

/// Where something hits, from the beginning (0) until the end (1) of its path.
#[derive(Default)]
pub struct Path {
    /// What a blade went over between two moments.
    swept: Vec<([Vec3; 4], f32)>,
    /// The middle of a ball, with its radius.
    balls: Vec<(Vec3, f32, f32)>,
    /// What was thrown, where it is in this picture.
    thrown: Vec<(Vec3, f32)>,
    /// The pose in the picture that shows it, in seconds.
    pub time: f32,
}

impl Path {
    fn new(model: &Model, motion: &Animation, hit: &FirstHit, variation: Option<i32>) -> Self {
        let mut path = Self::default();
        let end = hit.until.min(hit.from + LONGEST);
        path.time = (hit.from + end) / 2.;
        path.add_swing(
            model,
            motion,
            hit,
            (hit.from - LEAD).max(0.)..end,
            variation,
        );
        if !hit.is_melee {
            path.add_shots(model, motion, hit, variation);
        }
        path
    }

    fn add_swing(
        &mut self,
        model: &Model,
        motion: &Animation,
        hit: &FirstHit,
        during: std::ops::Range<f32>,
        variation: Option<i32>,
    ) {
        let shapes = shapes(model, motion, &hit.events, hit.from, variation);
        let radius = shapes.iter().map(|shape| shape.2).fold(0., f32::max);
        let (from, long) = (during.start, (during.end - during.start).max(1. / FINE));
        let mut before: Vec<[Vec3; 2]> = Vec::new();
        for (time, now) in weapons(model, motion, &shapes, during) {
            let part = (time - from) / long;
            let balls = now.iter().filter(|ends| is_ball(**ends));
            self.balls
                .extend(balls.map(|[middle, _]| (*middle, radius.min(LONGEST), part)));
            let pairs = before.iter().zip(&now);
            self.swept
                .extend(pairs.map(|(before, now)| (swept(*before, *now), part)));
            before = now;
        }
    }

    /// What was thrown, from when it shows up.
    fn add_shots(
        &mut self,
        model: &Model,
        motion: &Animation,
        hit: &FirstHit,
        variation: Option<i32>,
    ) {
        // What is out at a moment, from where the enemy began.
        let out = |time: f32| {
            let events = &hit.events;
            let target = Target::USUAL;
            let active = model.active_at(events, Some(motion), time, variation, target, None);
            let root = root_motion(Some(motion), time);
            let blasts = active.blasts.into_iter();
            blasts.map(move |blast| (root.transform_point3(blast.center), blast.radius))
        };
        let mut seen: Vec<(f32, Vec3, f32)> = Vec::new();
        for step in 0..=((DELAY + LONGEST) * COARSE) as usize {
            let time = hit.from + step as f32 / COARSE;
            if seen.first().is_some_and(|first| time > first.0 + LONGEST) {
                break;
            }
            seen.extend(out(time).map(|(middle, radius)| (time, middle, radius)));
        }
        let (Some(first), Some(last)) = (seen.first(), seen.last()) else {
            return;
        };
        // It is on its way in the picture.
        self.time = seen[seen.len() / 2].0;
        let (from, long) = (first.0, (last.0 - first.0).max(1. / COARSE));
        let now = seen.iter().filter(|one| one.0 == self.time);
        self.thrown = now.map(|one| (one.1, one.2)).collect();
        let balls = seen.iter();
        self.balls
            .extend(balls.map(|&(time, middle, radius)| (middle, radius, (time - from) / long)));
    }

    pub fn points(&self) -> impl Iterator<Item = Vec3> {
        let swept = self.swept.iter().flat_map(|(corners, _)| *corners);
        let balls = self.balls.iter().flat_map(|(middle, radius, _)| {
            [Vec3::X, Vec3::Y, Vec3::Z]
                .into_iter()
                .flat_map(|way| [*middle + way * *radius, *middle - way * *radius])
        });
        swept.chain(balls)
    }
}

/// The moment of each wind-up at which it looks the least like all others.
fn wind_ups(model: &Model, data: &EnemyData, hits: &HashMap<u64, FirstHit>) -> HashMap<u64, f32> {
    let mut attacks: Vec<(u64, u64, Vec<Pose>)> = Vec::new();
    for (&animation, hit) in hits {
        let motion = data.motion(animation);
        let Ok(Some(played)) = model.animation(motion) else {
            continue;
        };
        let poses = (0..=(hit.from * POSES) as usize).map(|step| {
            let time = step as f32 / POSES;
            let bones = model.rig.bones_at(Some(&played), time);
            let places = bones.iter().map(|bone| bone.w_axis.truncate()).collect();
            Pose { time, places }
        });
        attacks.push((animation, motion, poses.collect()));
    }
    let wind_up = |(animation, motion, poses): &(u64, u64, Vec<Pose>)| {
        // An attack has its own numbers in other phases, often with the same motion.
        let others = attacks.iter().filter(|(other, played, _)| {
            other % PHASE != animation % PHASE && played % PHASE != motion % PHASE
        });
        let others: Vec<&[Pose]> = others.map(|(.., poses)| &poses[..]).collect();
        (*animation, rarest(poses, &others, hits[animation].from))
    };
    attacks.iter().map(wind_up).collect()
}

/// The numbers of the animations of each phase begin at a multiple of this.
const PHASE: u64 = 1_000_000;

/// Where the bones of an enemy are, as if it stayed on the spot.
struct Pose {
    time: f32,
    places: Vec<Vec3>,
}

impl Pose {
    fn difference(&self, other: &Self) -> f32 {
        let pairs = self.places.iter().zip(&other.places);
        pairs.map(|(one, other)| one.distance_squared(*other)).sum()
    }
}

/// The moment before `hits` at which the pose is the farthest from all that others have.
fn rarest(poses: &[Pose], others: &[&[Pose]], hits: f32) -> f32 {
    // An attack often begins with the end of the one before it, and just before it hits it
    // already looks like the hit.
    let from = if hits > 0.3 { hits * 0.4 } else { 0. };
    let until = (hits - 0.1).max(from);
    let mut best = (from, -1.);
    for pose in poses {
        if pose.time < from || pose.time > until {
            continue;
        }
        let mut nearest = f32::MAX;
        for other in others.iter().copied().flatten() {
            nearest = nearest.min(pose.difference(other));
            if nearest <= best.1 {
                break;
            }
        }
        if nearest > best.1 {
            best = (pose.time, nearest);
        }
    }
    best.0
}

/// Where a place is in the picture of a camera, from -1 to 1 to the right and up. `None`
/// behind the camera.
pub fn seen(view: &Mat4, at: Vec3) -> Option<Vec2> {
    let at = *view * at.extend(1.);
    (at.w > 0.01).then(|| Vec2::new(at.x, at.y) / at.w)
}

/// A picture that is being drawn on, with the camera that took it.
pub struct Canvas {
    width: usize,
    height: usize,
    view: Mat4,
    /// Pixels in a metre where the camera looks.
    scale: f32,
    /// How much each pixel is what hits.
    heat: Vec<f32>,
}

impl Canvas {
    pub fn new(camera: &Camera, width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            view: camera.view_proj(width as f32 / height as f32),
            scale: height as f32 / 2. / (camera.distance * (camera.fov / 2.).tan()),
            heat: vec![0.; width * height],
        }
    }

    /// The pixel that a place is at.
    fn on(&self, at: Vec3) -> Option<Vec2> {
        let at = seen(&self.view, at)?;
        let share = Vec2::new(at.x + 1., 1. - at.y) / 2.;
        Some(share * Vec2::new(self.width as f32, self.height as f32))
    }

    /// Heats every pixel of a box that is `inside`.
    fn fill(&mut self, low: Vec2, high: Vec2, heat: f32, inside: impl Fn(Vec2) -> bool) {
        let end = Vec2::new(self.width as f32, self.height as f32);
        let (low, high) = (low.clamp(Vec2::ZERO, end), high.clamp(Vec2::ZERO, end));
        for y in low.y as usize..high.y.ceil() as usize {
            for x in low.x as usize..high.x.ceil() as usize {
                if inside(Vec2::new(x as f32 + 0.5, y as f32 + 0.5)) {
                    let pixel = &mut self.heat[y * self.width + x];
                    *pixel = pixel.max(heat);
                }
            }
        }
    }

    fn triangle(&mut self, corners: [Vec2; 3], heat: f32) {
        let [a, b, c] = corners;
        let area = (b - a).perp_dot(c - a);
        if area.abs() < 0.01 {
            return;
        }
        // A bit larger, so that no gap shows between two of them.
        const EDGE: f32 = -0.001;
        self.fill(a.min(b).min(c), a.max(b).max(c), heat, |at| {
            let one = (b - a).perp_dot(at - a) / area;
            let other = (at - a).perp_dot(c - a) / area;
            one >= EDGE && other >= EDGE && one + other <= 1. - EDGE
        });
    }

    /// The path of what hits, brighter where it was last.
    pub fn draw_path(&mut self, path: &Path) {
        let heat = |part: f32| 0.06 + 0.5 * part * part;
        for (corners, part) in &path.swept {
            let [Some(a), Some(b), Some(c), Some(d)] = corners.map(|corner| self.on(corner)) else {
                continue;
            };
            self.triangle([a, b, c], heat(*part));
            self.triangle([a, c, d], heat(*part));
        }
        for (middle, radius, part) in &path.balls {
            let Some(middle) = self.on(*middle) else {
                continue;
            };
            let radius = radius * self.scale;
            self.fill(middle - radius, middle + radius, heat(*part), |at| {
                at.distance(middle) < radius
            });
        }
        for (middle, radius) in &path.thrown {
            let Some(middle) = self.on(*middle) else {
                continue;
            };
            // Wide enough to be seen in a small picture.
            let radius = (radius * self.scale).max(self.height as f32 * 0.0125);
            // A blast around the body lets it through.
            let heat = if radius > self.height as f32 * 0.1 {
                0.5
            } else {
                0.9
            };
            self.fill(middle - radius, middle + radius, heat, |at| {
                at.distance(middle) < radius
            });
        }
    }

    /// What hits, where it is in this pose.
    pub fn draw_weapon(&mut self, weapon: &[[Vec3; 2]]) {
        for &ends in weapon {
            // Wide enough to be seen in a small picture.
            let wide = self.height as f32 * if is_ball(ends) { 0.02 } else { 0.0125 };
            let [Some(from), Some(to)] = ends.map(|end| self.on(end)) else {
                continue;
            };
            let along = to - from;
            let length = along.length_squared().max(1.);
            self.fill(from.min(to) - wide, from.max(to) + wide, 1., |at| {
                let part = ((at - from).dot(along) / length).clamp(0., 1.);
                at.distance(from + along * part) < wide
            });
        }
    }

    /// Takes the colors out of a picture of this size, and puts what hits on it.
    pub fn finish(&self, bgra: &mut [u8]) {
        let pixels = bgra.as_chunks_mut::<4>().0;
        let light = |[b, g, r, _]: [u8; 4]| {
            let [b, g, r] = [b, g, r].map(f32::from);
            r * 0.3 + g * 0.6 + b * 0.1
        };
        let (mut all, mut body) = (0., 0.);
        for pixel in pixels.iter() {
            let share = share_of_body(pixel);
            all += light(*pixel) * share;
            body += share;
        }
        let gain = (BRIGHT * body / f32::max(all, 1.)).clamp(1., 3.);
        for (pixel, heat) in pixels.iter_mut().zip(&self.heat) {
            let share = share_of_body(pixel);
            let grey = 255. * (1. - (1. - light(*pixel) / 255.).powf(gain));
            for (place, value) in pixel[..3].iter_mut().rev().enumerate() {
                let empty = f32::from(BACKGROUND[place]);
                let without = empty + (grey - empty) * share;
                let hot = f32::from(HOT[place]);
                *value = (without + (hot - without) * heat).round() as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(time: f32, at: f32) -> Pose {
        Pose {
            time,
            places: vec![Vec3::ZERO, Vec3::X * at],
        }
    }

    #[test]
    fn a_wind_up_is_the_pose_that_others_do_not_have() {
        // It raises an arm at 0.5 s like another attack, and reaches out at 0.7 s.
        let poses = [(0., 9.), (0.5, 2.), (0.7, 1.5), (0.8, 1.2), (0.95, 20.)];
        let poses = poses.map(|(time, at)| pose(time, at));
        let other = [pose(0., 0.), pose(0.1, 2.), pose(0.2, 1.)];
        // The attack before it is still going on at 0 s, and at 0.95 s it nearly hits.
        assert_eq!(rarest(&poses, &[&other], 1.), 0.7);
        // Something that hits at once has no wind-up.
        assert_eq!(rarest(&poses[..1], &[&other], 0.), 0.);
    }

    /// Ten metres before the camera, which looks along the ground.
    fn canvas() -> Canvas {
        let camera = Camera {
            yaw: 0.,
            pitch: 0.,
            distance: 10.,
            target: Vec3::ZERO,
            ..Camera::fit((Vec3::ZERO, Vec3::ONE))
        };
        Canvas::new(&camera, 90, 60)
    }

    #[test]
    fn what_hits_is_drawn_where_it_is_and_the_rest_loses_its_colors() {
        let [r, g, b] = BACKGROUND;
        // A red body on the left half.
        let mut picture: Vec<u8> = (0..90 * 60)
            .flat_map(|place| match place % 90 {
                0..45 => [20, 20, 200, 255],
                _ => [b, g, r, 255],
            })
            .collect();
        let path = Path {
            // Up from the middle.
            swept: vec![(
                [[-1., 0.], [1., 0.], [1., 9.], [-1., 9.]].map(|[x, y]| Vec3::new(x, y, 0.)),
                1.,
            )],
            ..Path::default()
        };
        let mut canvas = canvas();
        canvas.draw_path(&path);
        // One end of it is behind the camera.
        canvas.draw_weapon(&[[Vec3::Z * 50., Vec3::Z * -50.]]);
        canvas.finish(&mut picture);
        let pixel = |x: usize, y: usize| <[u8; 4]>::try_from(&picture[(y * 90 + x) * 4..][..4]);
        let [blue, green, red, _] = pixel(5, 50).unwrap();
        assert!(blue == green && green == red && red > 60, "a grey body");
        assert_eq!(pixel(80, 50).unwrap(), [b, g, r, 255]);
        let [blue, _, red, _] = pixel(46, 10).unwrap();
        assert!(red > 100 && blue < 60, "swept above the middle");
        assert_eq!(pixel(80, 10).unwrap(), [b, g, r, 255]);
    }

    #[test]
    fn what_hits_can_have_another_color() {
        let [r, g, b] = BACKGROUND;
        let mut picture = [[60, 150, 255, 255], [80, 80, 80, 255], [b, g, r, 255]].concat();
        // Half of it over grey.
        picture.extend([70, 115, 168, 255]);
        let before = picture.clone();
        recolor(&mut picture, HOT);
        assert_eq!(picture, before);
        recolor(&mut picture, [0, 100, 200]);
        assert_eq!(picture[..4], [200, 100, 0, 255]);
        assert_eq!(picture[4..12], before[4..12]);
        assert_eq!(picture[12..], [140, 90, 40, 255]);
    }
}
