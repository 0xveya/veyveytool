use super::*;
use veyveytool_params::Flight;

pub(super) const AMBER: [u8; 3] = [255, 176, 32];
/// Bullets take the color of what they deal, like their effects.
fn element_color(element: Option<veyveytool_params::Element>) -> [u8; 3] {
    use veyveytool_params::Element;
    match element {
        Some(Element::Holy) => [255, 200, 80],
        Some(Element::Fire) => [255, 104, 36],
        Some(Element::Magic) => [96, 156, 255],
        Some(Element::Lightning) => [255, 244, 150],
        Some(Element::Physical) => [222, 226, 234],
        None => AMBER,
    }
}

/// Short explosions stay on screen this long, fading, so they can be seen.
const LINGER: f32 = 0.3;

pub(super) fn bullet_labels(tree: &[veyveytool_params::BulletNode]) -> Vec<String> {
    /// Some leave dozens behind one after the other.
    const SHOWN: usize = 8;
    let more = tree.len().saturating_sub(SHOWN);
    let more = (more > 0).then(|| format!("  and {more} more"));
    tree.iter()
        .take(SHOWN)
        .map(|node| {
            let how = match node.via {
                None => "bullet",
                Some(veyveytool_params::BulletChild::OnHit) => "  then on impact",
                Some(veyveytool_params::BulletChild::Along) => "  along its path",
            };
            let radius = node_radius(node);
            format!(
                "{how} {}{}{}",
                node.bullet,
                node.atk.map(|a| format!(" → {a}")).unwrap_or_default(),
                if radius > 0.0 {
                    format!(" (r {radius:.1})")
                } else {
                    String::new()
                }
            )
        })
        .chain(more)
        .collect()
}

/// The bullet's own volume decides its reach; the attack row's spheres are
/// often placeholders.
fn node_radius(node: &veyveytool_params::BulletNode) -> f32 {
    node.radius
        .max(node.radius_max)
        .max(node.hits.iter().map(|h| h.radius).fold(0.0f32, f32::max))
}

/// What it hits with on the body of who shoots it. When it has a size of its own, it hits
/// where it is instead, and those spheres mean nothing.
pub(super) fn on_body(node: &veyveytool_params::BulletNode) -> impl Iterator<Item = &Hit> {
    let is_there = node.can_hurt && node.radius.max(node.radius_max) <= 0.0;
    let hits = node.hits.iter().filter(move |_| is_there);
    hits.filter(|hit| hit.dmy1 > 0)
}

/// Whether it only places other bullets. Those have no attack, or one that does nothing.
fn is_harmless(node: &veyveytool_params::BulletNode) -> bool {
    !node.can_hurt || node.hits.is_empty() && node_radius(node) <= 0.15
}

/// How large a bullet is some seconds after it was created.
fn grown(node: &veyveytool_params::BulletNode, age: f32) -> f32 {
    let spread = node.flight.spread_time;
    if spread > 0.0 && node.radius_max > node.radius {
        node.radius + (node.radius_max - node.radius) * (age / spread).min(1.0)
    } else {
        node_radius(node)
    }
}

/// Whether it ever leaves the place where it was created.
fn is_moving(flight: &Flight) -> bool {
    let pushes = flight.accel.into_iter().chain(flight.gravity);
    let is_pushed = flight.speed > 0.0 || pushes.into_iter().any(|by| by > 0.0);
    flight.speed_min > 0.0 || flight.speed_max > 0.0 && is_pushed
}

/// Where a bullet of this size that is fired from `from` toward `dir` with a speed is at each
/// time of its flight, with the ground at y = 0. The last time is when it ends, at the latest
/// after `life` seconds.
fn way(
    flight: &Flight,
    radius: f32,
    from: Vec3,
    (dir, speed): (Vec3, f32),
    life: f32,
) -> Vec<(f32, Vec3)> {
    const DT: f32 = 1.0 / 120.0;
    /// What is on the ground from the start is there for one frame of the game.
    const FRAME: f32 = 1.0 / 30.0;
    let mut path = vec![(0.0, from)];
    if !is_moving(flight) {
        let lands = !flight.is_ghost && from.y <= radius;
        path.push((if lands { life.min(FRAME) } else { life }, from));
        return path;
    }
    let capped = |speed: f32| speed.min(flight.speed_max).max(flight.speed_min);
    let (mut at, mut travelled) = (from, 0.0);
    let (mut heading, mut speed) = (dir, capped(speed));
    let steps = (life / DT).ceil() as usize;
    for step in 1..=steps {
        let t = step as f32 * DT;
        let phase = usize::from(travelled >= flight.range);
        if t > flight.accel_after {
            speed = capped(speed + flight.accel[phase] * DT);
        }
        let pulled = heading * speed + Vec3::NEG_Y * flight.gravity[phase] * DT;
        speed = capped(pulled.length());
        heading = pulled.normalize_or(heading);
        let next = at + heading * speed * DT;
        travelled += speed * DT;
        if !flight.is_ghost && next.y <= 0.0 && heading.y < 0.0 {
            path.push((t, Vec3::new(next.x, 0.0, next.z)));
            return path;
        }
        at = next;
        path.push((t, at));
    }
    path
}

/// What a bullet looks like without the game's effects.
#[derive(Clone, Debug)]
pub struct Volume {
    node: veyveytool_params::BulletNode,
    pub color: [u8; 3],
}

impl Volume {
    /// Its radius some seconds after it was created.
    pub fn radius(&self, age: f32) -> f32 {
        grown(&self.node, age)
    }

    /// How much of an explosion still shows some seconds after it was gone (0–1).
    pub fn left(gone: f32) -> f32 {
        (1.0 - gone / LINGER).max(0.0)
    }
}

impl Model {
    /// `None` for a bullet that can't hurt anyone.
    pub fn volume(&self, bullet: i32) -> Option<Volume> {
        let (params, _) = self.params.as_ref()?;
        let node = params.bullet_tree(bullet).into_iter().next()?;
        (!is_harmless(&node)).then(|| Volume {
            color: element_color(node.element),
            node,
        })
    }
}

/// The bullets in flight at a moment.
#[derive(Default)]
pub(super) struct Volley {
    pub(super) shots: Vec<Shot>,
    /// Steps and bullets simulated for them, also those that carry no attack.
    work: usize,
}

impl Volley {
    const MAX_SHOTS: usize = 400;
    /// A few milliseconds. The busiest attacks need a hundredth of that.
    const MAX_WORK: usize = 500_000;

    pub(super) fn full(&self) -> bool {
        self.shots.len() > Self::MAX_SHOTS || self.work > Self::MAX_WORK
    }
}

/// How high above the ground bullets are aimed at someone, in meters. In recorded fights they
/// are off by the least with this.
const CHEST: f32 = 1.0;

/// Who fires a bullet at whom.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    /// Where the shooter looks.
    pub(super) facing: Vec3,
    /// Where the target stands.
    pub(super) target: Vec3,
}

/// How a bullet comes to be.
#[derive(Clone, Copy)]
pub(super) struct Launch {
    from: Vec3,
    /// From someone who looks along -z to its direction.
    turn: Quat,
    /// `None` for its own.
    speed: Option<f32>,
}

impl Launch {
    pub(super) fn new(from: Vec3, dir: Vec3) -> Self {
        Self {
            from,
            turn: turned(dir),
            speed: None,
        }
    }

    /// How a bullet of this kind is turned before its own angles are added.
    fn aimed(&self, flight: &Flight, aim: Aim) -> Quat {
        let mut dir = self.turn * Vec3::NEG_Z;
        if flight.is_level {
            dir = Vec3::new(dir.x, 0.0, dir.z);
            // Falling or rising bullets have no such direction.
            dir = if dir.length() > 0.02 {
                dir.normalize()
            } else {
                aim.facing
            };
        }
        if flight.aim_limit > 0.0 {
            let target = aim.target + Vec3::Y * (CHEST + flight.aim_above);
            let to = (target - self.from).normalize_or(dir);
            let limit = flight.aim_limit.to_radians();
            dir = if dir.angle_between(to) > limit {
                let around = dir.cross(to).normalize_or(Vec3::Y);
                Quat::from_axis_angle(around, limit) * dir
            } else {
                to
            };
        }
        if flight.is_level || flight.aim_limit > 0.0 {
            turned(dir)
        } else {
            self.turn
        }
    }
}

/// Turns someone who looks along -z to a direction, without leaning them to a side.
fn turned(dir: Vec3) -> Quat {
    let yaw = (-dir.x).atan2(-dir.z);
    let pitch = dir.y.atan2(dir.x.hypot(dir.z));
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch)
}

/// Where between the outermost directions a shot of a volley goes, to the right and up, from
/// -0.5 to 0.5. The game leaves it to chance. Here they are spread evenly, the first one in the
/// middle, and always the same.
fn scattered(shot: u16) -> [f32; 2] {
    // The two numbers fill a square the most evenly.
    [0.754_877_7, 0.569_840_3].map(|step: f32| (0.5 + f32::from(shot) * step).fract() - 0.5)
}

/// Simulates bullet `index` of `tree` some seconds after its `launch`, with all bullets that it
/// leaves behind. The ground is at y = 0.
pub(super) fn fly(
    tree: &[veyveytool_params::BulletNode],
    index: usize,
    launch: Launch,
    aim: Aim,
    age: f32,
    out: &mut Volley,
) {
    use veyveytool_params::BulletChild;
    let node = &tree[index];
    let f = node.flight;
    // A child that doesn't fly counts too: a tiny interval asks for many.
    out.work += 1;
    if age < 0.0 || out.full() {
        return;
    }
    let harmless = is_harmless(node);
    let children: Vec<(BulletChild, usize)> = tree
        .iter()
        .enumerate()
        .filter(|(_, child)| child.parent == Some(index))
        .filter_map(|(i, child)| Some((child.via?, i)))
        .collect();
    let life = if f.life > 0.0 { f.life.min(20.0) } else { 1.0 };
    let aimed = launch.aimed(&f, aim);
    for shot in 0..f.count {
        if out.full() {
            return;
        }
        let nth = f32::from(shot);
        let [side, up] = scattered(shot);
        let right = f.angle + f.angle_step * nth + f.scatter[0] * side;
        let up = f.pitch + f.pitch_step * nth + f.scatter[1] * up;
        let turn = aimed
            * Quat::from_rotation_y(right.to_radians())
            * Quat::from_rotation_x(up.to_radians());
        let dir = turn * Vec3::NEG_Z;
        let start = (dir, launch.speed.unwrap_or(f.speed));
        let path = way(&f, node.radius, launch.from, start, life);
        let ended = path[path.len() - 1].0;
        out.work += path.len();
        let last = |when: f32| {
            let passed = path.partition_point(|(t, _)| *t <= when);
            passed.saturating_sub(1)
        };
        let position = |when: f32| path[last(when)].1;
        let moving = is_moving(&f);
        // What it leaves behind goes on the same way, also when it fell.
        let leaves = |when: f32| {
            let last = last(when).max(1);
            let ((before, from), (at, to)) = (path[last - 1], path[last]);
            let velocity = (to - from) / (at - before).max(1e-6);
            let heading = if moving {
                velocity.normalize_or(dir)
            } else {
                dir
            };
            Launch {
                from: position(when),
                turn: Quat::from_rotation_arc(dir, heading) * turn,
                speed: f.passes_speed.then(|| velocity.length()),
            }
        };
        // Explosions linger a moment so short ones can be seen; projectiles
        // are gone when they land.
        let linger = if moving { 0.0 } else { LINGER };
        if (!harmless || f.sfx > 0) && age <= ended + linger {
            out.shots.push(Shot {
                blast: Blast {
                    center: position(age),
                    radius: grown(node, age),
                    color: element_color(node.element),
                    alpha: if age <= ended {
                        1.0
                    } else {
                        1.0 - (age - ended) / linger
                    },
                    from: moving.then_some(launch.from),
                },
                // Markers that carry no attack show only their effect.
                volume: !harmless,
                effect: f.sfx,
                age,
                dir,
            });
        }
        for (via, child) in &children {
            match via {
                BulletChild::OnHit => {
                    fly(tree, *child, leaves(ended), aim, age - ended, out);
                }
                BulletChild::Along => {
                    let every = if f.interval > 0.0 { f.interval } else { 0.1 };
                    let mut when = every;
                    while when <= ended.min(age) && !out.full() {
                        fly(tree, *child, leaves(when), aim, age - when, out);
                        when += every;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::node;
    use veyveytool_params::{BulletChild, BulletNode};

    /// What there is of a bullet of someone who looks along -z some seconds after it was fired
    /// 3 m above the ground.
    fn fired(tree: &[BulletNode], target: Vec3, age: f32) -> Vec<Shot> {
        let aim = Aim {
            facing: Vec3::NEG_Z,
            target,
        };
        let launch = Launch::new(Vec3::Y * 3.0, Vec3::NEG_Z);
        let mut out = Volley::default();
        fly(tree, 0, launch, aim, age, &mut out);
        out.shots
    }

    /// How far to the right and up the shots of a bullet go, in whole degrees.
    fn ways(shots: &[Shot]) -> Vec<[f32; 2]> {
        let ways = shots.iter().map(|shot| {
            let dir = shot.dir;
            [(-dir.x).atan2(-dir.z), dir.y.asin()].map(|angle| angle.to_degrees().round())
        });
        ways.collect()
    }

    #[test]
    fn a_shot_goes_at_the_player_as_far_as_it_can_be_turned() {
        // Maliketh's 2110101.
        let shot = |aim_limit| {
            let flight = Flight {
                life: 1.0,
                speed: 40.0,
                aim_limit,
                ..Flight::default()
            };
            [node(1, None, None, 0.1, flight)]
        };
        let way = |limit, target| ways(&fired(&shot(limit), target, 0.01))[0];
        // From 3 m to the chest, 2 m away.
        let ahead = Vec3::new(0.0, 0.0, -2.0);
        assert_eq!(way(60.0, ahead), [0.0, -45.0]);
        assert_eq!(way(40.0, ahead), [0.0, -40.0]);
        // Far away at the right, where it goes nearly level.
        assert_eq!(way(40.0, Vec3::X * -500.0), [40.0, 0.0]);
        assert_eq!(way(0.0, ahead), [0.0, 0.0]);
    }

    #[test]
    fn volleys_spread_as_in_recorded_fights() {
        // Morgott's 2130197.
        let fan = Flight {
            life: 1.0,
            speed: 20.0,
            count: 5,
            angle: -80.0,
            angle_step: 24.0,
            pitch: 50.0,
            pitch_step: -18.0,
            ..Flight::default()
        };
        let fan = [node(1, None, None, 0.5, fan)];
        let recorded = [[-80, 50], [-56, 32], [-32, 14], [-8, -4], [16, -22]];
        let recorded = recorded.map(|way| way.map(|angle| angle as f32));
        assert_eq!(ways(&fired(&fan, Vec3::ZERO, 0.01)), recorded);
        // Maliketh's 2110480 goes up to half of its 55 degrees to every side.
        let cloud = Flight {
            life: 1.0,
            speed: 40.0,
            count: 25,
            scatter: [55.0; 2],
            ..Flight::default()
        };
        let cloud = ways(&fired(&[node(1, None, None, 0.1, cloud)], Vec3::ZERO, 0.01));
        for along in [0, 1] {
            let angles = || cloud.iter().map(|way| way[along]);
            let (least, most) = (angles().fold(0., f32::min), angles().fold(0., f32::max));
            assert!((-28. ..=-20.).contains(&least) && (20. ..=28.).contains(&most));
        }
    }

    #[test]
    fn what_a_bullet_leaves_goes_on_where_it_went() {
        let after = |parent: Flight, child: Flight, age| {
            let child = Flight {
                life: 1.0,
                sfx: 1,
                is_ghost: true,
                ..child
            };
            let tree = [
                node(1, None, None, 0.1, parent),
                node(2, Some(BulletChild::OnHit), Some(0), 0.1, child),
            ];
            let mut shots = fired(&tree, Vec3::ZERO, parent.life + age);
            shots.retain(|shot| shot.effect == 1);
            shots
        };
        // Morgott's 2130061 make a level ring around the 2130060 that went straight up.
        let up = Flight {
            life: 0.5,
            speed: 2.0,
            pitch: 90.0,
            ..Flight::default()
        };
        let ring = Flight {
            speed: 20.0,
            count: 5,
            angle: 90.0,
            pitch: -90.0,
            pitch_step: 72.0,
            ..Flight::default()
        };
        let mut around = ways(&after(up, ring, 0.01));
        around.sort_by(|one, other| one[0].total_cmp(&other[0]));
        let sides = [-144., -72., 0., 72., 144.];
        assert_eq!(around, sides.map(|side| [side, 0.]));
        // The Fire Giant's 4760096 are fired level, though the 4760095 before them fell.
        let falls = Flight {
            life: 0.15,
            speed: 0.1,
            speed_max: 999.0,
            range: 999.0,
            gravity: [999.0; 2],
            ..Flight::default()
        };
        let level = |is_level| Flight {
            speed: 90.0,
            pitch: 25.0,
            is_level,
            ..Flight::default()
        };
        assert_eq!(ways(&after(falls, level(true), 0.01)), [[0., 25.]]);
        // So do those of one that only begins to fall.
        let dropped = Flight {
            speed: 0.0,
            ..falls
        };
        for parent in [falls, dropped] {
            assert_eq!(ways(&after(parent, level(false), 0.01))[0][1], -65.);
        }
        // Maliketh's 2110255 go on as fast as the 2110254 are after half a second, 12.5 m/s.
        let slows = |passes_speed| Flight {
            gravity: [15.0; 2],
            range: 999.0,
            speed: 20.0,
            passes_speed,
            ..up
        };
        let goes = Flight {
            speed: 20.0,
            ..Flight::default()
        };
        let far = |parent, age| after(parent, goes, age)[0].blast.center.y;
        let speed = |parent| (far(parent, 0.8) - far(parent, 0.3)) / 0.5;
        assert!((speed(slows(true)) - 12.5).abs() < 0.5);
        assert!((speed(slows(false)) - 20.).abs() < 0.5);
    }

    #[test]
    fn bullets_go_as_far_as_in_recorded_fights() {
        let up = Vec3::Y;
        let slanted = Vec3::new(-0.87, 0.48, 0.1).normalize();
        let bullets = [
            // Malenia's flower (2120293), whose top speed is 0, stays where it blooms.
            (
                Flight {
                    speed: 8.0,
                    speed_max: 0.0,
                    range: 999.0,
                    ..Flight::default()
                },
                Vec3::NEG_Y,
                6.5,
                0.0,
            ),
            // Morgott's 2110155 goes on when it is out of range.
            (
                Flight {
                    speed: 20.0,
                    speed_min: 10.0,
                    speed_max: 120.0,
                    range: 20.0,
                    ..Flight::default()
                },
                Vec3::X,
                1.49,
                29.9,
            ),
            // His 2110254 gets slower as it goes up.
            (
                Flight {
                    speed: 20.0,
                    range: 99999.0,
                    gravity: [15.0; 2],
                    ..Flight::default()
                },
                up,
                0.5,
                8.0,
            ),
            // Maliketh's 2130050 gets slower only when it is out of range.
            (
                Flight {
                    speed: 4.0,
                    speed_max: 60.0,
                    range: 1.0,
                    accel: [0.0, -10.0],
                    ..Flight::default()
                },
                up,
                0.5,
                1.7,
            ),
            // The Fire Giant's 4760280 gets faster after a while.
            (
                Flight {
                    speed: 5.0,
                    speed_min: 5.0,
                    speed_max: 10.0,
                    range: 100.0,
                    accel: [2.0, -2.0],
                    accel_after: 0.2,
                    gravity: [1.0, 6.0],
                    ..Flight::default()
                },
                slanted,
                0.7,
                3.6,
            ),
        ];
        for (flight, dir, life, far) in bullets {
            let from = Vec3::Y;
            let path = way(&flight, 0.5, from, (dir, flight.speed), life);
            let (ended, at) = path[path.len() - 1];
            assert!((ended - life).abs() < 0.02, "{flight:?} ended at {ended}");
            assert!((at.distance(from) - far).abs() < 0.2, "{flight:?} at {at}");
        }
    }

    #[test]
    fn what_stays_where_it_is_ends_at_once_on_the_ground() {
        // Morgott's 2130175 leaves his mark as soon as it is there, but his 2130063 hangs in
        // the air for its whole life.
        let lasts = |is_ghost, height| {
            let flight = Flight {
                is_ghost,
                ..Flight::default()
            };
            let path = way(&flight, 1.0, Vec3::Y * height, (Vec3::X, 0.0), 0.5);
            path[path.len() - 1].0
        };
        assert!(lasts(false, 0.8) < 0.05);
        assert_eq!([lasts(false, 4.5), lasts(true, 0.8)], [0.5; 2]);
    }

    #[test]
    fn a_fall_is_no_faster_than_the_top_speed() {
        // The Fire Giant's 4760291, which lands in the end.
        let flight = Flight {
            speed: 10.0,
            speed_min: 15.0,
            speed_max: 15.0,
            range: 40.0,
            gravity: [15.0; 2],
            ..Flight::default()
        };
        let from = Vec3::Y * 100.0;
        let ends = |flight| {
            way(&flight, 0.5, from, (Vec3::X, 10.0), 20.0)
                .pop()
                .unwrap()
        };
        // It takes most of the 6.7 s that a straight fall with 15 m/s does.
        let (ended, at) = ends(flight);
        assert!(at.y == 0.0 && (6.7..8.5).contains(&ended), "{ended}");
        // Nothing stops one that goes through the ground.
        let (ended, at) = ends(Flight {
            is_ghost: true,
            ..flight
        });
        assert!(at.y < -100.0 && ended > 19.9);
    }
}
