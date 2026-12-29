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
    tree.iter()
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

/// Where a bullet of this size that is fired from `from` toward `dir` is at each time of its
/// flight, with the ground at y = 0. The last time is when it ends, at the latest after `life`
/// seconds.
fn way(flight: &Flight, radius: f32, from: Vec3, dir: Vec3, life: f32) -> Vec<(f32, Vec3)> {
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
    let (mut heading, mut speed) = (dir, capped(flight.speed));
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

/// Simulate bullet `index` of `tree` fired from `p` toward `dir` `age`
/// seconds ago (clip space, ground at y = 0), with the bullets it creates.
/// The direction a bullet is fired in, and the enemy's facing when the
/// dummy poly points straight up or down.
#[derive(Clone, Copy)]
pub(super) struct Aim {
    pub(super) dir: Vec3,
    pub(super) facing: Vec3,
}

pub(super) fn fly(
    tree: &[veyveytool_params::BulletNode],
    index: usize,
    p: Vec3,
    aim: Aim,
    age: f32,
    depth: usize,
    out: &mut Volley,
) {
    use veyveytool_params::BulletChild;
    let node = &tree[index];
    let f = node.flight;
    // A child that doesn't fly counts too: a tiny interval asks for many.
    out.work += 1;
    if age < 0.0 || depth > 5 || out.full() {
        return;
    }
    let harmless = is_harmless(node);
    let children: Vec<(BulletChild, usize)> = tree
        .iter()
        .enumerate()
        .filter(|(_, child)| child.parent == Some(index))
        .filter_map(|(i, child)| Some((child.via?, i)))
        .collect();
    let along = children.iter().any(|(via, _)| *via == BulletChild::Along);
    let life = if f.life > 0.0 { f.life.min(20.0) } else { 1.0 };
    let level = {
        let flat = Vec3::new(aim.dir.x, 0.0, aim.dir.z);
        if flat.length() > 0.2 {
            flat.normalize()
        } else {
            Vec3::new(aim.facing.x, 0.0, aim.facing.z).normalize_or(Vec3::NEG_Z)
        }
    };
    for shot in 0..f.count {
        if out.full() {
            return;
        }
        // Fanned clockwise around the vertical (as `player_position`), then
        // pitched. A fan or a wave leaving bullets behind runs level.
        let yaw = veyveytool_viewport::glam::Quat::from_rotation_y(
            (f.angle + f.angle_step * shot as f32).to_radians(),
        );
        let dir = if f.pitch != 0.0 {
            let (up, out) = f.pitch.to_radians().sin_cos();
            (yaw * level) * out + Vec3::Y * up
        } else if along || f.count > 1 {
            yaw * level
        } else {
            yaw * aim.dir
        };
        let path = way(&f, node.radius, p, dir, life);
        let (ended, at) = path[path.len() - 1];
        out.work += path.len();
        let position = |when: f32| {
            let passed = path.partition_point(|(t, _)| *t <= when);
            path[passed.saturating_sub(1)].1
        };
        // Explosions linger a moment so short ones can be seen; projectiles
        // are gone when they land.
        let moving = is_moving(&f);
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
                    from: moving.then_some(p),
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
                    fly(
                        tree,
                        *child,
                        at,
                        Aim { dir, ..aim },
                        age - ended,
                        depth + 1,
                        out,
                    );
                }
                BulletChild::Along => {
                    let every = if f.interval > 0.0 { f.interval } else { 0.1 };
                    let mut when = every;
                    while when <= ended.min(age) && !out.full() {
                        fly(
                            tree,
                            *child,
                            position(when),
                            Aim { dir, ..aim },
                            age - when,
                            depth + 1,
                            out,
                        );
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
            let path = way(&flight, 0.5, from, dir, life);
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
            let path = way(&flight, 1.0, Vec3::Y * height, Vec3::X, 0.5);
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
        let ends = |flight| way(&flight, 0.5, from, Vec3::X, 20.0).pop().unwrap();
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
