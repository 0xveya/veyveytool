//! How a replayed try would have gone if the boss had done another version of the attack, like
//! the one of another phase, while the player did the same.
use super::{
    scene::{LineUp, line_up},
    *,
};
use crate::app::fights::map::Step;
use std::ops::Range;
use veyveytool_inspector::{
    Event,
    model::{Attacker, Blast, Figure, Ghost, Mat4, Target},
    simulation::Fighters,
};
use veyveytool_simulation::{
    recorded::{Instead, Posed, instead},
    swings::Swing,
};

/// A version of an attack to work out.
pub(super) struct Wanted {
    /// What it is told by.
    pub number: i32,
    pub animation: u32,
    /// When its swings can hit, in seconds of its animation.
    pub swings: Vec<(f32, f32)>,
    /// Whether it also shoots something.
    pub shoots: bool,
}

/// Another version of the attack in a try.
pub(in crate::app::fights) struct Version {
    pub number: i32,
    pub during: Range<Ticks>,
    /// When it can hit. What it shot can do that after it.
    pub blows: Vec<(Ticks, Ticks)>,
    shoots: bool,
    /// `None` when that can't be told, as the player was hit before it.
    outcome: Option<Outcome>,
    /// Both from above.
    pub steps: Vec<Step>,
    moments: Vec<Moment>,
    /// What it shot, from its first frame until the end of the replay.
    shots: Vec<(Ticks, Vec<Blast>)>,
}

/// What its swings would have done.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    Hit,
    WentThrough,
    /// The metres between them and the player where they were closest.
    Missed(f32),
}

impl Outcome {
    /// `hit` is when something hit the player first. What they did later isn't what they would
    /// have done without that.
    fn of(swings: &[Swing], hit: Option<Ticks>) -> Option<Self> {
        /// A hit is noted at most this long before or after the swing that did it: 0.1 s.
        const NEAR: Ticks = 1_000_000;
        let until = hit.map_or(Ticks::MAX, |hit| hit + NEAR);
        let swings = || swings.iter().filter(|swing| swing.from <= until);
        if swings().any(|swing| swing.gap.is_some_and(|gap| gap <= 0.)) {
            return Some(Self::Hit);
        }
        let closest = swings().map(|swing| swing.gap_to_all).reduce(f32::min)?;
        Some(match closest > 0. {
            true => Self::Missed(closest),
            false => Self::WentThrough,
        })
    }
}

struct Moment {
    at: Ticks,
    bones: Arc<Vec<Mat4>>,
    root: Mat4,
    weapons: LineUp,
}

/// What came last until a moment.
fn last<T>(all: &[T], at: Ticks, when: impl Fn(&T) -> Ticks) -> Option<&T> {
    let later = all.partition_point(|one| when(one) <= at);
    all.get(later.checked_sub(1)?)
}

/// Where a try is drawn.
pub(super) struct Places<'a> {
    /// Goes from the world to the space of the 3D view.
    pub home: &'a Mat4,
    /// Has what the map is seen from.
    pub leg: &'a Leg,
}

/// What an attack that goes like this shoots, for each of its frames and after them `until` the
/// replay is over. `bones` has those of the boss in the frames.
fn shots(
    hits: &[Event],
    frames: &[Posed],
    bones: &[(Arc<Vec<Mat4>>, Mat4)],
    (motion, home): (&Motion, &Mat4),
    until: Ticks,
) -> Vec<(Ticks, Vec<Blast>)> {
    /// About a frame.
    const STEP: usize = 333_333;
    let (Some(variation), Some(over)) = (motion.data.enemy.behavior_variation, frames.last())
    else {
        return Vec::new();
    };
    let nth = |time: f32| {
        let later = frames.partition_point(|frame| frame.boss.time < time);
        later.min(frames.len() - 1)
    };
    let during = frames.iter().map(|frame| (frame.at, frame.boss.time));
    let after = (over.at..until).step_by(STEP).skip(1);
    let after = after.map(|at| (at, over.boss.time + seconds(over.at, at)));
    let shots = during.chain(after).map(|(at, time)| {
        // Any place does, as they are taken out of the space of the model again.
        let root = Mat4::IDENTITY;
        let begun = hits.iter().filter(|hit| hit.start <= time);
        let shots = begun.flat_map(|hit| {
            let attacker = Attacker {
                events: std::slice::from_ref(hit),
                variation,
                target: Target::At(home.transform_point3(frames[nth(hit.start)].feet)),
                pose: &|time| bones[nth(time)].clone(),
            };
            motion.model.shots_at(attacker, time, root)
        });
        (at, shots.collect())
    });
    shots.collect()
}

/// The stretches in which something that was shot can hit.
fn landing(shots: &[(Ticks, Vec<Blast>)]) -> impl Iterator<Item = (Ticks, Ticks)> {
    let is_there = |(_, shots): &(Ticks, Vec<Blast>)| shots.iter().any(Blast::is_there);
    let stretches = shots.chunk_by(move |one, other| is_there(one) == is_there(other));
    let stretches = stretches.filter(move |all| is_there(&all[0]));
    stretches.map(|all| (all[0].0, all[all.len() - 1].0))
}

impl Version {
    /// `None` when the attack wasn't seen, or the game's files don't have this version of it.
    pub(super) fn new(
        wanted: &Wanted,
        movement: &Movement,
        (fighters, motion): (&Fighters, &Motion),
        recap: &Recap,
        Places { home, leg }: Places,
    ) -> Option<Self> {
        let attack = recap.attacks.iter().find(|attack| attack.is_it)?;
        let during = attack.from..attack.until;
        let turning = fighters.boss.at_rest();
        let other = (during.clone(), wanted.animation);
        let Instead { frames, swings } = instead(movement, recap.thing, fighters, turning, other)?;
        let boss = |frame: &Posed| (frame.boss.animation, frame.boss.time);
        let bones = frames.iter().map(|frame| {
            let (animation, time) = boss(frame);
            let bones = fighters.boss.bones(animation, time, &frame.turns)?;
            Some((bones, *home * frame.place))
        });
        let bones: Vec<_> = bones.collect::<Option<_>>()?;
        let hits = (motion.catalog).hits(&motion.data, u64::from(wanted.animation));
        let shots = shots(&hits, &frames, &bones, (motion, home), recap.until);
        let moments = frames.iter().zip(bones);
        let moments = moments.map(|(frame, (bones, root))| Moment {
            at: frame.at,
            bones,
            root,
            weapons: line_up(&frame.weapons, home),
        });
        let hit = recap.hits.iter().find(|hit| during.contains(hit));
        let at = |time: f32| recap.zero.saturating_add_signed((time * SECOND) as i64);
        let blows = wanted.swings.iter();
        let blows = blows.map(|(from, until)| (at(*from), at(*until).min(during.end)));
        let blows = blows.filter(|(from, _)| *from < during.end);
        let steps = frames.iter().map(|frame| leg.step(frame, recap.from));
        Some(Self {
            number: wanted.number,
            blows: blows.chain(landing(&shots)).collect(),
            shoots: wanted.shoots,
            outcome: Outcome::of(&swings, hit.copied()),
            steps: steps.collect(),
            moments: moments.collect(),
            shots,
            during,
        })
    }

    /// Puts it on the overlay in this color while the attack goes on, and what it shot also
    /// after that. `root` moves the boss that was there.
    pub fn show(&self, at: Ticks, color: [u8; 3], root: &Mat4, overlay: &mut Overlay) {
        let inside = root.inverse();
        let shots = last(&self.shots, at, |(when, _)| *when);
        let shots = shots.into_iter().flat_map(|(_, shots)| shots);
        overlay.blasts.extend(shots.map(|shot| Blast {
            center: inside.transform_point3(shot.center),
            from: shot.from.map(|from| inside.transform_point3(from)),
            color,
            ..*shot
        }));
        let moment = last(&self.moments, at, |moment| moment.at);
        let Some(moment) = moment.filter(|_| at < self.during.end) else {
            return;
        };
        overlay.ghost = Some(Ghost {
            bones: moment.bones.clone(),
            root: moment.root,
            color,
        });
        overlay.figures.push(Figure {
            color,
            is_solid: false,
            parts: moment.weapons.clone(),
        });
    }

    /// What its swings would have done to the player.
    pub fn about(&self) -> Option<String> {
        // Whether the shots would have hit isn't worked out.
        let what = if self.shoots { "Swings would" } else { "Would" };
        Some(match self.outcome? {
            Outcome::Hit => format!("{what} hit you"),
            Outcome::WentThrough => format!("{what} go through you"),
            Outcome::Missed(metres) => format!("{what} miss you by {}", compare::away(metres)),
        })
    }
}

impl Replay {
    /// The versions that the shown try can be compared with.
    pub(in crate::app::fights) fn versions(&self) -> &[Version] {
        self.shown().map_or(&[], |take| &take.scene.versions)
    }
}

impl Film {
    /// The version of the attack that is shown beside the one in the replay.
    pub(in crate::app::fights) fn beside(&self) -> Option<&Version> {
        let mut versions = self.replay.as_ref()?.versions().iter();
        versions.find(|one| Some(one.number) == self.against)
    }

    /// Shows this version of the attack beside the one in the replay, or stops that.
    pub(in crate::app::fights) fn toggle_against(&mut self, number: i32) {
        self.against = (self.against != Some(number)).then_some(number);
    }
}

impl Desktop {
    /// The phases that tell a version of an attack from the others. `None` when its number has
    /// to.
    pub(super) fn version_phases(&self, param: u32, number: i32) -> Option<String> {
        let versions = &self.fights.list_of(param)?.singles.versions;
        let (_, version) = versions.iter().find(|(other, _)| *other == number)?;
        let singles::Version::Phases(places) = version else {
            return None;
        };
        let phases = &self.fights.book.as_ref()?.phases;
        let names = places.iter().filter_map(|place| phases.get(*place));
        Some(names.cloned().collect::<Vec<_>>().join(", "))
    }

    /// What shows the other versions of the attack beside the replayed one.
    pub(in crate::app::fights) fn version_buttons(
        &self,
        context: FeatureContext,
        param: u32,
        width: f32,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        /// A narrower view has no room for more than the names.
        const WIDE: f32 = 400.;
        let film = &self.fights.film;
        let names = self.attack_names(context, param);
        let versions = film.replay.iter().flat_map(Replay::versions);
        let buttons = versions.map(|version| {
            let number = version.number;
            let name = self.version_phases(param, number);
            let name = name.unwrap_or_else(|| names.name_by_number(number));
            let whole = format!("Compare with {name}");
            let id = format!("film-against-{number}");
            let action = Action::Fights(Edit::Film(film::Change::Against(number)));
            let button = match width < WIDE {
                true => (self.button(id, format!("vs {name}"), action, true, cx)).tooltip(whole),
                false => self.button(id, whole, action, true, cx),
            };
            let button = button.small().ghost();
            let button = match film.against == Some(number) {
                true => (button.selected(true))
                    .bg(INFO.alpha(0x40))
                    .text_color(INFO.rgb()),
                false => button,
            };
            // The boss can be behind it.
            let behind = div().rounded(px(4.)).bg(SURFACE.alpha(0xb0));
            behind.child(button)
        });
        buttons.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Outcome, Swing, Ticks};

    #[test]
    fn a_swing_after_a_hit_tells_nothing() {
        let swing = |from: Ticks, gap: Option<f32>, gap_to_all: f32| Swing {
            from,
            until: from + 1_000_000,
            animation: 3000,
            strike: 0,
            attack: 1,
            gap,
            gap_to_all,
            gap_undodged: gap_to_all,
            angle: 0.,
        };
        let far = swing(10_000_000, Some(3.), 3.);
        let near = swing(20_000_000, Some(0.4), 0.4);
        let hits = swing(30_000_000, Some(-0.1), -0.1);
        let of = |hit| Outcome::of(&[far.clone(), near.clone(), hits.clone()], hit);
        assert_eq!(of(None), Some(Outcome::Hit));
        // The hit is noted right before the swing that did it, which both versions have.
        assert_eq!(of(Some(29_500_000)), Some(Outcome::Hit));
        assert_eq!(of(Some(21_000_000)), Some(Outcome::Missed(0.4)));
        assert_eq!(of(Some(5_000_000)), None);
        // It only touched what a roll keeps safe.
        let rolled = swing(20_000_000, Some(0.2), -0.3);
        assert_eq!(
            Outcome::of(&[far.clone(), rolled], None),
            Some(Outcome::WentThrough)
        );
    }
}
