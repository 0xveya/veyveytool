//! The boss in 3D at the top of the details, doing the attack over and over.
use super::*;
use crate::app::{
    inspector::{Load, Motion},
    stage::{Clip, Hits, Pose, Stage, clip_length},
    viewports::Viewport,
};
use gpui::component::{ElementExt as _, tooltip::Tooltip};
use std::{cell::Cell, rc::Rc, sync::Weak};
use veyveytool_core::fights::attacks::single::Single;
use veyveytool_inspector::{
    Event,
    model::{Animation, Camera, HitShape, Mat4, Model, Trail, Vec3, root_motion},
};
use veyveytool_thumbnails::{HOT, Sweep, sweeps};

/// How wide it is for its height.
const SHAPE: f32 = 4. / 3.;
/// It is at least and at most this high, and never takes more than this share of the room.
const HEIGHT: std::ops::RangeInclusive<f32> = 120. ..=400.;
const SHARE: f32 = 0.45;
/// How much of the width goes into the height. Beside it is room for a square as high.
const PART: f32 = 1. / (SHAPE + 1.);
/// How long the end of the attack stays, in seconds.
const HOLD: f32 = 0.4;
/// How long what a weapon went over stays, and how strong it is at first.
const FADES: f32 = 0.5;
const STRENGTH: f32 = 0.65;
/// How thick a weapon is drawn before it hits, in metres.
const LINE: f32 = 0.05;
/// How many frames of the game are in a second.
const FRAMES: f32 = 30.;
/// How many times as far from the boss as its body and weapon an eruption can be to be in
/// view from the start.
const NEARBY: f32 = 2.;
/// How far the camera looks down at first.
const PITCH: f32 = 0.22;

#[derive(Clone, Copy, Debug)]
pub(in crate::app) enum Change {
    /// Plays or stops.
    Play,
    /// Puts the whole attack in view again.
    Frame,
}

pub(in crate::app) struct Film {
    stage: Stage,
    reel: Option<Reel>,
    /// Seconds into the attack, a bit more than there are while its end stays.
    at: f32,
    length: f32,
    /// When it moved on last. `None` while it doesn't play.
    moved: Option<Instant>,
    /// Whether it should play, once that was chosen.
    plays: Option<bool>,
    /// Whether it stays at a moment that was picked in this attack.
    is_held: bool,
    is_scrubbed: bool,
    is_shown: bool,
}

/// The attack that is shown.
struct Reel {
    id: u64,
    model: Weak<Model>,
    animation: Weak<Animation>,
    /// `None` until it was worked out.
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
    /// From when until when each of them hits, the first one first, with a thin line where
    /// its weapon is. Some weapons are only effects, so the model doesn't have them.
    weapons: Vec<(f32, f32, Vec<HitShape>)>,
    sweeps: Vec<Sweep>,
    /// Has all of it in view.
    camera: Camera,
}

impl Cut {
    /// `camera` looks from the wanted side.
    fn new(motion: &Motion, camera: Camera, length: f32) -> Self {
        let hits = motion.catalog.hits(&motion.data, motion.id);
        let variation = motion.data.enemy.behavior_variation;
        let (model, animation) = (&motion.model, &motion.animation);
        let sweeps = sweeps(model, animation, &hits, variation);
        let weapon = |hit: &Event| {
            let one = std::slice::from_ref(hit);
            let shapes = model
                .active_at(one, Some(animation), hit.start + 0.01, variation, None)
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
            let moved = camera.following(focus - motion.rest).target - camera.target;
            moved * Vec3::new(1., 1., -1.)
        };
        let steps = (length.min(animation.duration) / 0.1) as usize;
        let parts = model.parts(&motion.data);
        let vertices = model
            .rig
            .flver
            .meshes
            .iter()
            .map(|mesh| mesh.vertices.len());
        let nth = (vertices.sum::<usize>() / 500).max(1);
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
            let out = model.active_at(&hits, Some(animation), time, variation, None);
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
        let camera = camera.framing(points, SHAPE);
        Self {
            hits,
            weapons,
            sweeps,
            // Not right up to the edges.
            camera: Camera {
                distance: camera.distance * 1.05,
                ..camera
            },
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

impl Default for Film {
    fn default() -> Self {
        let mut stage = Stage::default();
        stage.camera.pitch = PITCH;
        stage.overlay.rings.clear();
        stage.overlay.front_cone = false;
        stage.corners = Corners::all(px(6.));
        stage.samples = 2;
        Self {
            stage,
            reel: None,
            at: 0.,
            length: 0.,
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

    /// The part of the time that is over.
    pub(super) fn part(&self) -> Option<f32> {
        let is_there = self.is_shown && self.length > 0.;
        is_there.then(|| (self.at / self.length).min(1.))
    }

    fn time(&self) -> f32 {
        self.at.min(self.length)
    }

    fn go_to(&mut self, time: f32) {
        self.at = time.clamp(0., self.length);
        self.is_held = true;
    }

    fn set_playing(&mut self, plays: bool) {
        self.plays = Some(plays);
        self.is_held = false;
    }

    /// Begins with another attack.
    fn put_in(&mut self, reel: Reel) {
        if self.reel.replace(reel).is_some() {
            self.at = 0.;
            self.is_held = false;
        }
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
        self.at = after(self.at, passed, self.length);
    }
}

/// The time in an attack after some more seconds. It starts over after its end stayed for a
/// moment.
fn after(at: f32, passed: f32, length: f32) -> f32 {
    match at + passed {
        at if at > length + HOLD => 0.,
        at => at,
    }
}

/// How high the view is in a pane of this size, if there is room for it.
fn height(width: f32, room: f32) -> Option<f32> {
    let height = (width * PART).min(room * SHARE).min(*HEIGHT.end());
    (height >= *HEIGHT.start()).then_some(height)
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
            Change::Play => film.set_playing(!plays),
            Change::Frame => {
                let first = Film::default().stage.camera;
                film.stage.camera = first;
                film.reel = None;
            }
        }
    }

    /// The attack in 3D over its time bar, which is `length` seconds long if that is known,
    /// in a pane of this width and height.
    pub(super) fn film_view(
        &mut self,
        (context, param): (FeatureContext, u32),
        attack: &Single,
        (width, room): (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let height = height(width, room)?;
        let book = self.fights.book.clone()?;
        let wanted = self.wanted_boss(context, &book)?;
        let view = || {
            let view = div().w_full().h(dp(height)).flex_shrink_0().relative();
            view.rounded(px(6.)).bg(SURFACE.rgb())
        };
        let motion = match self.boss_motion(wanted, param, attack.number, cx)? {
            Load::Ready(motion) => motion,
            Load::Loading => {
                let loading = muted("Loading…").absolute().bottom_2().left_3();
                return Some(framed(view().child(loading)).into_any_element());
            }
            Load::Failed(error) => {
                let problem = muted(format!("No 3D model: {error}"));
                return Some(framed(problem).into_any_element());
            }
        };
        if let Err(elsewhere) = self.claim_view(Viewport::Attack(context.game), window, cx) {
            return Some(framed(view().child(elsewhere)).into_any_element());
        }
        let length = single::length(attack).unwrap_or_else(|| {
            let animations = motion.data.tae.iter().flat_map(|tae| {
                let ours = tae.animations.iter().filter(|one| one.id == motion.id);
                ours.map(|one| one.active_length(tae.flavor))
            });
            clip_length(animations.last(), motion.animation.duration)
        });
        self.cut_film(&motion, length, cx);
        let plays = self.is_film_playing();
        let film = &mut self.fights.film;
        film.length = length;
        film.is_shown = true;
        let Some(cut) = film.reel.as_ref().and_then(|reel| reel.cut.clone()) else {
            return Some(
                framed(view())
                    .child(self.time_bar(attack, cx))
                    .into_any_element(),
            );
        };
        let is_seen = window.is_window_active() || window.is_window_hovered();
        let is_playing = plays && is_seen;
        film.play(is_playing);
        if is_playing {
            window.request_animation_frame();
        }
        let picture = film.picture(&motion, &cut, is_playing);
        let problem = film.stage.error().cloned();
        let is_moved = film.stage.camera != cut.camera;
        let reset = is_moved.then(|| {
            let frame = Action::Fights(Edit::Film(Change::Frame));
            let button =
                self.icon_button("film-frame", "fullscreen", "Whole attack", frame, true, cx);
            div().absolute().top_1().right_1().child(button.small())
        });
        let surface = view()
            .id("fights-film")
            .overflow_hidden()
            .cursor_grab()
            .child(picture)
            .children(problem.map(|problem| muted(problem).absolute().bottom_2().left_3()));
        let surface = Self::stage_input(surface, |this| &mut this.fights.film.stage, cx);
        let view = framed(surface.children(reset)).child(self.time_bar(attack, cx));
        Some(view.into_any_element())
    }

    /// Works out what it takes to show an attack, if it is another one than before.
    fn cut_film(&mut self, motion: &Motion, length: f32, cx: &mut Context<Self>) {
        let film = &mut self.fights.film;
        if film.reel.as_ref().is_some_and(|reel| reel.is_of(motion)) {
            return;
        }
        film.put_in(Reel {
            id: motion.id,
            model: Arc::downgrade(&motion.model),
            animation: Arc::downgrade(&motion.animation),
            cut: None,
        });
        let motion = motion.clone();
        let camera = film.stage.camera;
        cx.spawn(async move |this, cx| {
            let (motion, cut) = cx
                .background_executor()
                .spawn(async move {
                    let cut = Cut::new(&motion, camera, length);
                    (motion, cut)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let film = &mut this.fights.film;
                if let Some(reel) = film.reel.as_mut().filter(|reel| reel.is_of(&motion)) {
                    film.stage.camera = cut.camera;
                    film.stage.overlay.masks = motion.model.parts(&motion.data).to_vec();
                    reel.cut = Some(Arc::new(cut));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// When the attack can hit, and the moment that is shown, which can be dragged.
    fn time_bar(&self, attack: &Single, cx: &Context<Self>) -> Div {
        let film = &self.fights.film;
        let (id, glyph, tip) = match self.is_film_playing() {
            true => ("film-pause", "pause", "Pause · Space"),
            false => ("film-play", "play", "Play · Space"),
        };
        let play = Action::Fights(Edit::Film(Change::Play));
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let (painted, pressed) = (bounds.clone(), bounds.clone());
        let scrub = |this: &mut Self, x: Pixels, bounds: Bounds<Pixels>| {
            let film = &mut this.fights.film;
            let part = (x - bounds.left()) / bounds.size.width.max(px(1.));
            film.go_to(part.clamp(0., 1.) * film.length);
        };
        let now = film.part().unwrap_or(0.);
        let track = div()
            .id("film-time")
            .relative()
            .flex_1()
            .min_w_0()
            .h(dp(24.))
            .cursor_pointer()
            .on_prepaint(move |bounds, _, _| painted.set(bounds))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    scrub(this, e.position.x, pressed.get());
                    this.fights.film.is_scrubbed = true;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(single::time_track())
            .children(single::blow_marks(attack))
            .child(
                div()
                    .absolute()
                    .left(relative(now))
                    .ml(px(-1.))
                    .top(dp(3.))
                    .w(px(2.))
                    .h(dp(18.))
                    .rounded_full()
                    .bg(TEXT.rgb()),
            );
        let frame = (film.time() * FRAMES).round();
        let time = muted(format!("{:.2} s", film.time()))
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
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let film = &mut this.fights.film;
                film.is_scrubbed &= e.pressed_button == Some(MouseButton::Left);
                if film.is_scrubbed {
                    scrub(this, e.position.x, bounds.get());
                    cx.notify();
                }
            }))
    }
}

/// A view with what is below it.
fn framed(view: impl IntoElement) -> Div {
    column().flex_shrink_0().px_3().gap_1().child(view)
}

impl Film {
    fn picture(
        &mut self,
        motion: &Motion,
        cut: &Cut,
        is_playing: bool,
    ) -> impl IntoElement + use<> {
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
        stage.show_active(&motion.data, &motion.model, &clip, None, hits);
        let overlay = &mut stage.overlay;
        for hit in &mut overlay.hitboxes {
            hit.color = HOT;
        }
        if let Some(next) = cut.next(time) {
            overlay.hitboxes.clone_from(next);
        }
        overlay.trail = cut.trail(time);
        let color = |color: u32| {
            let [_, r, g, b] = color.to_be_bytes();
            [r, g, b]
        };
        overlay.background = color(SURFACE.get());
        overlay.line = color(BORDER_STRONG.get());
        overlay.accent = color(ACCENT.get());
        let pose = Pose {
            animation: Some(motion.animation.clone()),
            time: time.min(motion.animation.duration),
            root: Mat4::IDENTITY,
            rest: motion.rest,
        };
        stage.picture(&motion.model, pose, is_playing)
    }
}

#[cfg(test)]
mod tests {
    use super::{Film, Reel, after, height};
    use std::sync::Weak;

    #[test]
    fn it_starts_over_after_the_end_stayed_for_a_moment() {
        assert_eq!(after(1.9, 0.1, 2.), 2.);
        assert_eq!(after(2., 0.1, 2.), 2.1);
        assert_eq!(after(2.35, 0.1, 2.), 0.);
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
        let reel = |id| Reel {
            id,
            model: Weak::new(),
            animation: Weak::new(),
            cut: None,
        };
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
    fn a_square_fits_beside_it_and_the_tables_keep_most_of_the_room() {
        let wide = height(580., 800.).unwrap();
        assert!((230. ..250.).contains(&wide), "{wide}");
        assert_eq!(height(1300., 600.), Some(270.));
        assert_eq!(height(3000., 2000.), Some(400.));
        assert_eq!(height(1300., 200.), None);
    }
}
