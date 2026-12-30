//! The boss in 3D at the top of the details, doing the attack over and over.
use super::{
    map::{Ground, Map, Print},
    replay::{Played, Replay},
    replies::Tries,
    *,
};
use crate::app::{
    inspector::{Bodies, Load, Motion},
    stage::{Bones, Clip, Hits, Pose, Stage, clip_length},
    viewports::Viewport,
};
use gpui::component::{ElementExt as _, tooltip::Tooltip};
use std::{cell::Cell, rc::Rc, sync::Weak};
use veyveytool_core::fights::attacks::{combos::Path, replies::During, single::Single};
use veyveytool_inspector::{
    Event,
    model::{Animation, Camera, HitShape, Mat4, Model, Overlay, Target, Trail, Vec3, root_motion},
};
use veyveytool_simulation::swings::seen;
use veyveytool_thumbnails::{HOT, Sweep, blades, sweeps};

/// How wide it is for its height.
pub(super) const SHAPE: f32 = 4. / 3.;
/// It is at least and at most this high, and never takes more than this share of the room.
const HEIGHT: std::ops::RangeInclusive<f32> = 120. ..=400.;
const SHARE: f32 = 0.45;
/// How high the time bar is: for an attack by itself, for a replay, and for one with something
/// below what both did.
const BARS: [f32; 3] = [24., 50., 74.];
/// How much of the width goes into the height. Beside it is room for a square as high.
const PART: f32 = 1. / (SHAPE + 1.);
/// How long the end of the attack stays, in seconds.
const HOLD: f32 = 0.4;
/// How long what a weapon went over stays, and how strong it is at first.
pub(super) const FADES: f32 = 0.5;
pub(super) const STRENGTH: f32 = 0.65;
/// How thick a weapon is drawn before it hits, in metres.
pub(super) const LINE: f32 = 0.05;
/// How many frames of the game are in a second.
const FRAMES: f32 = 30.;
/// How many times as far from the boss as its body and weapon an eruption can be to be in
/// view from the start.
const NEARBY: f32 = 2.;
/// How far the camera looks down at first.
const PITCH: f32 = 0.22;

#[derive(Clone, Debug)]
pub(in crate::app) enum Change {
    /// Plays or stops.
    Play,
    /// Puts the whole attack in view again.
    Frame,
    /// Shows these tries of the attack as they were recorded.
    Replay(Tries),
    /// Shows those that are chosen, beginning with this one.
    ReplayFrom(During),
    /// Goes some tries further in what is replayed.
    Step(isize),
    /// Goes to this one of the replayed tries.
    GoTo(usize),
    /// Goes some tries further in what the replayed one is compared with.
    Compare(isize),
    /// Shows the version of the attack with this number beside it, or stops that.
    Against(i32),
    /// Shows the attack by itself again.
    Alone,
}

pub(in crate::app) struct Film {
    stage: Stage,
    reel: Option<Reel>,
    /// What is shown instead of the attack by itself.
    pub(super) replay: Option<Replay>,
    /// The combos that are replayed, unless it's tries of one attack.
    pub(super) combos: Option<Played>,
    /// The number of the version that is shown beside a replayed attack that has it.
    pub(super) against: Option<i32>,
    /// What poses the boss with this name and the player in a replay.
    pub(super) bodies: Option<(String, Bodies)>,
    /// Whether they are away to read a replay.
    pub(super) is_reading: bool,
    /// What is beside it.
    pub(super) map: Map,
    /// Seconds into what is shown, a bit more than there are while its end stays.
    at: f32,
    length: f32,
    /// Where it starts over.
    start: f32,
    /// How many seconds of the attack by itself are shown.
    alone: f32,
    /// When it moved on last. `None` while it doesn't play.
    moved: Option<Instant>,
    /// Whether it should play, once that was chosen.
    plays: Option<bool>,
    /// Whether it stays at a moment that was picked in this attack.
    is_held: bool,
    /// Whether the time bar is being dragged.
    is_scrubbed: bool,
    is_shown: bool,
}

/// The attack that is shown.
struct Reel {
    id: u64,
    model: Weak<Model>,
    animation: Weak<Animation>,
    /// How many seconds of it are shown, and who it is shot at. Both are from the tries that
    /// count, so they can change.
    about: (f32, Target),
    /// `None` until it was worked out, and what it was for the ones before until then.
    cut: Option<Arc<Cut>>,
}

impl Reel {
    fn is_of(&self, motion: &Motion) -> bool {
        self.id == motion.id
            && std::ptr::eq(self.model.as_ptr(), Arc::as_ptr(&motion.model))
            && std::ptr::eq(self.animation.as_ptr(), Arc::as_ptr(&motion.animation))
    }
}

/// What has to be worked out before an attack can be shown.
struct Cut {
    /// What of it can hit.
    hits: Vec<Event>,
    /// Who it is shot at.
    target: Target,
    /// From when until when each of them hits, the first one first, with a thin line where
    /// its weapon is. Some weapons are only effects, so the model doesn't have them.
    weapons: Vec<(f32, f32, Vec<HitShape>)>,
    sweeps: Vec<Sweep>,
    /// What it goes over.
    ground: Option<Arc<Ground>>,
    /// Has all of it in view.
    camera: Camera,
}

/// The ground that these events of an attack go over, seen by the boss.
fn ground(motion: &Motion, hits: &[Event], length: f32, target: Target) -> Option<Ground> {
    const MOMENTS: f32 = 60.;
    let variation = motion.data.enemy.behavior_variation;
    let (model, animation) = (&motion.model, &motion.animation);
    let blades = blades(model, animation, hits, variation).into_iter();
    let blades = blades.filter_map(|blade| {
        let inside = root_motion(Some(animation), blade.at).inverse();
        // It begins on the ground.
        let ends = blade.ends.map(|end| (seen(&inside, end), end.y));
        Print::new(blade.at, ends, blade.radius)
    });
    let mut prints: Vec<Print> = blades.collect();
    // Where each shot is, and where it was shot.
    let mut before: Vec<(Vec3, Option<Vec3>)> = Vec::new();
    for moment in 0..=(length * MOMENTS) as usize {
        let time = moment as f32 / MOMENTS;
        let out = model.active_at(hits, Some(animation), time, variation, target, None);
        let root = root_motion(Some(animation), time);
        let inside = root.inverse();
        let place = |place: Vec3| (seen(&inside, place), place.y);
        // Those that are gone fade.
        let blasts = out.blasts.iter().filter(|blast| blast.is_there());
        let now = blasts.map(|blast| {
            let center = root.transform_point3(blast.center);
            let from = blast.from.map(|from| root.transform_point3(from));
            // It was over everything since the last moment.
            let last = from.map(|from| came_from(&before, from, center));
            let ends = [last.unwrap_or(center), center].map(place);
            prints.extend(Print::new(time, ends, blast.radius));
            (center, from)
        });
        before = now.collect();
    }
    Ground::new(prints)
}

/// Where something that was shot at `from` and is at `center` was, out of the shots that there
/// were `before`. Several can be shot from one place, and each goes its own way.
fn came_from(before: &[(Vec3, Option<Vec3>)], from: Vec3, center: Vec3) -> Vec3 {
    let way = |to: Vec3| (to - from).normalize_or_zero();
    let same = |other: &Vec3| other.abs_diff_eq(from, 1e-3);
    let ours = before
        .iter()
        .filter(|(_, from)| from.as_ref().is_some_and(same));
    let along = |place: &Vec3| way(*place).dot(way(center));
    let ours = ours.map(|(place, _)| *place);
    ours.max_by(|one, other| along(one).total_cmp(&along(other)))
        .unwrap_or(from)
}

/// How much of the distance to the camera the ground goes in every direction.
const GROUND: f32 = 0.8;

/// How far a camera goes along with a body that is this far from where it rests.
pub(super) fn followed(camera: &Camera, way: Vec3) -> Vec3 {
    let moved = camera.following(way).target - camera.target;
    moved * Vec3::new(1., 1., -1.)
}

/// Every how-manieth vertex of a body is enough to tell what is in view. With fewer, the rim
/// of a shield or the tip of a blade is easily missed, as those have few of all vertices.
pub(super) fn every(model: &Model) -> usize {
    const ENOUGH: usize = 20_000;
    let meshes = model.rig.flver.meshes.iter();
    let vertices: usize = meshes.map(|mesh| mesh.vertices.len()).sum();
    (vertices / ENOUGH).max(1)
}

/// A camera with all of these points in view, but not right up to the edges.
pub(super) fn framing(camera: Camera, points: Vec<Vec3>) -> Camera {
    let camera = camera.framing(points, SHAPE);
    Camera {
        distance: camera.distance * 1.05,
        ..camera
    }
}

impl Cut {
    /// `camera` looks from the wanted side.
    fn new(motion: &Motion, camera: Camera, length: f32, target: Target) -> Self {
        let hits = motion.catalog.hits(&motion.data, motion.id);
        let variation = motion.data.enemy.behavior_variation;
        let (model, animation) = (&motion.model, &motion.animation);
        let sweeps = sweeps(model, animation, &hits, variation);
        let weapon = |hit: &Event| {
            let one = std::slice::from_ref(hit);
            let shapes = model
                .active_at(
                    one,
                    Some(animation),
                    hit.start + 0.01,
                    variation,
                    target,
                    None,
                )
                .hitboxes;
            let line = |shape: HitShape| HitShape {
                radius: LINE,
                color: HOT,
                ..shape
            };
            (hit.start, hit.end, shapes.into_iter().map(line).collect())
        };
        let mut weapons: Vec<(f32, f32, Vec<HitShape>)> = hits.iter().map(weapon).collect();
        weapons.retain(|(.., shapes)| !shapes.is_empty());
        weapons.sort_by(|one, other| one.0.total_cmp(&other.0));
        // The camera goes along with the body, so it has to be as if that stayed there.
        let still = |time: f32| {
            let focus = model.rig.focus(
                &model.rig.bones_at(Some(animation), time),
                root_motion(Some(animation), time),
            );
            followed(&camera, focus - motion.rest)
        };
        let steps = (length.min(animation.duration) / 0.1) as usize;
        let parts = model.parts(&motion.data);
        let nth = every(model);
        let body = (0..=steps).flat_map(|step| {
            let time = step as f32 * 0.1;
            let bones = model.rig.bones_at(Some(animation), time);
            let root = root_motion(Some(animation), time);
            let still = still(time);
            let points = model.rig.posed(parts, &bones, root, nth);
            points.into_iter().map(move |point| point - still)
        });
        let mut points: Vec<Vec3> = body.collect();
        // The camera goes on while it fades.
        let weapon = sweeps.iter().step_by(4).flat_map(|sweep| {
            let moments = [0., 0.25, 0.5].map(|part| still(sweep.at + part * FADES));
            moments.map(|still| sweep.corners.map(|corner| corner - still))
        });
        let weapon = weapon.flatten();
        points.extend(weapon);
        // What erupts next to the boss belongs in view, but not what would make it tiny.
        let around = |point: &Vec3| point.length();
        let near = points.iter().map(around).fold(0., f32::max) * NEARBY;
        for step in 0..=steps {
            let time = step as f32 * 0.1;
            let out = model.active_at(&hits, Some(animation), time, variation, target, None);
            let (root, still) = (root_motion(Some(animation), time), still(time));
            for blast in out.blasts.iter().filter(|blast| blast.from.is_none()) {
                let center = root.transform_point3(blast.center) - still;
                let ends = [Vec3::X, Vec3::Y, Vec3::Z].map(|side| side * blast.radius);
                let ends = ends
                    .into_iter()
                    .flat_map(|end| [center - end, center + end]);
                let ends: Vec<Vec3> = ends.collect();
                if ends.iter().map(around).all(|away| away <= near) {
                    points.extend(ends);
                }
            }
        }
        Self {
            target,
            weapons,
            sweeps,
            ground: ground(motion, &hits, length, target).map(Arc::new),
            hits,
            camera: framing(camera, points),
        }
    }

    /// The weapon that hits next, while none does.
    fn next(&self, time: f32) -> Option<&Vec<HitShape>> {
        let hits = |one: &&(f32, f32, _)| (one.0..=one.1).contains(&time);
        if self.weapons.iter().any(|one| hits(&one)) {
            return None;
        }
        let next = self.weapons.iter().find(|(from, ..)| *from > time);
        next.map(|(.., shapes)| shapes)
    }

    /// What was gone over right before a moment, the last of it the strongest.
    fn trail(&self, time: f32) -> Trail {
        let parts = self.sweeps.iter().filter_map(|sweep| {
            let age = time - sweep.at;
            let is_there = (0. ..FADES).contains(&age);
            is_there.then_some((sweep.corners, STRENGTH * (1. - age / FADES)))
        });
        Trail {
            color: HOT,
            parts: parts.collect(),
        }
    }
}

/// From where everything is seen at first.
fn at_first() -> Camera {
    Camera {
        pitch: PITCH,
        ..Camera::fit((Vec3::ZERO, Vec3::ZERO))
    }
}

impl Default for Film {
    fn default() -> Self {
        let mut stage = Stage::default();
        stage.camera = at_first();
        stage.overlay.rings.clear();
        stage.overlay.front_cone = false;
        stage.corners = Corners::all(px(6.));
        stage.samples = 2;
        Self {
            stage,
            reel: None,
            replay: None,
            combos: None,
            against: None,
            bodies: None,
            is_reading: false,
            map: Map::default(),
            at: 0.,
            length: 0.,
            start: 0.,
            alone: 0.,
            moved: None,
            plays: None,
            is_held: false,
            is_scrubbed: false,
            is_shown: false,
        }
    }
}

impl Film {
    pub(in crate::app) fn cancel_drag(&mut self) {
        self.stage.cancel_drag();
        self.is_scrubbed = false;
    }

    pub(super) fn hide(&mut self) {
        self.is_shown = false;
    }

    pub(super) fn is_shown(&self) -> bool {
        self.is_shown
    }

    pub(super) fn camera(&self) -> Camera {
        self.stage.camera
    }

    /// The part of the time that is over.
    fn part(&self) -> f32 {
        match self.length > 0. {
            true => self.time() / self.length,
            false => 0.,
        }
    }

    /// The part of the attack that is over, while it goes on.
    pub(super) fn part_of_attack(&self) -> Option<f32> {
        let time = match &self.replay {
            Some(replay) => replay.in_attack(self.time())?,
            None => self.time(),
        };
        let is_there = self.is_shown && self.alone > 0. && (0. ..=self.alone).contains(&time);
        is_there.then_some(time / self.alone)
    }

    /// Shows a try from the `start` of its attack, seconds into all that there is of it.
    pub(super) fn begin_replay(&mut self, camera: Camera, start: f32, length: f32) {
        self.stage.camera = camera;
        (self.at, self.start, self.length) = (start, start, length);
        self.is_held = false;
    }

    /// Shows the attack by itself again. Says whether something was replayed.
    pub(super) fn leave_replay(&mut self) -> bool {
        self.combos = None;
        if self.replay.take().is_none() {
            return false;
        }
        (self.at, self.start, self.length) = (0., 0., self.alone);
        self.is_held = false;
        self.stage.overlay.figures.clear();
        self.stage.overlay.ghost = None;
        let cut = self.reel.as_ref().and_then(|reel| reel.cut.as_ref());
        if let Some(cut) = cut {
            self.stage.camera = cut.camera;
        }
        true
    }

    fn time(&self) -> f32 {
        self.at.min(self.length)
    }

    fn go_to(&mut self, time: f32) {
        self.at = time.clamp(0., self.length);
        self.is_held = true;
    }

    pub(super) fn set_playing(&mut self, plays: bool) {
        self.plays = Some(plays);
        self.is_held = false;
    }

    /// Begins with another attack.
    fn put_in(&mut self, reel: Reel) {
        if self.reel.replace(reel).is_some() {
            self.leave_replay();
            self.at = 0.;
            self.is_held = false;
        }
    }

    /// Goes on with what was worked out for the attack that is shown. The camera stays where
    /// it was moved to.
    fn take_cut(&mut self, cut: Cut) {
        let Some(reel) = &mut self.reel else {
            return;
        };
        let is_moved = (reel.cut.as_ref()).is_some_and(|before| before.camera != self.stage.camera);
        if self.replay.is_none() && !is_moved {
            self.stage.camera = cut.camera;
        }
        reel.cut = Some(Arc::new(cut));
    }

    /// Plays or stops, or goes to the frame before or after this one. Says whether the key
    /// does any of that.
    pub(super) fn key(&mut self, key: &str, plays: bool) -> bool {
        if !self.is_shown {
            return false;
        }
        let frame = (self.time() * FRAMES).round();
        match key {
            "space" => self.set_playing(!plays),
            "," => self.go_to((frame - 1.) / FRAMES),
            "." => self.go_to((frame + 1.) / FRAMES),
            _ => return false,
        }
        true
    }

    /// Lets the time that passed since the last frame pass in the attack too.
    fn play(&mut self, is_playing: bool) {
        /// It doesn't jump after the window was hidden.
        const LONGEST: f32 = 0.1;
        let now = Instant::now();
        let before = self.moved.replace(now).filter(|_| is_playing);
        self.moved = self.moved.filter(|_| is_playing);
        let Some(before) = before else {
            return;
        };
        let passed = (now - before).as_secs_f32().min(LONGEST);
        self.at = after(self.at, passed, (self.start, self.length));
    }
}

/// The time after some more seconds. It starts over after the end stayed for a moment.
fn after(at: f32, passed: f32, (start, length): (f32, f32)) -> f32 {
    match at + passed {
        at if at > length + HOLD => start,
        at => at,
    }
}

/// How high the view is in a pane of this size, if there is room for it.
fn height(width: f32, room: f32) -> Option<f32> {
    fitting(width, (room * SHARE).min(*HEIGHT.end()))
}

/// How high it is where it can be `most` high.
fn fitting(width: f32, most: f32) -> Option<f32> {
    let height = (width * PART).min(most);
    (height >= *HEIGHT.start()).then_some(height)
}

/// What there is to show of an attack or combo.
enum Shown {
    Motion(Motion),
    Loading,
    /// Why nothing can be shown, instead of all of it.
    Problem(AnyElement),
}

/// What is behind the boss.
fn backdrop(height: f32) -> Div {
    let view = div().flex_1().min_w_0().h(dp(height)).relative();
    view.rounded(px(6.)).bg(SURFACE.rgb())
}

/// The same until there is something to show.
fn loading(height: f32) -> Div {
    backdrop(height).child(muted("Loading…").absolute().bottom_2().left_3())
}

impl Desktop {
    /// Whether the attack plays: while someone may look at it, as the game needs the graphics
    /// card too.
    pub(super) fn is_film_playing(&self) -> bool {
        let film = &self.fights.film;
        !film.is_held && film.plays.unwrap_or(self.inspector.pictures.play)
    }

    pub(super) fn change_film(&mut self, change: Change) {
        let plays = self.is_film_playing();
        let film = &mut self.fights.film;
        match change {
            Change::Replay(tries) => self.begin_tries(&tries, None),
            Change::ReplayFrom(first) => {
                let tries = self.fights.chosen_tries();
                self.begin_tries(&tries, Some(first));
            }
            Change::Play => film.set_playing(!plays),
            Change::Frame => film.frame(),
            Change::Step(by) => film.step_replay(by),
            Change::GoTo(place) => film.go_to_try(place),
            Change::Compare(by) => {
                if let Some(replay) = &mut film.replay {
                    replay.step_other(by);
                }
            }
            Change::Against(number) => film.toggle_against(number),
            Change::Alone => {
                film.leave_replay();
            }
        }
    }

    fn begin_tries(&mut self, tries: &Tries, first: Option<During>) {
        if self.fights.replay(tries, first) {
            self.fights.film.set_playing(true);
        } else {
            let gone = "Nothing was kept of where everyone was in these fights";
            self.set_status(gone.into(), true);
        }
    }

    /// The attack in 3D and on the map over their time bar, in a pane of this width and
    /// height.
    pub(super) fn film_view(
        &mut self,
        (context, param): (FeatureContext, u32),
        attack: &Single,
        (width, room): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut height = height(width, room)?;
        if self.fights.film.combos.is_some() {
            self.fights.film.leave_replay();
        }
        // What is below doesn't move when a replay begins.
        self.fights.compare();
        let bar = match &self.fights.film.replay {
            Some(replay) if replay.other().is_some() => BARS[2],
            Some(_) if self.fights.film.beside().is_some() => BARS[2],
            Some(_) => BARS[1],
            None => BARS[0],
        };
        height -= bar - BARS[0];
        let animation = attack.fullest();
        let motion = match self.film_motion((context, param), animation, height, window, cx)? {
            Shown::Motion(motion) => motion,
            Shown::Loading => {
                let map = self.attack_map(param, attack, (height, 0.), None, cx);
                let both = row().gap_2().child(loading(height)).child(map);
                return Some(framed(both).into_any_element());
            }
            Shown::Problem(problem) => return Some(problem),
        };
        let length = single::length(attack).unwrap_or_else(|| {
            let animations = motion.data.tae.iter().flat_map(|tae| {
                let ours = tae.animations.iter().filter(|one| one.id == motion.id);
                ours.map(|one| one.active_length(tae.flavor))
            });
            clip_length(animations.last(), motion.animation.duration)
        });
        let target = attack.away().map_or(Target::USUAL, Target::Ahead);
        self.cut_film(&motion, length, target, cx);
        let film = &mut self.fights.film;
        film.alone = length;
        if film.replay.is_none() {
            film.length = length;
        }
        let size = (width - height, height);
        let surface = self.film_surface((context, &motion, param), size, window, cx);
        let bar = match self.fights.film.replay {
            // Without the paddings, the button and the time beside it.
            Some(_) => self.time_bar(bar, self.replay_marks((context, param), width - 112.), cx),
            None => {
                let marks = single::blow_marks(attack).map(IntoElement::into_any_element);
                let track = single::time_track().into_any_element();
                let marks = [track].into_iter().chain(marks);
                self.time_bar(bar, marks.chain(self.hit_marks(attack, length)), cx)
            }
        };
        let film = &self.fights.film;
        let (time, ground) = (film.time(), film.cut().and_then(|cut| cut.ground.clone()));
        let map = self.attack_map(param, attack, (height, time), ground, cx);
        let both = row().gap_2().child(surface).child(map);
        Some(framed(both).child(bar).into_any_element())
    }

    /// The combos that went a path, one of them in 3D and all of them on the map, over the time
    /// bar of that one. It is as wide as `width` and at most as high as `room`.
    pub(super) fn combos_film(
        &mut self,
        context: FeatureContext,
        list: &Attacks,
        path: &Path,
        (width, room): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let [_, _, bar] = BARS;
        let height = fitting(width, room - bar)?;
        if !self.fights.replay_path(list, path) {
            self.fights.film.leave_replay();
            return Some(framed(muted("No recording to replay")).into_any_element());
        }
        let param = list.param;
        let animation = list.singles.fullest(*path.attacks.first()?);
        let motion = match self.film_motion((context, param), animation, height, window, cx)? {
            Shown::Motion(motion) => motion,
            Shown::Loading => {
                let map = self.combos_map(list, (height, 0.), cx);
                let both = row().gap_2().child(loading(height)).child(map);
                return Some(framed(both).child(div().h(dp(bar))).into_any_element());
            }
            Shown::Problem(problem) => return Some(problem),
        };
        let size = (width - height, height);
        let surface = self.film_surface((context, &motion, param), size, window, cx);
        let marks = self.replay_marks((context, param), width - 112.);
        let bar = self.time_bar(bar, marks, cx);
        let map = self.combos_map(list, (height, self.fights.film.time()), cx);
        let both = row().gap_2().child(surface).child(map);
        Some(framed(both).child(bar).into_any_element())
    }

    /// What there is to show of the boss with this attack.
    fn film_motion(
        &mut self,
        (context, param): (FeatureContext, u32),
        animation: i32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Shown> {
        let book = self.fights.book.clone()?;
        let wanted = self.wanted_boss(context, &book)?;
        let motion = match self.boss_motion(wanted, param, animation, cx)? {
            Load::Ready(motion) => motion,
            Load::Loading => return Some(Shown::Loading),
            Load::Failed(error) => {
                let problem = muted(format!("No 3D model: {error}"));
                return Some(Shown::Problem(framed(problem).into_any_element()));
            }
        };
        let claimed = self.claim_view(Viewport::Attack(context.game), window, cx);
        Some(match claimed {
            Ok(_) => Shown::Motion(motion),
            Err(elsewhere) => {
                let view = row().child(backdrop(height).child(elsewhere));
                Shown::Problem(framed(view).into_any_element())
            }
        })
    }

    /// The boss in 3D, and what goes to another try or back to the first look over it. Reads
    /// the wanted try if there is a replay.
    fn film_surface(
        &mut self,
        (context, motion, param): (FeatureContext, &Motion, u32),
        (width, height): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.read_replay(motion, param, cx);
        let plays = self.is_film_playing();
        let film = &mut self.fights.film;
        film.is_shown = true;
        let first = film.first_camera();
        let is_seen = window.is_window_active() || window.is_window_hovered();
        let is_playing = plays && is_seen && first.is_some();
        film.play(is_playing);
        if is_playing {
            window.request_animation_frame();
        }
        let picture = film.picture(motion, is_playing);
        let problem = film.replay.as_ref().and_then(Replay::problem);
        let problem = problem.or_else(|| film.stage.error().cloned());
        let is_moved = first.is_some_and(|first| film.stage.camera != first);
        let reset = is_moved.then(|| {
            let frame = Action::Fights(Edit::Film(Change::Frame));
            self.icon_button("film-frame", "fullscreen", "Whole attack", frame, true, cx)
                .small()
        });
        let versions = self.version_buttons(context, param, width, cx);
        let corner = row().absolute().top_1().right_1().gap_1();
        let corner = corner.children(versions).children(reset);
        let steps = self.replay_steps((context, param), cx);
        let steps = steps.map(|steps| steps.absolute().top_1().left_2());
        let surface = backdrop(height)
            .id("fights-film")
            .overflow_hidden()
            .cursor_grab()
            .children(picture)
            .children(problem.map(|problem| muted(problem).absolute().bottom_2().left_3()));
        let surface = Self::stage_input(surface, |this| &mut this.fights.film.stage, cx);
        surface.children(steps).child(corner)
    }

    /// When each of the chosen tries hit the player, on a bar that is `length` seconds long.
    fn hit_marks(&self, attack: &Single, length: f32) -> Vec<AnyElement> {
        let tries = self.fights.chosen_tries().into_iter();
        let hits = tries.filter_map(|(during, _)| self.fights.film.map.landed(attack, during));
        let hits = hits.filter(|at| (0. ..=length).contains(at)).enumerate();
        let marks = hits.map(|(nth, at)| {
            let about = format!("Hit you at {at:.2} s");
            single::hit_mark(at / length)
                .id(("film-hit", nth))
                .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
                .into_any_element()
        });
        marks.collect()
    }

    /// Works out what it takes to show an attack, unless that is known.
    fn cut_film(&mut self, motion: &Motion, length: f32, target: Target, cx: &mut Context<Self>) {
        let film = &mut self.fights.film;
        let about = (length, target);
        let before = match film.reel.as_mut().filter(|reel| reel.is_of(motion)) {
            Some(reel) if reel.about == about => return,
            Some(reel) => {
                reel.about = about;
                reel.cut.as_ref().map(|cut| cut.camera)
            }
            None => {
                film.put_in(Reel {
                    id: motion.id,
                    model: Arc::downgrade(&motion.model),
                    animation: Arc::downgrade(&motion.animation),
                    about,
                    cut: None,
                });
                None
            }
        };
        let motion = motion.clone();
        let camera = before.unwrap_or(film.stage.camera);
        cx.spawn(async move |this, cx| {
            let (motion, cut) = cx
                .background_executor()
                .spawn(async move {
                    let cut = Cut::new(&motion, camera, length, target);
                    (motion, cut)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let film = &mut this.fights.film;
                let reel = film.reel.as_ref();
                // Another one can be wanted meanwhile.
                if reel.is_some_and(|reel| reel.is_of(&motion) && reel.about == about) {
                    film.take_cut(cut);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// These marks with the moment that is shown, which can be dragged.
    fn time_bar(
        &self,
        height: f32,
        marks: impl IntoIterator<Item = AnyElement>,
        cx: &Context<Self>,
    ) -> Div {
        let film = &self.fights.film;
        let (id, glyph, tip) = match self.is_film_playing() {
            true => ("film-pause", "pause", "Pause · Space"),
            false => ("film-play", "play", "Play · Space"),
        };
        let play = Action::Fights(Edit::Film(Change::Play));
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let (painted, pressed) = (bounds.clone(), bounds.clone());
        // Not before it's known what is on it.
        let now = film.first_camera().map(|_| film.part());
        let track = div()
            .id("film-time")
            .relative()
            .flex_1()
            .min_w_0()
            .h(dp(height))
            .cursor_pointer()
            .on_prepaint(move |bounds, _, _| painted.set(bounds))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let film = &mut this.fights.film;
                    film.scrub(e.position.x, pressed.get());
                    film.is_scrubbed = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .children(marks)
            .children(now.map(|now| {
                div()
                    .absolute()
                    .left(relative(now))
                    .ml(px(-1.))
                    .top(dp(3.))
                    .w(px(2.))
                    .h(dp(height - 6.))
                    .rounded_full()
                    .bg(TEXT.rgb())
            }));
        let frame = (film.time() * FRAMES).round();
        let time = now.map(|_| format!("{:.2} s", film.time()));
        let time = muted(time.unwrap_or_default())
            .id("film-frame")
            .w(dp(44.))
            .flex_shrink_0()
            .text_right()
            .text_size(dp(12.))
            .tooltip(move |window, cx| {
                Tooltip::new(format!("Frame {frame} · , and . for the next ones")).build(window, cx)
            });
        row()
            .flex_shrink_0()
            .gap_2()
            .child(self.icon_button(id, glyph, tip, play, true, cx).small())
            .child(track)
            .child(time)
            .children((film.is_scrubbed).then(|| time_drag(bounds, cx)))
    }
}

/// Follows the pointer wherever it goes, until the button is let go.
fn time_drag(bar: Rc<Cell<Bounds<Pixels>>>, cx: &Context<Desktop>) -> impl IntoElement + use<> {
    let desktop = cx.entity();
    let paint = move |_: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
        let released = desktop.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase != DispatchPhase::Capture {
                return;
            }
            // It can be let go outside of the window.
            let is_held = event.pressed_button == Some(MouseButton::Left);
            if is_held {
                // What is under the pointer isn't what is dragged.
                cx.stop_propagation();
            }
            desktop.update(cx, |this, cx| {
                let film = &mut this.fights.film;
                film.is_scrubbed &= is_held;
                if film.is_scrubbed {
                    film.scrub(event.position.x, bar.get());
                }
                cx.notify();
            });
        });
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                released.update(cx, |this, cx| {
                    this.fights.film.is_scrubbed = false;
                    cx.notify();
                });
            }
        });
    };
    canvas(|_, _, _| (), paint).absolute().size_0()
}

/// A view with what is below it.
fn framed(view: impl IntoElement) -> Div {
    column().flex_shrink_0().px_3().gap_1().child(view)
}

impl Film {
    fn cut(&self) -> Option<Arc<Cut>> {
        self.reel.as_ref()?.cut.clone()
    }

    /// Goes to the moment of the time bar at `x`, or to its nearest end.
    fn scrub(&mut self, x: Pixels, bar: Bounds<Pixels>) {
        let part = (x - bar.left()) / bar.size.width.max(px(1.));
        self.go_to(part.clamp(0., 1.) * self.length);
    }

    /// The camera that has everything in view. `None` while nothing can be shown.
    fn first_camera(&self) -> Option<Camera> {
        match &self.replay {
            Some(replay) => replay.camera(),
            None => self.cut().map(|cut| cut.camera),
        }
    }

    /// Puts everything in view again.
    fn frame(&mut self) {
        match &self.replay {
            Some(replay) => self.stage.camera = replay.camera().unwrap_or(self.stage.camera),
            None => {
                self.stage.camera = at_first();
                self.reel = None;
            }
        }
    }

    fn picture(&mut self, motion: &Motion, is_playing: bool) -> Option<AnyElement> {
        let color = |color: u32| {
            let [_, r, g, b] = color.to_be_bytes();
            [r, g, b]
        };
        let first = self.first_camera()?;
        let overlay = &mut self.stage.overlay;
        // Something large has more ground around it.
        overlay.floor = (first.distance * GROUND).max(Overlay::default().floor);
        overlay.background = color(SURFACE.get());
        overlay.line = color(BORDER_STRONG.get());
        overlay.accent = color(ACCENT.get());
        overlay.masks.clear();
        overlay
            .masks
            .extend_from_slice(motion.model.parts(&motion.data));
        let pose = match &self.replay {
            Some(replay) => {
                self.stage.hide_active();
                let at = self.at.min(self.length);
                replay.show(at, self.against, &mut self.stage.overlay)?
            }
            None => self.alone(motion)?,
        };
        let picture = self.stage.picture(&motion.model, pose, is_playing);
        Some(picture.into_any_element())
    }

    /// Shows the attack by itself. Returns how the boss stands.
    fn alone(&mut self, motion: &Motion) -> Option<Pose> {
        let cut = self.cut()?;
        let time = self.time();
        let clip = Clip {
            id: Some(motion.id),
            motion: Some(motion.motion),
            animation: Some(motion.animation.clone()),
            // What was shot flies on after the animation.
            time,
        };
        let stage = &mut self.stage;
        // The game's effects would hide the swing.
        let hits = Hits::Of(&cut.hits);
        stage.show_active(&motion.data, &motion.model, &clip, None, hits, cut.target);
        let overlay = &mut stage.overlay;
        for hit in &mut overlay.hitboxes {
            hit.color = HOT;
        }
        if let Some(next) = cut.next(time) {
            overlay.hitboxes.clone_from(next);
        }
        overlay.trail = cut.trail(time);
        Some(Pose {
            bones: Bones::Played(
                Some(motion.animation.clone()),
                time.min(motion.animation.duration),
            ),
            root: Mat4::IDENTITY,
            rest: motion.rest,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Camera, Cut, Film, Reel, Target, after, at_first, height};
    use std::sync::Weak;

    fn reel(id: u64) -> Reel {
        Reel {
            id,
            model: Weak::new(),
            animation: Weak::new(),
            about: (1., Target::USUAL),
            cut: None,
        }
    }

    #[test]
    fn it_starts_over_after_the_end_stayed_for_a_moment() {
        let whole = (0.5, 2.);
        assert_eq!(after(1.9, 0.1, whole), 2.);
        assert_eq!(after(2., 0.1, whole), 2.1);
        assert_eq!(after(2.35, 0.1, whole), 0.5);
    }

    #[test]
    fn stepping_goes_from_frame_to_frame_and_stops_at_the_ends() {
        let mut film = Film {
            length: 0.1,
            at: 0.04,
            is_shown: true,
            ..Film::default()
        };
        // The game's frames are at 0, 0.033, 0.067 and 0.1 s.
        let mut step = |key: &str| {
            assert!(film.key(key, true));
            (film.at * 30.).round() as i32
        };
        assert_eq!([".", ".", "."].map(&mut step), [2, 3, 3]);
        assert_eq!([",", ",", ",", ","].map(&mut step), [2, 1, 0, 0]);
        assert!(film.is_held);
    }

    #[test]
    fn a_moment_that_was_picked_only_stays_in_its_attack() {
        let mut film = Film {
            length: 3.,
            ..Film::default()
        };
        film.put_in(reel(3000));
        film.go_to(2.);
        film.put_in(reel(3001));
        assert_eq!((film.at, film.is_held), (0., false));
        // Someone who stopped it wants the next one to stand still, too.
        film.set_playing(false);
        film.put_in(reel(3002));
        assert_eq!(film.plays, Some(false));
    }

    #[test]
    fn a_camera_that_was_moved_stays_when_the_same_attack_is_worked_out_again() {
        let from = |distance| Camera {
            distance,
            ..at_first()
        };
        let cut = |distance| Cut {
            hits: Vec::new(),
            target: Target::USUAL,
            weapons: Vec::new(),
            sweeps: Vec::new(),
            ground: None,
            camera: from(distance),
        };
        let mut film = Film::default();
        film.put_in(reel(3000));
        film.take_cut(cut(5.));
        film.take_cut(cut(6.));
        assert_eq!(film.camera(), from(6.));
        film.stage.camera = from(2.);
        film.take_cut(cut(7.));
        assert_eq!(film.camera(), from(2.));
    }

    #[test]
    fn a_square_fits_beside_it_and_the_tables_keep_most_of_the_room() {
        let wide = height(580., 800.).unwrap();
        assert!((230. ..250.).contains(&wide), "{wide}");
        assert_eq!(height(1300., 600.), Some(270.));
        assert_eq!(height(3000., 2000.), Some(400.));
        assert_eq!(height(1300., 200.), None);
    }
}
