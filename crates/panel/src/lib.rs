//! Windows and pieces over the game, see the README.
pub mod arrange;
pub mod draw;
mod hud;
mod keys;
mod motion;
mod rainbow;
#[cfg(test)]
mod tests;

pub use arrange::{Along, Arrangement, Place};
use arrange::{Area, SCALES, snap, unit};
use draw::Window;
pub use hud::{Line, Piece, Tone};
pub use keys::{Keys, Press};
pub use motion::{Entrance, Motion, Speed};
use std::collections::HashMap;

/// Something under the rows of a window that does something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Button<A> {
    pub label: String,
    pub action: A,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row<A> {
    /// A heading for the rows after it.
    Title(String),
    Switch {
        label: String,
        is_on: bool,
        action: A,
    },
    Item {
        label: String,
        value: String,
        /// The one that's going on right now.
        is_current: bool,
        /// Without one it's only there to be read.
        action: Option<A>,
    },
}

impl<A> Row<A> {
    fn action(&self) -> Option<&A> {
        match self {
            Self::Title(_) => None,
            Self::Switch { action, .. } => Some(action),
            Self::Item { action, .. } => action.as_ref(),
        }
    }
}

/// What's in one window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<A> {
    pub name: &'static str,
    /// What its rows are searched for, if they can be.
    pub search: Option<String>,
    pub rows: Vec<Row<A>>,
    /// Always in sight, below the rows. The first one stands out.
    pub buttons: Vec<Button<A>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Focus {
    Title,
    Search,
    Row(usize),
    Button(usize),
}

impl<A> Page<A> {
    /// Everything that can be focused, from top to bottom.
    fn stops(&self) -> impl DoubleEndedIterator<Item = Focus> {
        let rows = (self.rows.iter().enumerate())
            .filter(|(_, row)| row.action().is_some())
            .map(|(row, _)| Focus::Row(row));
        let search = self.search.is_some().then_some(Focus::Search);
        (std::iter::once(Focus::Title).chain(search).chain(rows))
            .chain((!self.buttons.is_empty()).then_some(Focus::Button(0)))
    }

    /// The rows and buttons.
    fn inside(&self) -> impl Iterator<Item = Focus> {
        (self.stops()).filter(|stop| !matches!(stop, Focus::Title | Focus::Search))
    }

    /// The first row under the next heading, or under the one before. Without
    /// headings to go by, some rows further.
    fn beside(&self, focus: Option<Focus>, is_next: bool) -> Option<Focus> {
        const STEP: usize = 8;
        let titles = (self.rows.iter().enumerate())
            .filter(|(_, row)| matches!(row, Row::Title(_)))
            .map(|(at, _)| at);
        let mut starts: Vec<Focus> = titles
            .filter_map(|title| {
                let after = |stop: &Focus| matches!(stop, Focus::Row(row) if *row > title);
                self.stops().find(after)
            })
            .collect();
        starts.dedup();
        if starts.len() < 2 {
            let stops: Vec<Focus> = self.inside().collect();
            let at = stops.iter().position(|stop| Some(*stop) == focus);
            let at = at.unwrap_or(0);
            let to = if is_next {
                (at + STEP).min(stops.len().saturating_sub(1))
            } else {
                at.saturating_sub(STEP)
            };
            return stops.get(to).copied().or(focus);
        }
        let last = starts.len() - 1;
        let row = match focus {
            Some(Focus::Row(row)) => row,
            Some(Focus::Button(_)) => usize::MAX,
            _ => return Some(starts[if is_next { 0 } else { last }]),
        };
        let here = starts
            .iter()
            .rposition(|start| matches!(start, Focus::Row(start) if *start <= row))
            .unwrap_or(0);
        let to = match is_next {
            true if here == last => 0,
            true => here + 1,
            false if here == 0 => last,
            false => here - 1,
        };
        Some(starts[to])
    }

    /// Where to start: at the row that's going on, else at the top.
    fn start(&self) -> Focus {
        let is_current = |row: &Row<A>| {
            matches!(
                row,
                Row::Item {
                    is_current: true,
                    action: Some(_),
                    ..
                }
            )
        };
        let current = self.rows.iter().position(is_current).map(Focus::Row);
        (current.or_else(|| self.inside().next())).unwrap_or(Focus::Title)
    }

    fn has(&self, focus: Focus) -> bool {
        match focus {
            Focus::Title => true,
            Focus::Search => self.search.is_some(),
            Focus::Row(row) => self.rows.get(row).is_some_and(|row| row.action().is_some()),
            Focus::Button(button) => button < self.buttons.len(),
        }
    }

    fn action(&self, focus: Focus) -> Option<&A> {
        match focus {
            Focus::Title | Focus::Search => None,
            Focus::Row(row) => self.rows.get(row)?.action(),
            Focus::Button(button) => Some(&self.buttons.get(button)?.action),
        }
    }
}

/// What came of a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome<A> {
    /// At most something else is shown now.
    Stay,
    Chose(A),
    /// The window with this name is searched for something else now.
    Searched(&'static str, String),
    Close,
}

/// What can be moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Piece,
    Window,
}

type Item = (Kind, usize);

#[derive(Clone, Copy, Debug)]
struct Drag {
    item: Item,
    /// Where the pointer is on it, and where it was at first.
    grip: [f32; 2],
    from: [f32; 2],
    has_moved: bool,
}

/// The windows with what's focused in them, the pieces, and where all of them
/// are.
#[derive(Clone, Debug)]
pub struct Panel<A> {
    pages: Vec<Page<A>>,
    hud: Vec<Piece>,
    arrangement: Arrangement,
    has_changed: bool,
    /// The size of the game's picture.
    display: [f32; 2],
    page: usize,
    focus: Option<Focus>,
    /// What was typed in a window, until whoever fills it knows.
    typed: Option<(&'static str, String)>,
    /// The windows that were used, the last one on top.
    used: Vec<&'static str>,
    /// The first row that's in sight.
    from: HashMap<&'static str, usize>,
    /// The mouse, in pixels of the game, once it has been moved.
    pointer: Option<[f32; 2]>,
    /// The desktop shows a pointer of its own there.
    has_own_pointer: bool,
    drag: Option<Drag>,
    /// What the keys move while everything is arranged.
    arranging: Option<Item>,
    motion: Motion,
    /// The time, for what moves all the time.
    seconds: f32,
}

impl<A: Clone> Panel<A> {
    pub fn new(display: [f32; 2]) -> Self {
        Self {
            pages: Vec::new(),
            hud: Vec::new(),
            arrangement: Arrangement::default(),
            has_changed: false,
            display,
            page: 0,
            focus: None,
            typed: None,
            used: Vec::new(),
            from: HashMap::new(),
            pointer: None,
            has_own_pointer: false,
            drag: None,
            arranging: None,
            motion: Motion::default(),
            seconds: 0.,
        }
    }

    pub fn resize(&mut self, display: [f32; 2]) {
        self.display = display;
    }

    /// How the windows come and go. Whether that's another way than before.
    pub fn move_like(&mut self, motion: Motion) -> bool {
        let before = std::mem::replace(&mut self.motion, motion);
        let rainbow = motion.rainbow;
        Motion { rainbow, ..before } != motion
    }

    /// What time it is, in seconds since any start.
    pub fn tick(&mut self, seconds: f32) {
        // Precise enough for hours.
        self.seconds = seconds % 3600.;
    }

    /// Whether the pieces look different all the time.
    pub fn is_lively(&self) -> bool {
        self.motion.rainbow && self.hud.iter().any(|piece| !piece.lines.is_empty())
    }

    /// How much of the windows is there, from 0 to 1, after `seconds` more.
    pub fn go(&self, shown: f32, is_open: bool, seconds: f32) -> f32 {
        (self.motion).go(shown, is_open, seconds, self.pages.len())
    }

    /// Everything is there from now on, whatever was moved before.
    pub fn arrange_as(&mut self, arrangement: Arrangement) {
        self.arrangement = arrangement;
        self.has_changed = false;
        self.drag = None;
    }

    /// Where everything is, if something was moved since the last time.
    pub fn take_moved(&mut self) -> Option<Arrangement> {
        (self.drag.is_none() && std::mem::take(&mut self.has_changed))
            .then(|| self.arrangement.clone())
    }

    /// The pieces as they are now.
    pub fn show_pieces(&mut self, hud: Vec<Piece>) {
        self.hud = hud;
        if let Some((Kind::Piece, at)) = self.arranging
            && at >= self.hud.len()
        {
            self.arranging = self.items().next();
        }
    }

    /// The windows as they are now. What's focused stays, if it's still there.
    pub fn update(&mut self, pages: Vec<Page<A>>) {
        let name = self.pages.get(self.page).map(|page| page.name);
        self.pages = pages;
        if let Some((name, text)) = self.typed.take()
            && let Some(page) = self.pages.iter_mut().find(|page| page.name == name)
            && page.search.as_ref().is_some_and(|known| *known != text)
        {
            page.search = Some(text.clone());
            self.typed = Some((name, text));
        }
        let Some(at) = self.pages.iter().position(|page| Some(page.name) == name) else {
            return self.turn_to(self.last_used());
        };
        self.page = at;
        let page = &self.pages[at];
        if !self.focus.is_some_and(|focus| page.has(focus)) {
            // The list got shorter, or its rows moved.
            let near = self.focus.and_then(|focus| match focus {
                Focus::Title | Focus::Search => None,
                Focus::Row(row) => (page.stops().rev())
                    .find(|stop| matches!(stop, Focus::Row(other) if *other <= row)),
                Focus::Button(_) => page.stops().next_back(),
            });
            self.focus = Some(near.unwrap_or_else(|| page.start()));
        }
    }

    /// It was opened, at the window with this name if there's one.
    pub fn open(&mut self, name: Option<&str>) {
        self.pointer = None;
        self.drag = None;
        self.arranging = None;
        let at = name.and_then(|name| self.pages.iter().position(|page| page.name == name));
        self.turn_to(at.unwrap_or_else(|| self.last_used()));
        if name.is_some() && self.is_folded(self.page) {
            self.fold();
        }
    }

    /// It was closed. What was moved stays where it is.
    pub fn close(&mut self) {
        self.drag = None;
        self.arranging = None;
    }

    /// The name of the window with the focus.
    pub fn page(&self) -> Option<&'static str> {
        self.pages.get(self.page).map(|page| page.name)
    }

    /// Move the pieces and windows around from now on.
    pub fn arrange(&mut self) {
        self.arranging = self.items().next();
    }

    fn last_used(&self) -> usize {
        let at = |name: &&str| self.pages.iter().position(|page| page.name == *name);
        self.used.last().and_then(at).unwrap_or(0)
    }

    fn turn_to(&mut self, page: usize) {
        self.page = page;
        let is_folded = self.is_folded(page);
        self.focus = (self.pages.get(page)).map(|page| {
            if is_folded {
                Focus::Title
            } else {
                page.start()
            }
        });
        self.raise();
        self.reveal();
    }

    /// Puts the window with the focus above the others.
    fn raise(&mut self) {
        if let Some(name) = self.page() {
            self.used.retain(|other| *other != name);
            self.used.push(name);
        }
    }

    fn is_folded(&self, page: usize) -> bool {
        self.place_of(page).is_folded
    }

    fn fold(&mut self) {
        let mut place = self.place_of(self.page);
        place.is_folded = !place.is_folded;
        if let Some(name) = self.page() {
            self.arrangement.windows.insert(name.to_owned(), place);
            self.has_changed = true;
        }
        self.focus = Some(Focus::Title);
    }

    /// Scrolls to what has the focus, with a row before and after it.
    fn reveal(&mut self) {
        let Some(name) = self.page() else {
            return;
        };
        let rows = self.pages[self.page].rows.len();
        let (first, last) = match self.focus {
            Some(Focus::Row(row)) => (row.saturating_sub(1), (row + 1).min(rows - 1)),
            Some(Focus::Title | Focus::Search) => (0, 0),
            _ => return,
        };
        let from = self.from.entry(name).or_default();
        *from = (*from).min(first);
        while *self.from.entry(name).or_default() < first {
            let shown = self.window(self.page).map(|window| window.rows);
            let end = shown.and_then(|rows| rows.last().map(|(row, _)| *row));
            if end.is_none_or(|end| end >= last) {
                break;
            }
            *self.from.entry(name).or_default() += 1;
        }
    }

    /// The windows from left to right.
    fn beside(&self, is_next: bool) -> usize {
        let mut all: Vec<_> = (0..self.pages.len())
            .filter_map(|at| Some((at, self.window(at)?.whole.min)))
            .collect();
        all.sort_by(|(_, a), (_, b)| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
        let here = all.iter().position(|(at, _)| *at == self.page).unwrap_or(0);
        let count = all.len().max(1);
        let to = (here + if is_next { 1 } else { count - 1 }) % count;
        all.get(to).map_or(0, |(at, _)| *at)
    }

    pub fn press(&mut self, press: Press) -> Outcome<A> {
        self.press_again(press, 0)
    }

    /// A press that already came this often while the key is held.
    pub fn press_again(&mut self, press: Press, times: u32) -> Outcome<A> {
        if let Some(item) = self.arranging {
            self.arrange_with(item, press, times);
            return Outcome::Stay;
        }
        if press == Press::Back {
            return Outcome::Close;
        }
        let is_folded = self.is_folded(self.page);
        let Some(page) = self.pages.get(self.page) else {
            return Outcome::Stay;
        };
        match press {
            Press::Up | Press::Down => {
                let count = if is_folded { 1 } else { usize::MAX };
                let stops: Vec<Focus> = page.stops().take(count).collect();
                let at = stops.iter().position(|stop| match (stop, self.focus) {
                    // All buttons are one stop.
                    (Focus::Button(_), Some(Focus::Button(_))) => true,
                    (stop, focus) => Some(*stop) == focus,
                });
                let last = stops.len().saturating_sub(1);
                let next = match (at, press) {
                    (None, _) => 0,
                    (Some(at), Press::Down) if at < last => at + 1,
                    (Some(_), Press::Down) => 0,
                    (Some(0), _) => last,
                    (Some(at), _) => at - 1,
                };
                self.focus = stops.get(next).copied();
            }
            Press::Left | Press::Right => {
                let is_next = press == Press::Right;
                match self.focus {
                    Some(Focus::Button(at)) if is_next && at + 1 < page.buttons.len() => {
                        self.focus = Some(Focus::Button(at + 1));
                    }
                    Some(Focus::Button(at)) if !is_next && at > 0 => {
                        self.focus = Some(Focus::Button(at - 1));
                    }
                    _ => {
                        let to = self.beside(is_next);
                        self.turn_to(to);
                    }
                }
            }
            Press::PageAfter | Press::PageBefore if !is_folded => {
                self.focus = page.beside(self.focus, press == Press::PageAfter);
            }
            Press::Accept if self.focus == Some(Focus::Title) => self.fold(),
            // To what was found.
            Press::Accept if self.focus == Some(Focus::Search) => {
                self.focus = page.inside().next().or(self.focus);
            }
            Press::Erase if self.focus == Some(Focus::Search) => {
                return self.search(|search| {
                    search.pop();
                });
            }
            Press::Accept => {
                let action = self.focus.and_then(|focus| page.action(focus));
                if let Some(action) = action {
                    return Outcome::Chose(action.clone());
                }
            }
            _ => {}
        }
        self.reveal();
        Outcome::Stay
    }

    /// Something was typed. It's searched for in the window with the focus,
    /// whatever has it there.
    pub fn enter(&mut self, text: &str) -> Outcome<A> {
        let is_start = !self.is_typing();
        // The space bar chooses, as long as nothing is typed.
        if text.is_empty() || (is_start && text.trim().is_empty()) || self.arranging.is_some() {
            return Outcome::Stay;
        }
        self.search(|search| search.push_str(text))
    }

    fn search(&mut self, change: impl FnOnce(&mut String)) -> Outcome<A> {
        let is_folded = self.is_folded(self.page);
        let Some(page) = self.pages.get_mut(self.page).filter(|_| !is_folded) else {
            return Outcome::Stay;
        };
        let Some(search) = &mut page.search else {
            return Outcome::Stay;
        };
        let before = search.clone();
        change(search);
        self.focus = Some(Focus::Search);
        if *search == before {
            return Outcome::Stay;
        }
        let (name, text) = (page.name, search.clone());
        self.from.remove(name);
        self.typed = Some((name, text.clone()));
        Outcome::Searched(name, text)
    }

    fn arrange_with(&mut self, item: Item, press: Press, times: u32) {
        let step = if times < 6 { 8. } else { 32. } * unit(self.display);
        let mut go = |x: f32, y: f32| {
            if let Some((area, _)) = self.area(item) {
                self.move_to(item, [area.min[0] + x * step, area.min[1] + y * step]);
            }
        };
        match press {
            Press::Up => go(0., -1.),
            Press::Down => go(0., 1.),
            Press::Left => go(-1., 0.),
            Press::Right => go(1., 0.),
            Press::Smaller => self.scale(item, -0.1),
            Press::Larger => self.scale(item, 0.1),
            Press::PageBefore | Press::PageAfter => {
                let items: Vec<Item> = self.items().collect();
                let at = items.iter().position(|other| *other == item).unwrap_or(0);
                let on = if press == Press::PageAfter {
                    1
                } else {
                    items.len().saturating_sub(1)
                };
                self.arranging = items.get((at + on) % items.len().max(1)).copied();
            }
            Press::Accept | Press::Back => self.arranging = None,
            Press::Erase => {}
        }
    }

    /// Moves the mouse pointer by this much, with what it holds.
    pub fn point(&mut self, by: [f32; 2]) {
        self.has_own_pointer = false;
        if by == [0., 0.] {
            return;
        }
        let from = (self.pointer).unwrap_or_else(|| self.display.map(|side| side / 2.));
        self.point_to([0, 1].map(|axis| from[axis] + by[axis]));
    }

    /// The desktop's own pointer is there.
    pub fn point_at(&mut self, at: [f32; 2]) {
        self.has_own_pointer = true;
        match self.pointer {
            // Where it happens to be doesn't matter yet.
            None => self.pointer = Some(at),
            Some(before) if before == at => {}
            Some(_) => self.point_to(at),
        }
    }

    fn point_to(&mut self, to: [f32; 2]) {
        let to = [0, 1].map(|axis| to[axis].clamp(0., self.display[axis]));
        self.pointer = Some(to);
        let Some(mut drag) = self.drag else {
            return self.focus_at(to);
        };
        // A click isn't always still.
        let slack = 4. * unit(self.display);
        drag.has_moved |= (0..2).any(|axis| (to[axis] - drag.from[axis]).abs() > slack);
        self.drag = Some(drag);
        if drag.has_moved
            && let Some((area, others)) = self.area(drag.item)
        {
            let at = [0, 1].map(|axis| to[axis] - drag.grip[axis]);
            let at = snap(at, area.size(), &others, self.display);
            self.move_to(drag.item, at);
        }
    }

    /// Focuses what is there. A search goes on until something is chosen.
    fn focus_at(&mut self, at: [f32; 2]) {
        if self.arranging.is_none()
            && !self.is_typing()
            && let Some(window) = self.window_at(at)
            && let Some(focus) = window.at(at)
            && self.pages[window.page].has(focus)
        {
            self.page = window.page;
            self.focus = Some(focus);
        }
    }

    /// Turns the mouse wheel over something.
    pub fn turn(&mut self, notches: f32) {
        let Some(at) = self.pointer.filter(|_| notches != 0.) else {
            return;
        };
        if self.arranging.is_some() {
            if let Some(item) = self.item_at(at) {
                self.arranging = Some(item);
                self.scale(item, 0.1 * notches.signum());
            }
            return;
        }
        let Some(window) = self.window_at(at) else {
            return;
        };
        // From where it is, not from where it was once asked to be.
        let Some((first, _)) = window.rows.first() else {
            return;
        };
        let by = (notches * -3.).round() as isize;
        let from = first.saturating_add_signed(by);
        self.from.insert(self.pages[window.page].name, from);
        self.focus_at(at);
    }

    /// The left mouse button goes down, or up again, where the pointer is.
    pub fn mouse(&mut self, is_down: bool) -> Outcome<A> {
        let Some(at) = self.pointer else {
            return Outcome::Stay;
        };
        if !is_down {
            if let Some(drag) = self.drag.take()
                && !drag.has_moved
                && self.arranging.is_none()
            {
                self.fold();
            }
            return Outcome::Stay;
        }
        if self.arranging.is_some() {
            if self.done().has(at) {
                self.arranging = None;
            } else if let Some(item) = self.item_at(at) {
                self.arranging = Some(item);
                self.grab(item, at);
            }
            return Outcome::Stay;
        }
        let Some(window) = self.window_at(at) else {
            return Outcome::Stay;
        };
        self.page = window.page;
        self.raise();
        match window.at(at) {
            Some(Focus::Title) => {
                self.focus = Some(Focus::Title);
                self.grab((Kind::Window, window.page), at);
                Outcome::Stay
            }
            Some(Focus::Search) => {
                self.focus = Some(Focus::Search);
                if window.clear().is_some_and(|area| area.has(at)) {
                    return self.search(String::clear);
                }
                Outcome::Stay
            }
            Some(focus) if self.pages[window.page].has(focus) => {
                self.focus = Some(focus);
                self.press(Press::Accept)
            }
            _ => Outcome::Stay,
        }
    }

    fn grab(&mut self, item: Item, at: [f32; 2]) {
        if let Some((area, _)) = self.area(item) {
            self.drag = Some(Drag {
                item,
                grip: [0, 1].map(|axis| at[axis] - area.min[axis]),
                from: at,
                has_moved: false,
            });
        }
    }
}

impl<A> Panel<A> {
    /// Whether what is typed belongs to a search.
    pub fn is_typing(&self) -> bool {
        self.focus == Some(Focus::Search) && self.arranging.is_none()
    }

    /// The windows from bottom to top.
    fn windows(&self) -> Vec<Window> {
        let mut all: Vec<usize> = (0..self.pages.len()).collect();
        // The ones nobody used yet are at the bottom.
        all.sort_by_key(|at| {
            let name = self.pages[*at].name;
            self.used.iter().position(|used| *used == name)
        });
        all.into_iter().filter_map(|at| self.window(at)).collect()
    }

    fn window_at(&self, at: [f32; 2]) -> Option<Window> {
        (self.windows().into_iter().rev()).find(|window| window.whole.has(at))
    }

    /// Everything that can be moved, one after the other.
    fn items(&self) -> impl Iterator<Item = Item> + use<A> {
        let pieces = (0..self.hud.len()).map(|at| (Kind::Piece, at));
        pieces.chain((0..self.pages.len()).map(|at| (Kind::Window, at)))
    }

    fn item_at(&self, at: [f32; 2]) -> Option<Item> {
        let has = |item: &Item| self.handle(*item).is_some_and(|area| area.has(at));
        // What is moved already stays what is moved. Pieces are above windows.
        (self.arranging.filter(has)).or_else(|| self.items().find(has))
    }

    /// Where something is, and what is beside it.
    fn area(&self, (kind, at): Item) -> Option<(Area, Vec<Area>)> {
        let mut all: Vec<Area> = match kind {
            Kind::Piece => (self.hud.iter())
                .map(|piece| piece.layout(&self.arrangement, self.display).whole)
                .collect(),
            Kind::Window => (0..self.pages.len())
                .filter_map(|at| Some(self.window(at)?.whole))
                .collect(),
        };
        (at < all.len()).then(|| (all.remove(at), all))
    }

    fn change(&mut self, (kind, at): Item, change: impl FnOnce(&mut Place)) {
        let (all, name, mut place) = match kind {
            Kind::Piece => {
                let Some(piece) = self.hud.get(at) else {
                    return;
                };
                let place = piece.place(&self.arrangement);
                (&mut self.arrangement.pieces, piece.name, place)
            }
            Kind::Window => {
                let place = self.place_of(at);
                let Some(page) = self.pages.get(at) else {
                    return;
                };
                (&mut self.arrangement.windows, page.name, place)
            }
        };
        change(&mut place);
        all.insert(name.to_owned(), place);
        self.has_changed = true;
    }

    fn move_to(&mut self, item: Item, at: [f32; 2]) {
        if let Some((area, _)) = self.area(item) {
            let display = self.display;
            self.change(item, |place| place.put(at, area.size(), display));
        }
    }

    fn scale(&mut self, item: Item, by: f32) {
        self.change(item, |place| {
            let scale = ((place.scale() + by) * 10.).round() / 10.;
            place.scale = scale.clamp(SCALES[0], SCALES[1]);
        });
    }
}
