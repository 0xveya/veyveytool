//! Pictures of emotes on screen, and when they move.
//!
//! Drawing one is all it takes: that loads it, at the size it's drawn at, and
//! what isn't drawn anymore is let go. The ones that move share one clock. It
//! only runs while a window with some of them is in front and was used lately,
//! so an app that's hidden or left alone does nothing.
use gpui_kit::*;
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};
use veyveytool_avif::{Avif, Frame, Frames, Reel};
use veyveytool_emotes::Shelf;
use veyveytool_icons::PictureId;

/// How long emotes go on after the last key or movement of the mouse.
const REST_AFTER: Duration = Duration::from_secs(15);
/// The least time between two drawings, whatever an emote asks for.
const STEP: Duration = Duration::from_millis(33);
/// How long to wait for room to start another animation.
const RETRY: Duration = Duration::from_secs(1);
/// How long what's needed to play is kept once the clock stops.
const KEEP: Duration = Duration::from_secs(30);
/// How many frames a long animation is decoded ahead.
const AHEAD: usize = 6;
/// An animation is kept whole if its frames take no more than this, as that's
/// less than its decoder needs.
const WHOLE: usize = 1 << 20;
/// What a decoder needs, about, unless the picture is large.
const DECODER: usize = 1600 << 10;
/// The most all that move may take. More of them stand still.
const ROOM_TO_PLAY: usize = 48 << 20;
/// The most the files and first frames may take that aren't in sight.
const ROOM: usize = 32 << 20;

/// Where a picture is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Key {
    /// On the shelf, as something has it as its icon.
    Kept(PictureId),
    /// Handed over with [`Pictures::put`], as a result of a search.
    Found(PictureId),
}

type Shown = Arc<RenderImage>;

/// What gets a moving picture its next frames.
enum Supply {
    /// Nothing yet, or it has every frame.
    None,
    Working,
    Ready(Box<Frames>),
    /// The file is damaged after all.
    Broken,
}

struct Moving {
    avif: Avif,
    reel: Reel<Shown>,
    supply: Supply,
    /// How high the frames are decoded.
    height: u32,
    /// How many bytes a frame takes.
    frame: usize,
    /// How many bytes its decoder takes.
    decoder: usize,
}

impl Moving {
    /// What it takes to play it.
    fn playing(&self) -> usize {
        let whole = self.avif.count() * self.frame;
        if self.reel.is_whole() {
            whole
        } else if whole <= WHOLE {
            // While the loop fills, both its decoder and the frames are live.
            self.decoder + whole
        } else {
            self.decoder + (AHEAD + AHEAD / 2) * self.frame
        }
    }

    /// When the clock should next check on this animation.
    fn wake_at(&self, now: Instant) -> Instant {
        match (self.reel.due(), &self.supply) {
            (Some(due), _) if self.reel.ahead() > 0 => due,
            (_, Supply::Working) => now + STEP,
            // It can't move, or there's no room for it now.
            _ => now + RETRY,
        }
    }

    /// Stands still, and gives back the frames that aren't shown.
    fn unload(&mut self) -> Vec<Shown> {
        if matches!(self.supply, Supply::Ready(_)) {
            self.supply = Supply::None;
        }
        self.reel.unload()
    }

    fn is_loaded(&self) -> bool {
        self.reel.is_whole() || !matches!(self.supply, Supply::None | Supply::Broken)
    }
}

enum State {
    Loading,
    Failed,
    Ready(Moving),
}

struct Slot {
    state: State,
    /// How high it was asked for, in the pixels of the screen.
    height: u32,
    /// When it was drawn last.
    drawn: Instant,
    /// Windows that painted this picture, marked again on each draw.
    windows: Vec<(AnyWindowHandle, bool)>,
}

impl Slot {
    fn new(height: u32) -> Self {
        Self {
            state: State::Loading,
            height,
            drawn: Instant::now(),
            windows: Vec::new(),
        }
    }

    fn painted(&mut self, handle: AnyWindowHandle) {
        self.drawn = Instant::now();
        if let Some((_, painted)) = self.windows.iter_mut().find(|(w, _)| *w == handle) {
            *painted = true;
        } else {
            self.windows.push((handle, true));
        }
    }

    fn moving(&mut self) -> Option<&mut Moving> {
        match &mut self.state {
            State::Ready(picture) => Some(picture),
            State::Loading | State::Failed => None,
        }
    }

    fn bytes(&self) -> usize {
        match &self.state {
            State::Ready(picture) => picture.avif.bytes() + picture.frame,
            State::Loading | State::Failed => 0,
        }
    }
}

struct Inner {
    shelf: Option<Shelf>,
    slots: HashMap<Key, Slot>,
    /// Windows with moving pictures in their latest frame.
    windows: HashSet<AnyWindowHandle>,
    /// When they stop. `None` while no window is in front.
    until: Option<Instant>,
    /// Has the windows drawn again; it ends by itself.
    clock: Option<Task<()>>,
}

#[derive(Clone)]
pub(in crate::app) struct Pictures(Rc<RefCell<Inner>>);

impl Default for Pictures {
    fn default() -> Self {
        let folder = veyveytool_storage::data_dir().map(|dir| dir.join("emotes"));
        Self::on(folder.ok().map(Shelf::new))
    }
}

/// The first frame, and the decoder ready at the second if it moves.
fn first(avif: Avif, height: u32) -> anyhow::Result<(Avif, Frame, Option<Box<Frames>>)> {
    if avif.moves() {
        let mut frames = Box::new(avif.frames(height)?);
        let frame = frames.next()?;
        Ok((avif, frame, Some(frames)))
    } else {
        let frame = avif.still(height)?;
        Ok((avif, frame, None))
    }
}

/// What the decoder of an animation counts for.
fn decoder_bytes(frames: Option<&Frames>) -> usize {
    frames.map_or(DECODER, |frames| frames.most_bytes().max(DECODER))
}

fn image(frame: Frame) -> Option<(Shown, Duration)> {
    let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)?;
    let shown = Arc::new(RenderImage::new([image::Frame::new(image)]));
    Some((shown, frame.lasts))
}

/// Every frame, or the next few with the decoder that goes on after them.
fn decode(
    avif: &Avif,
    height: u32,
    frames: Option<Box<Frames>>,
    is_whole: bool,
) -> anyhow::Result<(Box<Frames>, Vec<Frame>)> {
    let has_first = frames.is_some();
    let mut frames = match frames {
        Some(frames) => frames,
        None => Box::new(avif.frames(height)?),
    };
    let count = if is_whole {
        if has_first {
            avif.count() - 1
        } else {
            avif.count()
        }
    } else {
        AHEAD
    };
    let next = (0..count)
        .map(|_| frames.next())
        .collect::<Result<_, _>>()?;
    Ok((frames, next))
}

impl Pictures {
    fn on(shelf: Option<Shelf>) -> Self {
        Self(Rc::new(RefCell::new(Inner {
            shelf,
            slots: HashMap::new(),
            windows: HashSet::new(),
            until: None,
            clock: None,
        })))
    }

    pub(in crate::app) fn begin_frame(&self, window: AnyWindowHandle) {
        let mut inner = self.0.borrow_mut();
        inner.windows.remove(&window);
        for slot in inner.slots.values_mut() {
            for (handle, painted) in &mut slot.windows {
                if *handle == window {
                    *painted = false;
                }
            }
        }
    }

    /// Keep a texture until its last window stops painting it.
    pub(in crate::app) fn end_frame(&self, open: &HashSet<WindowId>, cx: &mut App) {
        drop_images(self.unseen(open), cx);
    }

    fn unseen(&self, open: &HashSet<WindowId>) -> Vec<Shown> {
        let mut inner = self.0.borrow_mut();
        inner
            .windows
            .retain(|window| open.contains(&window.window_id()));
        let mut old = Vec::new();
        for slot in inner.slots.values_mut() {
            if slot.windows.is_empty() {
                continue;
            }
            slot.windows
                .retain(|(window, painted)| *painted && open.contains(&window.window_id()));
            if slot.windows.is_empty()
                && let Some(picture) = slot.moving()
            {
                old.extend(picture.unload());
                old.push(picture.reel.shown().clone());
            }
        }
        old
    }

    pub(super) fn shelf(&self) -> anyhow::Result<Shelf> {
        let shelf = self.0.borrow().shelf.clone();
        shelf.ok_or_else(|| anyhow::anyhow!("There's no folder for pictures"))
    }

    pub(super) fn has_failed(&self, key: &Key) -> bool {
        let inner = self.0.borrow();
        (inner.slots.get(key)).is_some_and(|slot| matches!(slot.state, State::Failed))
    }

    /// Someone uses the window, so emotes move.
    pub(super) fn wake(&self) {
        if let Some(until) = &mut self.0.borrow_mut().until {
            *until = Instant::now() + REST_AFTER;
        }
    }

    /// The picture for a key is loaded, to draw or to replace the one that was.
    pub(super) fn put(&self, key: Key, picture: Avif, cx: &mut App) {
        let height = (self.0.borrow().slots.get(&key)).map_or(0, |slot| slot.height);
        // Drawn already, or about to be.
        let height = if height == 0 { 64 } else { height };
        self.load(key, height, move || Ok(picture), cx);
    }

    /// There's nothing to show for a key.
    pub(super) fn fail(&self, key: Key) {
        let slot = Slot {
            state: State::Failed,
            ..Slot::new(0)
        };
        self.0.borrow_mut().slots.entry(key).or_insert(slot);
    }

    /// Forgets the pictures for which this isn't true.
    pub(super) fn retain(&self, keep: impl Fn(&Key) -> bool, cx: &mut App) {
        let mut inner = self.0.borrow_mut();
        let gone: Vec<_> = (inner.slots.keys().filter(|key| !keep(key)))
            .cloned()
            .collect();
        let gone: Vec<_> = (gone.iter())
            .filter_map(|key| inner.slots.remove(key))
            .collect();
        drop(inner);
        for slot in gone {
            forget(slot, cx);
        }
    }

    /// Reads a file and decodes its first frame in the background.
    fn load(
        &self,
        key: Key,
        height: u32,
        read: impl FnOnce() -> anyhow::Result<Avif> + Send + 'static,
        cx: &mut App,
    ) {
        {
            let mut inner = self.0.borrow_mut();
            let slot = (inner.slots.entry(key.clone())).or_insert_with(|| Slot::new(height));
            slot.height = height;
        }
        let work = (cx.background_executor()).spawn(async move { first(read()?, height) });
        let pictures = self.clone();
        cx.spawn(async move |cx| {
            let loaded = work.await;
            cx.update(|cx| pictures.loaded(&key, height, loaded, cx));
        })
        .detach();
    }

    fn loaded(
        &self,
        key: &Key,
        height: u32,
        loaded: anyhow::Result<(Avif, Frame, Option<Box<Frames>>)>,
        cx: &mut App,
    ) {
        let mut keep_idle = false;
        let old = {
            let mut inner = self.0.borrow_mut();
            let used: usize = inner
                .slots
                .iter()
                .filter(|(other, _)| *other != key)
                .filter_map(|(_, slot)| match &slot.state {
                    State::Ready(picture) if picture.is_loaded() => Some(picture.playing()),
                    _ => None,
                })
                .sum();
            let state = match loaded {
                Ok((avif, frame, frames)) => {
                    let bytes = frame.pixels.len();
                    let Some((shown, lasts)) = image(frame) else {
                        return;
                    };
                    let mut picture = Moving {
                        avif,
                        reel: Reel::new(shown, lasts),
                        supply: Supply::None,
                        height,
                        frame: bytes,
                        decoder: decoder_bytes(frames.as_deref()),
                    };
                    if let Some(frames) = frames
                        && inner
                            .slots
                            .get(key)
                            .is_some_and(|slot| !slot.windows.is_empty())
                        && !cx.reduce_motion()
                        && used + picture.playing() <= ROOM_TO_PLAY
                    {
                        picture.supply = Supply::Ready(frames);
                        keep_idle = inner.clock.is_none();
                    }
                    State::Ready(picture)
                }
                // The usual icon is drawn instead, and choosing one again brings
                // the file back.
                Err(_) => State::Failed,
            };
            let Some(slot) = inner.slots.get_mut(key) else {
                return;
            };
            Slot {
                state: std::mem::replace(&mut slot.state, state),
                ..Slot::new(height)
            }
        };
        forget(old, cx);
        self.sweep(cx);
        if keep_idle {
            self.stop(cx);
        }
        self.refresh(key, cx);
    }

    fn refresh(&self, key: &Key, cx: &mut App) {
        let windows = self
            .0
            .borrow()
            .slots
            .get(key)
            .map(|slot| slot.windows.clone());
        for (window, _) in windows.into_iter().flatten() {
            let _ = window.update(cx, |_, window, _| window.refresh());
        }
    }

    /// Lets go of what wasn't in sight for the longest time, once it's too much.
    fn sweep(&self, cx: &mut App) {
        let mut gone = Vec::new();
        {
            let mut inner = self.0.borrow_mut();
            let mut unseen: Vec<_> = (inner.slots.iter())
                .filter(|(_, slot)| slot.windows.is_empty())
                .map(|(key, slot)| (slot.drawn, slot.bytes(), key.clone()))
                .collect();
            let mut all: usize = unseen.iter().map(|(_, bytes, _)| bytes).sum();
            unseen.sort_by_key(|(drawn, ..)| *drawn);
            for (_, bytes, key) in unseen {
                if all <= ROOM {
                    break;
                }
                all -= bytes;
                gone.extend(inner.slots.remove(&key));
            }
        }
        for slot in gone {
            forget(slot, cx);
        }
    }

    /// Draws a picture in a square with sides of `side`, which stays empty
    /// until it's there.
    pub(super) fn draw(&self, key: Key, side: Pixels) -> Div {
        let pictures = self.clone();
        div().size(side).flex_shrink_0().child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, cx| pictures.paint(&key, bounds, window, cx),
            )
            .size_full(),
        )
    }

    fn paint(&self, key: &Key, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        if !bounds.intersects(&window.content_mask().bounds) {
            return;
        }
        let height = (f32::from(bounds.size.height) * window.scale_factor()).ceil() as u32;
        let mut inner = self.0.borrow_mut();
        let Inner { slots, shelf, .. } = &mut *inner;
        let mut wanted = None;
        let slot = slots.entry(key.clone()).or_insert_with(|| {
            wanted = shelf.clone();
            Slot::new(height)
        });
        slot.painted(window.window_handle());
        // It gets sharper once it's drawn larger than ever.
        let is_larger = height > slot.height;
        slot.height = slot.height.max(height);
        let mut again = None;
        let mut moves = false;
        if let State::Ready(picture) = &slot.state {
            let shown = picture.reel.shown().clone();
            moves = picture.avif.moves();
            if is_larger {
                again = Some(picture.avif.clone());
            }
            draw_image(shown, bounds, window);
        }
        drop(inner);
        if let Some(avif) = again {
            self.load(key.clone(), height, move || Ok(avif), cx);
        } else if let (Some(shelf), Key::Kept(id)) = (wanted, key) {
            let id = id.clone();
            self.load(key.clone(), height, move || shelf.read(&id), cx);
        }
        if moves {
            self.play(window, cx);
        }
    }

    /// A picture that moves was drawn, so others have to follow.
    fn play(&self, window: &mut Window, cx: &mut App) {
        if !self.0.borrow_mut().windows.insert(window.window_handle()) {
            return;
        }
        self.listen::<MouseMoveEvent>(window);
        self.listen::<ScrollEvent>(window);
        if !window.is_window_active() || cx.reduce_motion() {
            return;
        }
        let mut inner = self.0.borrow_mut();
        let now = Instant::now();
        // The window just came to the front, or is new.
        let until = *inner.until.get_or_insert(now + REST_AFTER);
        if now >= until || inner.clock.is_some() {
            return;
        }
        let pictures = self.clone();
        inner.clock = Some(cx.spawn(async move |cx| {
            let mut wait = Duration::ZERO;
            loop {
                cx.background_executor().timer(wait.max(STEP)).await;
                match cx.update(|cx| pictures.step(cx)) {
                    Some(next) => wait = next,
                    None => return,
                }
            }
        }));
    }

    /// Someone uses the window again.
    fn listen<Event: MouseEvent>(&self, window: &mut Window) {
        let weak = Rc::downgrade(&self.0);
        window.on_mouse_event(move |_: &Event, phase, window, _| {
            let Some(inner) = weak.upgrade().filter(|_| phase == DispatchPhase::Capture) else {
                return;
            };
            let mut inner = inner.borrow_mut();
            if let Some(until) = &mut inner.until {
                *until = Instant::now() + REST_AFTER;
            }
            if inner.clock.is_none() && window.is_window_active() {
                window.refresh();
            }
        });
    }

    /// Goes on to the frames that are due now. How long to wait for the next
    /// ones, or nothing if the clock stops.
    fn step(&self, cx: &mut App) -> Option<Duration> {
        let now = Instant::now();
        let windows = self.0.borrow().windows.clone();
        let active = windows.into_iter().find(|window| {
            window
                .update(cx, |_, window, _| window.is_window_active())
                .unwrap_or(false)
        });
        let mut inner = self.0.borrow_mut();
        let is_awake =
            active.is_some() && !cx.reduce_motion() && inner.until.is_some_and(|until| now < until);
        if active.is_none() {
            inner.until = None;
        }
        if !is_awake {
            for slot in inner.slots.values_mut() {
                if let Some(picture) = slot.moving() {
                    picture.reel.rest();
                }
            }
            drop(inner);
            self.stop(cx);
            return None;
        }
        let mut old = Vec::new();
        let mut empty = Vec::new();
        let mut next = None;
        let mut room = ROOM_TO_PLAY;
        let mut changed = HashSet::new();
        for (key, slot) in &mut inner.slots {
            let State::Ready(picture) = &mut slot.state else {
                continue;
            };
            if picture.is_loaded() {
                room = room.saturating_sub(picture.playing());
            }
            if !picture.avif.moves()
                || !slot
                    .windows
                    .iter()
                    .any(|(window, _)| Some(*window) == active)
            {
                continue;
            }
            if picture.reel.play(now, &mut old) {
                changed.extend(slot.windows.iter().map(|(window, _)| *window));
            }
            let is_low = !picture.reel.is_whole() && picture.reel.ahead() <= AHEAD / 2;
            if is_low && !matches!(picture.supply, Supply::Working | Supply::Broken) {
                empty.push(key.clone());
            }
            let due = picture.wake_at(now);
            next = Some(next.map_or(due, |next: Instant| next.min(due)));
        }
        for key in empty {
            let Some(picture) = inner.slots.get_mut(&key).and_then(Slot::moving) else {
                continue;
            };
            if !picture.is_loaded() {
                if picture.playing() > room {
                    continue;
                }
                room -= picture.playing();
            }
            self.supply(&key, picture, cx);
            let due = picture.wake_at(now);
            next = Some(next.map_or(due, |next: Instant| next.min(due)));
        }
        let Some(next) = next else {
            // None of them is in sight.
            drop(inner);
            drop_images(old, cx);
            self.stop(cx);
            return None;
        };
        drop(inner);
        drop_images(old, cx);
        for window in changed {
            let _ = window.update(cx, |_, window, _| window.refresh());
        }
        Some(next.saturating_duration_since(now))
    }

    /// Ends the clock, and after a while lets go of what's needed to play.
    fn stop(&self, cx: &App) {
        self.0.borrow_mut().clock = None;
        let pictures = self.clone();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(KEEP).await;
            cx.update(|cx| {
                let mut old = Vec::new();
                {
                    let mut inner = pictures.0.borrow_mut();
                    if inner.clock.is_some() {
                        return;
                    }
                    for slot in inner.slots.values_mut() {
                        old.extend(slot.moving().map(Moving::unload).unwrap_or_default());
                    }
                }
                drop_images(old, cx);
            });
        })
        .detach();
    }

    /// Decodes the next frames of a picture in the background.
    fn supply(&self, key: &Key, picture: &mut Moving, cx: &App) {
        let is_whole = picture.avif.count() * picture.frame <= WHOLE;
        let frames = match std::mem::replace(&mut picture.supply, Supply::Working) {
            Supply::Ready(frames) => Some(frames),
            _ => None,
        };
        let has_first = frames.is_some();
        let (avif, height) = (picture.avif.clone(), picture.height);
        let work = (cx.background_executor())
            .spawn(async move { decode(&avif, height, frames, is_whole) });
        let (pictures, key) = (self.clone(), key.clone());
        cx.spawn(async move |cx| {
            let decoded = work.await;
            cx.update(|cx| pictures.supplied(&key, height, is_whole, has_first, decoded, cx));
        })
        .detach();
    }

    fn supplied(
        &self,
        key: &Key,
        height: u32,
        is_whole: bool,
        has_first: bool,
        decoded: anyhow::Result<(Box<Frames>, Vec<Frame>)>,
        cx: &mut App,
    ) {
        let mut old = None;
        {
            let mut inner = self.0.borrow_mut();
            let Some(slot) = inner.slots.get_mut(key) else {
                return;
            };
            let is_seen = !slot.windows.is_empty();
            let Some(picture) = slot.moving() else {
                return;
            };
            // Another file or size may have taken its place meanwhile.
            if !matches!(picture.supply, Supply::Working) || picture.height != height {
                return;
            }
            if !is_seen {
                picture.supply = Supply::None;
                return;
            }
            let (frames, next) = match decoded {
                Ok(decoded) => decoded,
                Err(_) => {
                    picture.supply = Supply::Broken;
                    return;
                }
            };
            let next = next.into_iter().filter_map(image);
            if is_whole {
                picture.supply = Supply::None;
                if has_first {
                    picture.reel.finish(next);
                } else {
                    old = Reel::whole(next).map(|reel| std::mem::replace(&mut picture.reel, reel));
                }
            } else {
                picture.reel.add(next);
                picture.supply = Supply::Ready(frames);
            }
        }
        if let Some(old) = old {
            drop_images([old.shown().clone()], cx);
            self.refresh(key, cx);
        }
    }
}

fn draw_image(shown: Shown, bounds: Bounds<Pixels>, window: &mut Window) {
    let full = shown.size(0).map(|side| side.0 as f32);
    let fit = (f32::from(bounds.size.width) / full.width)
        .min(f32::from(bounds.size.height) / full.height);
    let size = size(px(full.width * fit), px(full.height * fit));
    let place = Bounds::centered_at(bounds.center(), size);
    let _ = window.paint_image(place, place, Corners::default(), shown, 0, false);
}

/// Forgets images also on the GPU, where they'd stay otherwise.
fn drop_images(images: impl IntoIterator<Item = Shown>, cx: &mut App) {
    for image in images {
        cx.drop_image(image, None);
    }
}

fn forget(slot: Slot, cx: &mut App) {
    if let State::Ready(mut picture) = slot.state {
        let shown = picture.reel.shown().clone();
        drop_images(picture.reel.unload().into_iter().chain([shown]), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AHEAD, DECODER, Key, Moving, Pictures, RETRY, Reel, STEP, Slot, State, Supply, decode,
        first, image,
    };
    use gpui_kit::{AnyWindowHandle, WindowHandle, WindowId};
    use std::time::Instant;
    use veyveytool_avif::Avif;
    use veyveytool_icons::PictureId;

    const MOVING: &[u8] = include_bytes!("../../../crates/avif/tests/files/moving.avif");
    const STILL: &[u8] = include_bytes!("../../../crates/avif/tests/files/still.avif");

    #[test]
    fn only_the_last_window_to_hide_a_loop_releases_its_images() {
        let handle = |id: u64| -> AnyWindowHandle {
            WindowHandle::<crate::app::Desktop>::new(WindowId::from(id)).into()
        };
        let (a, b) = (handle(1), handle(2));
        let pictures = Pictures::on(None);
        let avif = Avif::read(MOVING).unwrap();
        let mut frames = avif.frames(16).unwrap();
        let reel =
            Reel::whole((0..avif.count()).map(|_| image(frames.next().unwrap()).unwrap())).unwrap();
        let mut slot = Slot::new(16);
        slot.state = State::Ready(Moving {
            avif,
            reel,
            height: 16,
            frame: 24 * 16 * 4,
            decoder: DECODER,
            supply: Supply::None,
        });
        slot.painted(a);
        slot.painted(b);
        let key = Key::Kept(PictureId::own(MOVING));
        pictures.0.borrow_mut().slots.insert(key.clone(), slot);
        let open = [a.window_id(), b.window_id()].into();
        pictures.begin_frame(a);
        assert!(pictures.unseen(&open).is_empty());
        pictures.begin_frame(b);
        pictures
            .0
            .borrow_mut()
            .slots
            .get_mut(&key)
            .unwrap()
            .painted(b);
        assert!(pictures.unseen(&open).is_empty());
        pictures.begin_frame(b);
        assert_eq!(pictures.unseen(&open).len(), 3);
        assert!(pictures.unseen(&open).is_empty());

        // Closing the only window showing an icon also releases its texture.
        pictures
            .0
            .borrow_mut()
            .slots
            .get_mut(&key)
            .unwrap()
            .painted(a);
        let only_b = [b.window_id()].into();
        assert_eq!(pictures.unseen(&only_b).len(), 1);
        assert!(pictures.unseen(&only_b).is_empty());
    }

    #[test]
    fn requesting_frames_wakes_on_the_next_step_not_after_a_second() {
        let avif = Avif::read(MOVING).unwrap();
        let (avif, frame0, _) = first(avif, 16).unwrap();
        let bytes = frame0.pixels.len();
        let (shown, lasts) = image(frame0).unwrap();
        let mut picture = Moving {
            avif,
            reel: Reel::new(shown, lasts),
            supply: Supply::None,
            height: 16,
            frame: bytes,
            decoder: DECODER,
        };
        let now = Instant::now();
        // Before refill starts, an empty reel backs off for `RETRY`.
        assert_eq!(picture.wake_at(now), now + RETRY);
        // While a short loop is filling, both the decoder and frames count.
        assert_eq!(picture.playing(), DECODER + 3 * bytes);
        // Once refill is in flight, the clock wakes after `STEP`.
        picture.supply = Supply::Working;
        assert_eq!(picture.wake_at(now), now + STEP);
        // Once the whole loop is in memory, only the frames remain.
        let mut frames = picture.avif.frames(16).unwrap();
        let _ = frames.next().unwrap();
        picture
            .reel
            .finish((1..3).map(|_| image(frames.next().unwrap()).unwrap()));
        picture.supply = Supply::None;
        assert_eq!(picture.playing(), 3 * bytes);
    }

    #[test]
    fn first_and_decode_cover_every_frame_without_repeating_the_first() {
        let avif = Avif::read(MOVING).unwrap();
        let mut expected = avif.frames(16).unwrap();
        let all: Vec<_> = (0..avif.count())
            .map(|_| expected.next().unwrap())
            .collect();

        // Whole animation: `first` decodes frame 0, `decode` decodes only 1..count.
        let (avif, frame0, frames) = first(avif, 16).unwrap();
        assert_eq!(frame0, all[0]);
        assert!(frames.is_some());
        let (_, rest) = decode(&avif, 16, frames, true).unwrap();
        assert_eq!(rest.len(), avif.count() - 1);
        assert_eq!(rest, &all[1..]);

        // Streaming: `first` decodes frame 0, `decode` starts directly at frame 1.
        let (avif, frame0, frames) = first(avif, 16).unwrap();
        assert_eq!(frame0, all[0]);
        let (_, batch) = decode(&avif, 16, frames, false).unwrap();
        assert_eq!(batch.len(), AHEAD);
        for (i, frame) in batch.iter().enumerate() {
            assert_eq!(frame, &all[(i + 1) % all.len()]);
        }

        // Still picture keeps no decoder.
        let still = Avif::read(STILL).unwrap();
        let (_, _, frames) = first(still, 16).unwrap();
        assert!(frames.is_none());
    }
}
