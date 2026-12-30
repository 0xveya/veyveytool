//! Where the player was around the boss during an attack, seen from above. The boss looks up.
use super::*;
use gpui::component::{ElementExt as _, tooltip::Tooltip};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Weak,
};
use veyveytool_core::fights::attacks::{
    combos::{Came, Combo, Path},
    replies::During,
    single::{Single, Try},
};
use veyveytool_fights::{
    attacks::IN_THE_AIR, contact::PLAYER, movement, record::Event, uses::attack,
};
use veyveytool_inspector::model::{Mat4, Vec2, Vec3};
use veyveytool_simulation::{
    courses::{Seen, together},
    recorded::{Arena, Marks, Span, Track, Walked, marks},
};

mod ground;
use ground::Until;
pub(super) use ground::{Ground, Print};

const SECOND: f32 = 10_000_000.;
/// How long a hit flashes, in seconds.
const FLASH: f32 = 0.25;
/// Hits come up to this long before the swing that they are from, in seconds.
const EARLY: f32 = 0.08;
/// How large what stands for someone is.
const DOT: f32 = 4.;
/// How far from a dot the pointer still means it.
const NEAR: f32 = 9.;

/// Both during an attack of a replayed combo, seen from where the boss was at a moment of it,
/// or from where it is at each moment.
pub(super) struct Leg {
    pub steps: Vec<Step>,
    pub ground: Option<Arc<Ground>>,
    /// When the player was hit and where.
    pub hits: Vec<(f32, Vec2)>,
    /// When the attack began, and when it was over in seconds.
    pub begun: Ticks,
    pub over: f32,
    /// Whether the replay is about it.
    pub is_it: bool,
    /// Goes from the world to the map, as it is seen from the one moment.
    pub there: Mat4,
}

/// Where both were at a moment, how far to the right and how far ahead in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Step {
    /// In seconds.
    pub at: f32,
    /// The time of the animation of its attack, which goes on once that is over. It isn't quite
    /// as fast as the time.
    pub clock: f32,
    pub boss: Vec2,
    /// Which way it looks.
    pub front: Vec2,
    pub player: Vec2,
}

impl Leg {
    /// Where the player would have been from moment to moment if they had stood to the boss as
    /// in another try, in which the attack ended at `until`. It ends when either attack does.
    fn beside(&self, other: &Track, until: f32) -> Vec<(f32, Vec2)> {
        let is_there = |step: &&Step| step.clock <= until && step.at <= self.over;
        let steps = self.steps.iter().filter(is_there);
        let places = steps.filter_map(|step| {
            let place = other.at(step.clock)?;
            let front = step.front.normalize_or(Vec2::Y);
            let right = Vec2::new(front.y, -front.x);
            Some((step.at, step.boss + right * place.x + front * place.y))
        });
        places.collect()
    }

    /// The time of the animation of its attack at some time.
    fn clock(&self, time: f32) -> f32 {
        let begun = self.steps.iter().rfind(|step| step.at <= time);
        let step = begun.unwrap_or(&self.steps[0]);
        step.clock + time - step.at
    }
}

/// An attack in a fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Attacked {
    /// The number of the fight in the store.
    pub fight: i64,
    /// The place of the use in its story.
    pub place: usize,
    /// When its animation was at 0.
    pub zero: Ticks,
}

/// Where the player was during each attack of a fight, by the place of the use and when the
/// animation was at 0.
type Tracks = HashMap<(usize, Ticks), Track>;

#[derive(Default)]
pub(super) struct Map {
    /// The key of the boss that all of it is about.
    boss: Option<String>,
    /// By the fights.
    tracks: HashMap<i64, Tracks>,
    arena: Arena,
    is_reading: bool,
    /// What is in view, and for what that was worked out.
    view: Option<(ViewOf, View)>,
    /// The try under the pointer.
    hovered: Option<Whose>,
    shown: Rc<RefCell<Shown>>,
}

/// What the tries on the map are of.
#[derive(Clone, PartialEq)]
enum Subject {
    /// The number of an attack.
    Attack(i32),
    Combos(Path),
}

struct ViewOf {
    /// The form of the boss.
    param: u32,
    subject: Subject,
    /// Where that is from.
    lists: Weak<Vec<Attacks>>,
    fights: usize,
    /// Where the ground of the attack by itself is.
    area: Option<[Vec2; 2]>,
}

impl PartialEq for ViewOf {
    fn eq(&self, other: &Self) -> bool {
        let of = |one: &Self| (one.param, one.fights, one.area);
        of(self) == of(other) && self.subject == other.subject && self.lists.ptr_eq(&other.lists)
    }
}

/// The picture of the ground that is shown.
#[derive(Default)]
struct Shown {
    /// What it is of, and the color of what hits.
    of: Option<(Weak<Ground>, Until, u32)>,
    picture: Option<Arc<RenderImage>>,
}

/// The square that is in view.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    middle: Vec2,
    /// How long its sides are, in metres.
    side: f32,
}

impl View {
    const SIDES: std::ops::RangeInclusive<f32> = 8. ..=60.;
    /// What is around everything in it, in metres.
    const AROUND: f32 = 1.;

    /// Has the boss and nearly all of the `places` of the player in view, and the ground as far
    /// as it matters to them.
    fn around(mut places: Vec<Vec2>, ground: Option<[Vec2; 2]>) -> Self {
        /// The share of the places at each side that can be out of it.
        const FAR: usize = 20;
        /// What was shot flies on, but only this many times as far as the player was is shown.
        const BEYOND: f32 = 1.5;
        /// This much of the ground is shown however close they were, in metres.
        const LEAST: f32 = 10.;
        let mut points = vec![Vec2::ZERO];
        if places.is_empty() {
            points.extend(ground.into_iter().flatten());
        } else {
            let few = places.len() / FAR;
            let mut between = |along: fn(&Vec2) -> f32| {
                places.sort_by(|a, b| along(a).total_cmp(&along(b)));
                [few, places.len() - 1 - few].map(|place| along(&places[place]))
            };
            let (across, deep) = (between(|place| place.x), between(|place| place.y));
            points.extend([0, 1].map(|end| Vec2::new(across[end], deep[end])));
            let far = points.iter().map(|place| place.abs().max_element());
            let far = Vec2::splat((far.fold(0., f32::max) * BEYOND).max(LEAST));
            let ground = ground.into_iter().flatten();
            points.extend(ground.map(|corner| corner.clamp(-far, far)));
        }
        Self::holding(points)
    }

    fn holding(points: impl IntoIterator<Item = Vec2>) -> Self {
        let (mut low, mut high) = (Vec2::ZERO, Vec2::ZERO);
        for point in points {
            (low, high) = (low.min(point), high.max(point));
        }
        let side = (high - low).max_element() + 2. * Self::AROUND;
        Self {
            middle: (low + high) / 2.,
            side: side.clamp(*Self::SIDES.start(), *Self::SIDES.end()),
        }
    }

    /// The same with these points in view, too.
    fn with(self, points: impl IntoIterator<Item = Vec2>) -> Self {
        let half = Vec2::splat(self.side / 2. - Self::AROUND);
        let corners = [self.middle - half, self.middle + half];
        Self::holding(corners.into_iter().chain(points))
    }

    /// Where a place is, as shares of the view from its top left corner.
    fn part(&self, place: Vec2) -> Vec2 {
        let part = (place - self.middle) / self.side;
        Vec2::new(0.5 + part.x, 0.5 - part.y)
    }

    /// How far the rings around the boss are apart, in metres.
    fn rings(&self) -> f32 {
        match self.side {
            ..22. => 2.,
            22. ..45. => 5.,
            _ => 10.,
        }
    }
}

/// Whose place a dot is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whose {
    Try(During),
    /// The place of a combo among those that are replayed.
    Combo(usize),
}

/// What stands for a try.
#[derive(Clone, Copy, Debug)]
struct Dot {
    whose: Whose,
    place: Vec2,
    kind: Kind,
}

/// An attack in one of the tries.
#[derive(Clone, Copy)]
struct Passing {
    attacked: Attacked,
    /// When it hit the player first.
    hit: Option<Ticks>,
    /// When it doesn't matter anymore, in seconds of its animation.
    over: f32,
}

impl Passing {
    fn of_try(attack: &Single, during: During) -> Self {
        let one = attack.during(during);
        Self {
            attacked: one.into(),
            hit: one.landed,
            over: one.seconds(one.over),
        }
    }

    /// The one in a combo, which goes on after it.
    fn of_combo(combo: &Combo, came: &Came) -> Self {
        Self {
            attacked: Attacked {
                fight: combo.fight,
                place: combo.place,
                zero: came.zero,
            },
            hit: came.hit,
            over: f32::INFINITY,
        }
    }
}

impl From<&Try> for Attacked {
    fn from(one: &Try) -> Self {
        Self {
            fight: one.fight,
            place: one.place,
            zero: one.zero,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// It won't hit them.
    Missed,
    WillHit,
    /// It hit them there this many seconds ago.
    Hit(f32),
}

/// What there is on the map besides the ground.
#[derive(Default)]
struct Drawing {
    dots: Vec<Dot>,
    /// Both during an attack that is replayed.
    leg: Option<Vec<Step>>,
    /// The way of the player in a try that is compared with it.
    other: Vec<(f32, Vec2)>,
    /// Both if the boss had done another version of the attack.
    version: Vec<Step>,
    /// When it is.
    now: f32,
    hits: Vec<(f32, Vec2)>,
    /// Hits that are longer ago than this are from an earlier swing.
    recent: f32,
}

/// Paints on a map that is at `bounds`.
struct Brush<'a> {
    view: View,
    bounds: Bounds<Pixels>,
    window: &'a mut Window,
}

impl Brush<'_> {
    fn at(&self, place: Vec2) -> Point<Pixels> {
        let part = self.view.part(place);
        let size = self.bounds.size;
        self.bounds.origin + point(size.width * part.x, size.height * part.y)
    }

    fn circle(&mut self, middle: Vec2, radius: Pixels, fill: Rgba, line: (Pixels, Rgba)) {
        let corner = self.at(middle) - point(radius, radius);
        let bounds = Bounds::new(corner, size(radius * 2., radius * 2.));
        let (width, color) = line;
        self.window
            .paint_quad(quad(bounds, radius, fill, width, color, BorderStyle::Solid));
    }

    fn lines(&mut self, lines: &[&[Point<Pixels>]], width: Pixels, color: Rgba) {
        let mut path = PathBuilder::stroke(width);
        for line in lines.iter().filter(|line| line.len() > 1) {
            path.move_to(line[0]);
            for end in &line[1..] {
                path.line_to(*end);
            }
        }
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn way(&mut self, places: impl Iterator<Item = Vec2>, color: Rgba) {
        /// What is closer together looks the same.
        const APART: f32 = 1.5;
        let mut line: Vec<Point<Pixels>> = Vec::new();
        for place in places {
            let at = self.at(place);
            let is_far = |last: &Point<Pixels>| (at - *last).magnitude() >= f64::from(APART);
            if line.last().is_none_or(is_far) {
                line.push(at);
            }
        }
        if line.len() > 1 {
            self.lines(&[&line], dp(2.), color);
        }
    }

    /// A way with when they were where, in one color and the last of it until `now` in another.
    fn passed(&mut self, way: &[(f32, Vec2)], now: f32, (faint, strong): (Rgba, Rgba)) {
        /// Of a long attack, all until then would be a tangle.
        const LAST: f32 = 1.;
        self.way(way.iter().map(|(_, place)| *place), faint);
        let last = way.iter().filter(|(at, _)| (now - LAST..=now).contains(at));
        self.way(last.map(|(_, place)| *place), strong);
    }

    fn cross(&mut self, place: Vec2, ago: f32, is_recent: bool) {
        let color = BAD.alpha(if is_recent { 0xff } else { 0x60 });
        if ago < FLASH {
            let part = ago / FLASH;
            let strength = ((1. - part) * 255.) as u8;
            let line = (dp(1.5), BAD.alpha(strength));
            let clear = BAD.alpha(0);
            self.circle(place, dp(6. + 10. * part), clear, line);
        }
        let (at, long) = (self.at(place), dp(DOT));
        let corner = |x: f32, y: f32| at + point(long * x, long * y);
        let one = [corner(-1., -1.), corner(1., 1.)];
        let other = [corner(-1., 1.), corner(1., -1.)];
        self.lines(&[&one, &other], dp(2.), color);
    }

    /// The boss, which looks to the `front`.
    fn arrow(&mut self, place: Vec2, front: Vec2, color: Rgba) {
        let at = self.at(place);
        let front = front.normalize_or(Vec2::Y);
        let corner = |right: f32, ahead: f32| {
            let way = front * ahead + Vec2::new(front.y, -front.x) * right;
            at + point(dp(way.x), dp(-way.y))
        };
        let mut path = PathBuilder::fill();
        path.move_to(corner(0., 10.));
        path.line_to(corner(7., -7.));
        path.line_to(corner(0., -3.));
        path.line_to(corner(-7., -7.));
        path.close();
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn rings(&mut self) {
        let apart = self.view.rings();
        let metre = self.bounds.size.width / self.view.side;
        for radius in rings(&self.view) {
            let line = (px(1.), BORDER_STRONG.alpha(0x90));
            let clear = BORDER_STRONG.alpha(0);
            self.circle(Vec2::ZERO, metre * radius * apart, clear, line);
        }
    }

    fn ground(&mut self, ground: &Arc<Ground>, until: &Until, shown: &mut Shown) {
        let of = Arc::downgrade(ground);
        let color = ATTACK.get();
        let is_there = |(other, shown, was): &(Weak<Ground>, Until, u32)| {
            other.ptr_eq(&of) && shown == until && *was == color
        };
        if !shown.of.as_ref().is_some_and(is_there) {
            let picture = ground.picture(until, color);
            if let Some(old) = std::mem::replace(&mut shown.picture, picture) {
                let _ = self.window.drop_image(old);
            }
            shown.of = Some((of, until.clone(), color));
        }
        if let Some(picture) = &shown.picture {
            let [low, high] = ground.area();
            let corner = self.at(Vec2::new(low.x, high.y));
            let bounds = Bounds::from_corners(corner, self.at(Vec2::new(high.x, low.y)));
            // Its outermost cells are empty. At its very edge the pictures that are beside it on
            // the graphics card would shine through.
            let edge = bounds.size.width / ground.across() as f32;
            let mask = ContentMask {
                bounds: bounds.inset(edge),
            };
            self.window.with_content_mask(Some(mask), |window| {
                let corners = Corners::default();
                let _ = window.paint_image(bounds, bounds, corners, picture.clone(), 0, false);
            });
        }
    }

    fn drawing(&mut self, drawing: &Drawing, hovered: Option<Whose>) {
        // What hits is over the others.
        let misses = |dot: &&Dot| dot.kind == Kind::Missed;
        let mut dots = drawing.dots.iter();
        for dot in dots.clone().filter(misses) {
            let none = (px(0.), rgba(0));
            self.circle(dot.place, dp(DOT), TEXT.alpha(0x90), none);
        }
        for dot in dots.clone().filter(|dot| !misses(dot)) {
            match dot.kind {
                Kind::Hit(ago) => self.cross(dot.place, ago, ago <= drawing.recent),
                _ => {
                    let line = (dp(1.5), BAD.rgb());
                    self.circle(dot.place, dp(DOT), BAD.alpha(0), line);
                }
            }
        }
        let player = ACCENT.get();
        let strong = |color: u32| rgba((color << 8) | 0xff);
        if let Some(leg) = &drawing.leg {
            let now = drawing.now;
            let boss: Vec<_> = leg.iter().map(|step| (step.at, step.boss)).collect();
            let own: Vec<_> = leg.iter().map(|step| (step.at, step.player)).collect();
            let faint = rgba((player << 8) | 0x40);
            let mut version = drawing.version.iter();
            let other: Vec<_> = version.clone().map(|step| (step.at, step.boss)).collect();
            self.passed(&other, now, (INFO.alpha(0x40), INFO.alpha(0xc0)));
            self.passed(&boss, now, (TEXT.alpha(0x30), TEXT.alpha(0xb0)));
            self.passed(&drawing.other, now, (GOOD.alpha(0x40), GOOD.rgb()));
            self.passed(&own, now, (faint, strong(player)));
            let step = leg.iter().rfind(|step| step.at <= now);
            if let Some(step) = step.or(leg.first()) {
                // It is only there during the attack.
                let is_there = drawing.version.last().is_some_and(|last| now <= last.at);
                let other = version.rfind(|step| step.at <= now);
                if let Some(other) = other.filter(|_| is_there) {
                    self.arrow(other.boss, other.front, INFO.rgb());
                }
                self.arrow(step.boss, step.front, TEXT.rgb());
                let line = (dp(1.), BG.rgb());
                let other = drawing.other.iter().rfind(|(at, _)| *at <= now);
                if let Some((_, place)) = other {
                    // It shows around the player, too.
                    self.circle(*place, dp(DOT + 3.), GOOD.rgb(), line);
                }
                self.circle(step.player, dp(DOT + 1.), strong(player), line);
            }
        } else {
            self.arrow(Vec2::ZERO, Vec2::Y, TEXT.rgb());
        }
        for (ago, place) in &drawing.hits {
            self.cross(*place, *ago, *ago <= drawing.recent);
        }
        if let Some(dot) = dots.find(|dot| Some(dot.whose) == hovered) {
            let line = (dp(1.5), TEXT.rgb());
            self.circle(dot.place, dp(DOT + 3.), TEXT.alpha(0), line);
        }
    }
}

/// The rings that can be in view, by their numbers.
fn rings(view: &View) -> impl Iterator<Item = f32> + use<> {
    let far = view.middle.abs() + view.side / 2.;
    let count = (far.length() / view.rings()) as usize;
    (1..=count).map(|ring| ring as f32)
}

/// What a movement file tells.
#[derive(Default)]
struct Went {
    tracks: Tracks,
    walked: Walked,
    marks: Marks,
}

/// Where the player was in every attack of a fight, whose movement file this is.
fn went(entry: &Entry, file: &std::path::Path) -> anyhow::Result<Went> {
    let bytes = std::fs::read(file).with_context(|| format!("Read {}", file.display()))?;
    let movement = movement::read(&bytes)?;
    // A grab touches them long before it does any damage.
    let touches = entry.story.events.iter().filter(
        |timed| matches!(&timed.event, Event::Contact(contact) if contact.victim == PLAYER),
    );
    let hits: Vec<Ticks> = touches.map(|timed| timed.at).collect();
    let mut frames: HashMap<u32, Vec<Seen>> = HashMap::new();
    let mut went = Went::default();
    for (place, one) in entry.story.uses.iter().enumerate() {
        let frames = frames.entry(one.thing);
        let frames = frames.or_insert_with(|| {
            let frames = together(&movement, one.thing);
            let places = frames.iter().map(|seen| seen.player.place);
            places.for_each(|place| went.walked.add(place));
            let mut bosses = entry.story.bosses();
            if let Some((_, param)) = bosses.find(|(thing, _)| *thing == one.thing) {
                went.marks.extend(marks(&frames, param, one.at));
            }
            frames
        });
        let attacks = one.animations.iter();
        for played in attacks.filter(|played| attack(played.id).is_some()) {
            let until = one.over(played);
            let span = Span {
                animation: played.id as u32,
                from: played.at,
                until,
                // Something that was shot can still fly.
                over: until + IN_THE_AIR,
            };
            if let Some(track) = Track::new(frames, span, &hits) {
                went.tracks.insert((place, played.zero()), track);
            }
        }
    }
    Ok(went)
}

impl Map {
    /// Where the player was during an attack.
    pub(super) fn track(&self, one: Attacked) -> Option<&Track> {
        let fight = self.tracks.get(&one.fight)?;
        fight.get(&(one.place, one.zero))
    }

    /// Whether the player was close to a place of a fight, in that or any other one.
    pub(super) fn was_near(&self, fight: i64, place: Vec3) -> bool {
        self.arena.is_near(fight, place)
    }

    /// In how many fights it is known where the player was.
    pub(super) fn fights(&self) -> usize {
        self.tracks.len()
    }

    /// Where the player was in a try at some time of the attack. `None` when that isn't known
    /// or nothing of it can hit anymore.
    fn dot(&self, whose: Whose, one: Passing, time: f32) -> Option<Dot> {
        let track = self.track(one.attacked)?;
        let hit = one.hit.and_then(|at| track.hit(at));
        let (place, kind) = match hit {
            Some((at, place)) if time >= at => (place, Kind::Hit(time - at)),
            Some(_) => (track.at(time)?, Kind::WillHit),
            None if time > one.over => return None,
            None => (track.at(time)?, Kind::Missed),
        };
        Some(Dot { whose, place, kind })
    }

    /// The time of the animation at which a try hit the player.
    pub(super) fn landed(&self, attack: &Single, during: During) -> Option<f32> {
        let one = attack.during(during);
        let at = one.landed?;
        let track = self.track(one.into());
        let hit = track.and_then(|track| track.hit(at));
        Some(hit.map_or_else(|| one.seconds(at), |(time, _)| time))
    }

    /// Where the player was in a try each time that its attack can hit.
    fn at_blows(&self, attack: &Single, one: Passing) -> impl Iterator<Item = Vec2> {
        let blows = attack.blows.iter().filter_map(|blow| blow.when.first());
        let dots = blows.filter_map(move |(from, _)| {
            let whose = Whose::Try(During::Try(0));
            self.dot(whose, one, *from)
        });
        dots.map(|dot| dot.place)
    }

    /// Has all that there is about something in view, whatever is chosen of it. `places` has
    /// where the player was when it could hit them.
    fn view(
        &mut self,
        of: ViewOf,
        ground: Option<[Vec2; 2]>,
        places: impl FnOnce(&Self) -> Vec<Vec2>,
    ) -> View {
        if let Some((_, view)) = self.view.as_ref().filter(|(last, _)| *last == of) {
            return *view;
        }
        let view = View::around(places(self), ground);
        let is_same = (self.view.as_ref()).is_some_and(|(last, _)| last.subject == of.subject);
        if !is_same {
            self.hovered = None;
        }
        self.view = Some((of, view));
        view
    }
}

/// All that a map shows.
struct Shows {
    view: View,
    drawing: Drawing,
    ground: Option<Arc<Ground>>,
}

impl Desktop {
    /// Reads where the player was in the fights in which that isn't known yet. Called while the
    /// page is drawn.
    fn read_tracks(&mut self, cx: &mut Context<Self>) {
        let Some(book) = self.fights.book.as_ref() else {
            return;
        };
        let boss = book.boss.as_ref().map(|boss| boss.key.clone());
        let map = &mut self.fights.film.map;
        if map.boss != boss {
            // Those against another boss aren't needed anymore.
            *map = Map {
                boss: boss.clone(),
                shown: map.shown.clone(),
                ..Map::default()
            };
        }
        if map.is_reading {
            return;
        }
        let wanted = book.entries.iter().filter(|entry| entry.movement.is_some());
        let wanted = wanted.filter(|entry| !map.tracks.contains_key(&entry.id));
        let wanted: Vec<Entry> = wanted.cloned().collect();
        if wanted.is_empty() {
            return;
        }
        let Ok(Some(fights)) = store(self.mock.is_some()) else {
            return;
        };
        map.is_reading = true;
        cx.spawn(async move |this, cx| {
            let work = cx.background_executor().spawn(async move {
                let read = wanted.iter().map(|entry| {
                    let file = fights.movement_path(entry.id, entry.began_at);
                    // One that can't be read has no dots.
                    (entry.id, went(entry, &file).unwrap_or_default())
                });
                read.collect::<Vec<_>>()
            });
            let read = work.await;
            let _ = this.update(cx, |this, cx| {
                let map = &mut this.fights.film.map;
                // Another boss was chosen meanwhile.
                if map.boss != boss {
                    return;
                }
                for (fight, went) in read {
                    map.arena.add(fight, &went.marks, &went.walked);
                    map.tracks.insert(fight, went.tracks);
                }
                map.is_reading = false;
                cx.notify();
                cx.refresh_windows();
            });
        })
        .detach();
    }

    /// The map beside the 3D, as high as that, at some time of the attack or the replay.
    /// `ground` is what the attack by itself goes over.
    pub(super) fn attack_map(
        &mut self,
        param: u32,
        attack: &Single,
        (height, time): (f32, f32),
        ground: Option<Arc<Ground>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.read_tracks(cx);
        let lists = self.fights.lists.as_ref();
        let lists = lists.map_or_else(Weak::new, Arc::downgrade);
        let tries = match self.fights.film.replay {
            Some(_) => Vec::new(),
            None => self.fights.chosen_tries(),
        };
        let film = &mut self.fights.film;
        let area = ground.as_deref().map(Ground::area);
        let of = ViewOf {
            param,
            subject: Subject::Attack(attack.number),
            lists,
            fights: film.map.tracks.len(),
            area,
        };
        let mut view = film.map.view(of, area, |map| {
            let tries = (0..attack.tries.len()).map(During::Try);
            let tries = tries.map(|during| Passing::of_try(attack, during));
            tries.flat_map(|one| map.at_blows(attack, one)).collect()
        });
        let mut drawing = Drawing::default();
        let ground = match &film.replay {
            Some(replay) => {
                let legs = replay.legs();
                if let Some(it) = legs.iter().find(|leg| leg.is_it) {
                    view = view.with(it.steps.iter().map(|step| step.player));
                    if let Some(version) = film.beside() {
                        drawing.version.clone_from(&version.steps);
                        view = view.with(version.steps.iter().map(|step| step.boss));
                    } else if let Some(other) = replay.other()
                        && let Some(track) = film.map.track(other.attacked)
                    {
                        drawing.other = it.beside(track, other.until);
                        view = view.with(drawing.other.iter().map(|(_, place)| *place));
                    }
                }
                let later = legs.partition_point(|leg| leg.steps[0].at <= time);
                legs.get(later.saturating_sub(1)).and_then(|leg| {
                    if !leg.is_it {
                        drawing.other.clear();
                        drawing.version.clear();
                    }
                    drawing.now = time;
                    drawing.leg = Some(leg.steps.clone());
                    let hits = leg.hits.iter().filter(|(at, _)| *at <= time);
                    drawing.hits = hits.map(|(at, place)| (time - at, *place)).collect();
                    leg.ground.clone()
                })
            }
            None => {
                let dots = tries.iter().filter_map(|&(during, _)| {
                    let one = Passing::of_try(attack, during);
                    film.map.dot(Whose::Try(during), one, time)
                });
                drawing.dots = dots.collect();
                ground
            }
        };
        let compared = self.compared_steps(height, cx);
        let shows = Shows {
            view,
            drawing,
            ground,
        };
        self.drawn_map((height, time), shows, compared, cx)
    }

    /// The map beside combos that are replayed, at some time of the shown one. It is seen from
    /// where the boss is then, with where the player was in all of them.
    pub(super) fn combos_map(
        &mut self,
        list: &Attacks,
        (height, time): (f32, f32),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.read_tracks(cx);
        let combos = &list.combos;
        let film = &mut self.fights.film;
        let mut shows = Shows {
            view: View::holding([]),
            drawing: Drawing::default(),
            ground: None,
        };
        let shown = film.combos.as_ref().zip(film.replay.as_ref());
        let shown = shown.and_then(|(played, replay)| Some((played, replay, replay.played()?)));
        if let Some((played, replay, (place, recap))) = shown {
            let all: Vec<(&Combo, &[Came])> = played.attacks(combos).collect();
            let own = all[place].1;
            let second = |at: Ticks| (at as f64 - recap.from as f64) as f32 / SECOND;
            let begun = own.partition_point(|came| second(came.at) <= time);
            // What is before the first one belongs to it, and so does all after the last one.
            let nth = begun.saturating_sub(1);
            let legs = || replay.legs().iter();
            let leg = legs().rfind(|leg| second(leg.begun) <= time);
            let leg = leg.or(legs().next());
            let ours = legs().filter(|leg| leg.is_it);
            let areas = ours
                .clone()
                .filter_map(|leg| Some(leg.ground.as_ref()?.area()));
            let area = areas.reduce(|[low, high], [other_low, other_high]| {
                [low.min(other_low), high.max(other_high)]
            });
            let of = ViewOf {
                param: list.param,
                subject: Subject::Combos(played.path.clone()),
                lists: (self.fights.lists.as_ref()).map_or_else(Weak::new, Arc::downgrade),
                fights: film.map.tracks.len(),
                area: None,
            };
            let view = film.map.view(of, area, |map| {
                let all = all.iter().flat_map(|(combo, attacks)| {
                    let passing = |came| (came, Passing::of_combo(combo, came));
                    attacks.iter().map(passing)
                });
                let places = all.flat_map(|(came, one)| {
                    let mut singles = list.singles.attacks.iter();
                    let single = singles.find(|single| single.number == came.number);
                    single.map(|single| map.at_blows(single, one).collect::<Vec<_>>())
                });
                places.flatten().collect()
            });
            let own_places = ours.flat_map(|leg| leg.steps.iter().map(|step| step.player));
            shows.view = view.with(own_places);
            if let Some(came) = own.get(nth) {
                let own = legs().find(|leg| leg.begun == came.at);
                let time = own.map_or(time - second(came.zero), |leg| leg.clock(time));
                let time = time.max(0.);
                let others = all.iter().enumerate().filter(|(other, _)| *other != place);
                let dots = others.filter_map(|(other, (combo, attacks))| {
                    let one = Passing::of_combo(combo, attacks.get(nth)?);
                    film.map.dot(Whose::Combo(other), one, time)
                });
                shows.drawing.dots = dots.collect();
            }
            if let Some(leg) = leg {
                shows.drawing.now = time;
                shows.drawing.leg = Some(leg.steps.clone());
                let hits = leg.hits.iter().filter(|(at, _)| *at <= time);
                shows.drawing.hits = hits.map(|(at, place)| (time - at, *place)).collect();
                shows.ground.clone_from(&leg.ground);
            }
        }
        self.drawn_map((height, time), shows, None, cx)
    }

    /// The fight that the try under the pointer is from, and when it was.
    fn hovered_try(&self, whose: Whose) -> Option<String> {
        let film = &self.fights.film;
        let (fight, zero) = match whose {
            Whose::Try(during) => {
                let one = self.fights.single()?.during(during);
                (one.fight, one.zero)
            }
            Whose::Combo(nth) => {
                let (played, combos) = film.combos.as_ref().zip(self.fights.form())?;
                let (combo, attacks) = played.attacks(&combos.combos).nth(nth)?;
                (combo.fight, attacks.first()?.zero)
            }
        };
        self.fights.when_in(fight, zero)
    }

    /// A map as high as the 3D beside it, at some time of what that shows. `compared` is over
    /// its top.
    fn drawn_map(
        &self,
        (height, time): (f32, f32),
        shows: Shows,
        compared: Option<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let Shows {
            view,
            mut drawing,
            ground,
        } = shows;
        let ground = ground.and_then(|ground| {
            let until = ground.until(time)?;
            Some((ground, until))
        });
        // What hit before that swing has nothing to do with it.
        let begun = ground.as_ref().map(|(ground, until)| ground.begun(until));
        drawing.recent = begun.map_or(f32::INFINITY, |begun| time - begun + EARLY);
        let hovered = self.fights.film.map.hovered;
        let hovered = hovered.filter(|one| drawing.dots.iter().any(|dot| dot.whose == *one));
        let about = hovered.and_then(|whose| self.hovered_try(whose));
        let places = drawing.dots.iter().map(|dot| (dot.whose, dot.place));
        let places: Vec<(Whose, Vec2)> = places.collect();
        // What is below it can still be made out.
        let compared = compared.map(|steps| {
            let steps = steps.absolute().top_1().left_0();
            steps.bg(SURFACE.alpha(0xb0)).rounded(px(4.))
        });
        // Labels of rings would be under it or the edge.
        let top = if compared.is_some() { 48. } else { 15. };
        let shown = self.fights.film.map.shown.clone();
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let painted = bounds.clone();
        let labels = rings(&view).filter_map(|ring| {
            let far = ring * view.rings();
            let part = view.part(Vec2::new(0., far));
            let label = muted(format!("{far} m")).text_size(dp(10.));
            let label = label
                .absolute()
                .left(relative(part.x))
                .top(relative(part.y));
            // Right above the ring.
            (part.y * height > top).then(|| label.ml(dp(4.)).mt(dp(-15.)))
        });
        div()
            .id("fights-map")
            .relative()
            .size(dp(height))
            .flex_shrink_0()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(SURFACE.rgb())
            .on_prepaint(move |bounds, _, _| painted.set(bounds))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let mut brush = Brush {
                            view,
                            bounds,
                            window,
                        };
                        if let Some((ground, until)) = &ground {
                            brush.ground(ground, until, &mut shown.borrow_mut());
                        }
                        brush.rings();
                        brush.drawing(&drawing, hovered);
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(labels)
            .children(compared)
            .when_some(hovered.zip(about), |s, (whose, about)| {
                s.cursor_pointer()
                    .tooltip(move |window, cx| Tooltip::new(about.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let change = match whose {
                            Whose::Try(during) => film::Change::ReplayFrom(during),
                            Whose::Combo(nth) => film::Change::GoTo(nth),
                        };
                        this.action(Action::Fights(Edit::Film(change)), window, cx);
                    }))
            })
            .on_hover(cx.listener(|this, is_inside: &bool, _, cx| {
                if !is_inside && this.fights.film.map.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                let bounds = bounds.get();
                let away = |place: Vec2| {
                    let part = view.part(place);
                    let at = point(bounds.size.width * part.x, bounds.size.height * part.y);
                    (e.position - bounds.origin - at).magnitude() as f32
                };
                let near = places.iter().map(|(whose, place)| (*whose, away(*place)));
                let near = near.filter(|(_, away)| *away <= f32::from(dp(NEAR)));
                let nearest = near.min_by(|a, b| a.1.total_cmp(&b.1));
                let nearest = nearest.map(|(whose, _)| whose);
                let map = &mut this.fights.film.map;
                if map.hovered != nearest {
                    map.hovered = nearest;
                    cx.notify();
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{Leg, Step, View};
    use veyveytool_inspector::model::{Mat4, Vec2, Vec3};
    use veyveytool_simulation::{
        courses::Seen,
        recorded::{Span, Track},
        swings::Figure,
    };

    #[test]
    fn someone_in_another_try_stands_to_the_boss_as_they_did_there() {
        const ATTACK: u32 = 3000;
        // 2 m to the right of where the boss looks and 3 m ahead.
        let frames = [0., 0.5].map(|time| Seen {
            at: (time * 10_000_000.) as u64,
            boss: Figure {
                animation: ATTACK,
                time,
                ..Figure::default()
            },
            player: Figure {
                place: Vec3::new(2., 0., 3.),
                ..Figure::default()
            },
            moved: Vec3::ZERO,
        });
        let span = Span {
            animation: ATTACK,
            from: 0,
            until: 9_000_000,
            over: 9_000_000,
        };
        let other = Track::new(&frames, span, &[]).unwrap();
        // Here it stands somewhere else and looks to the right of the map.
        let steps = [(9., -0.2), (9.1, -0.05), (9.2, 0.3), (9.3, 0.4)].map(|(at, clock)| Step {
            at,
            clock,
            boss: Vec2::new(1., 1.),
            front: Vec2::X,
            player: Vec2::ZERO,
        });
        let mut leg = Leg {
            steps: steps.to_vec(),
            ground: None,
            hits: Vec::new(),
            begun: 0,
            over: 9.9,
            is_it: true,
            there: Mat4::IDENTITY,
        };
        let beside = leg.beside(&other, 0.35);
        let times: Vec<f32> = beside.iter().map(|(at, _)| *at).collect();
        // Up to 0.1 s before its first frame it is taken for that.
        assert_eq!(times, [9.1, 9.2]);
        let is_there = |place: &Vec2| place.distance(Vec2::new(4., -1.)) < 1e-4;
        assert!(
            beside.iter().all(|(_, place)| is_there(place)),
            "{beside:?}"
        );
        // The boss does something else from then on.
        leg.over = 9.15;
        assert_eq!(leg.beside(&other, 0.35).len(), 1);
    }

    #[test]
    fn what_is_to_the_right_and_ahead_is_right_and_up() {
        let view = View::holding([Vec2::new(-4., -4.), Vec2::new(4., 14.)]);
        // 18 m high with a metre around it.
        assert_eq!((view.middle, view.side), (Vec2::new(0., 5.), 20.));
        assert_eq!(view.part(Vec2::ZERO), Vec2::new(0.5, 0.75));
        assert_eq!(view.part(Vec2::new(5., 10.)), Vec2::new(0.75, 0.25));
    }

    #[test]
    fn a_few_who_were_far_away_dont_make_everything_small() {
        let near = (0..38).map(|nth| Vec2::new(nth as f32 / 10., 5.));
        let far = [Vec2::new(80., 5.), Vec2::new(1., 90.)];
        let places: Vec<Vec2> = near.chain(far).collect();
        let view = View::around(places.clone(), None);
        assert_eq!(view.side, 8., "the least that is shown");
        let is_shown = |view: &View, place| {
            let part = view.part(place);
            part.max_element() < 1. && part.min_element() > 0.
        };
        assert!(places[..38].iter().all(|place| is_shown(&view, *place)));
        // The one that is replayed has to be there.
        let away = Vec2::new(-20., 5.);
        assert!(!is_shown(&view, away) && is_shown(&view.with([away]), away));
        // Maliketh's blades fly on for 50 m, but a tail that goes 8 m back can matter.
        let ground = [Vec2::new(-2., -8.), Vec2::new(2., 50.)];
        let view = View::around(places, Some(ground));
        assert!(is_shown(&view, Vec2::new(0., -8.)) && view.side < 25.);
    }
}
