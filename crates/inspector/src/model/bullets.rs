use super::*;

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

fn is_moving(node: &veyveytool_params::BulletNode) -> bool {
    node.flight.speed > 0.0 || node.flight.speed_max > 0.0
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
        // Step the flight: speed ramps to its maximum, the bullet ends at
        // its life, its distance or the ground.
        const DT: f32 = 1.0 / 120.0;
        let mut at = p;
        let mut path = vec![(0.0f32, p)];
        let mut travelled = 0.0;
        let mut t = 0.0;
        let mut ended = life;
        while t < life {
            let speed = if f.accel_time > 0.0 {
                f.speed + (f.speed_max - f.speed) * (t / f.accel_time).min(1.0)
            } else {
                f.speed
            };
            if speed <= 0.0 {
                break;
            }
            let step = speed * DT;
            let next = at + dir * step;
            t += DT;
            travelled += step;
            if next.y <= 0.0 && dir.y < 0.0 {
                at = Vec3::new(next.x, 0.0, next.z);
                path.push((t, at));
                ended = t;
                break;
            }
            at = next;
            path.push((t, at));
            if f.dist > 0.0 && travelled >= f.dist {
                ended = t;
                break;
            }
        }
        out.work += path.len();
        let position = |when: f32| {
            let passed = path.partition_point(|(t, _)| *t <= when);
            path[passed.saturating_sub(1)].1
        };
        // Explosions linger a moment so short ones can be seen; projectiles
        // are gone when they land.
        let moving = is_moving(node);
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
