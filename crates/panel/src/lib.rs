//! A small panel over the game, see the README.
pub mod draw;
mod keys;
#[cfg(test)]
mod tests;

pub use keys::{Keys, Press};

/// Something under the rows of a page that does something.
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<A> {
    pub name: &'static str,
    pub rows: Vec<Row<A>>,
    /// Always in sight, below the rows. The first one stands out.
    pub buttons: Vec<Button<A>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Row(usize),
    Button(usize),
}

impl<A> Page<A> {
    /// Everything that can be focused, from top to bottom.
    fn stops(&self) -> impl DoubleEndedIterator<Item = Focus> {
        let rows = (self.rows.iter().enumerate())
            .filter(|(_, row)| row.action().is_some())
            .map(|(row, _)| Focus::Row(row));
        rows.chain((!self.buttons.is_empty()).then_some(Focus::Button(0)))
    }

    /// The first row under the next heading, or under the one before. `None`
    /// if there are no headings to go by.
    fn beside(&self, focus: Option<Focus>, is_next: bool) -> Option<Focus> {
        let titles = (self.rows.iter().enumerate())
            .filter(|(_, row)| matches!(row, Row::Title(_)))
            .map(|(at, _)| at);
        let starts: Vec<Focus> = titles
            .filter_map(|title| {
                let after = |stop: &Focus| matches!(stop, Focus::Row(row) if *row > title);
                self.stops().find(after)
            })
            .collect();
        let Some(Focus::Row(row)) = focus.filter(|_| starts.len() > 1) else {
            return None;
        };
        let here = starts
            .iter()
            .rposition(|start| matches!(start, Focus::Row(start) if *start <= row))
            .unwrap_or(0);
        let last = starts.len() - 1;
        let to = match is_next {
            true if here == last => 0,
            true => here + 1,
            false if here == 0 => last,
            false => here - 1,
        };
        Some(starts[to])
    }

    /// Where to start: at the row that's going on, else at the top.
    fn start(&self) -> Option<Focus> {
        let current = (self.rows.iter())
            .position(|row| {
                matches!(
                    row,
                    Row::Item {
                        is_current: true,
                        action: Some(_),
                        ..
                    }
                )
            })
            .map(Focus::Row);
        current.or_else(|| self.stops().next())
    }

    fn has(&self, focus: Focus) -> bool {
        match focus {
            Focus::Row(row) => self.rows.get(row).is_some_and(|row| row.action().is_some()),
            Focus::Button(button) => button < self.buttons.len(),
        }
    }

    fn action(&self, focus: Focus) -> Option<&A> {
        match focus {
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
    Close,
}

#[derive(Clone, Debug)]
pub struct Panel<A> {
    pages: Vec<Page<A>>,
    page: usize,
    focus: Option<Focus>,
    /// The mouse, in pixels of the game, once it has been moved.
    pointer: Option<[f32; 2]>,
}

impl<A: Clone> Panel<A> {
    pub fn new(pages: Vec<Page<A>>) -> Self {
        let mut panel = Self {
            pages,
            page: 0,
            focus: None,
            pointer: None,
        };
        panel.turn_to(0);
        panel
    }

    /// The pages as they are now. What's focused stays, if it's still there.
    pub fn update(&mut self, pages: Vec<Page<A>>) {
        let name = self.pages.get(self.page).map(|page| page.name);
        self.pages = pages;
        let Some(at) = self.pages.iter().position(|page| Some(page.name) == name) else {
            return self.turn_to(0);
        };
        self.page = at;
        let page = &self.pages[at];
        if !self.focus.is_some_and(|focus| page.has(focus)) {
            // The list got shorter, or its rows moved.
            let near = self.focus.and_then(|focus| match focus {
                Focus::Row(row) => (page.stops().rev())
                    .find(|stop| matches!(stop, Focus::Row(other) if *other <= row)),
                Focus::Button(_) => page.stops().next_back(),
            });
            self.focus = near.or_else(|| page.start());
        }
    }

    /// The name of the page that's shown.
    pub fn page(&self) -> Option<&'static str> {
        self.pages.get(self.page).map(|page| page.name)
    }

    /// Shows the page with this name, if there's one.
    pub fn show(&mut self, name: &str) {
        if let Some(at) = self.pages.iter().position(|page| page.name == name) {
            self.turn_to(at);
        }
    }

    fn turn_to(&mut self, page: usize) {
        self.page = page;
        self.focus = self.pages.get(page).and_then(Page::start);
    }

    pub fn press(&mut self, press: Press) -> Outcome<A> {
        let Some(page) = self.pages.get(self.page) else {
            return match press {
                Press::Back => Outcome::Close,
                _ => Outcome::Stay,
            };
        };
        let count = self.pages.len();
        match press {
            Press::Up | Press::Down => {
                let stops: Vec<Focus> = page.stops().collect();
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
            Press::Left | Press::Right => match self.focus {
                Some(Focus::Button(button)) => {
                    let last = page.buttons.len().saturating_sub(1);
                    self.focus = Some(Focus::Button(match press {
                        Press::Right => (button + 1).min(last),
                        _ => button.saturating_sub(1),
                    }));
                }
                _ => match page.beside(self.focus, press == Press::Right) {
                    Some(row) => self.focus = Some(row),
                    None if press == Press::Right => self.turn_to((self.page + 1) % count),
                    None => self.turn_to((self.page + count - 1) % count),
                },
            },
            Press::PageAfter => self.turn_to((self.page + 1) % count),
            Press::PageBefore => self.turn_to((self.page + count - 1) % count),
            Press::Accept => {
                let action = self.focus.and_then(|focus| page.action(focus));
                if let Some(action) = action {
                    return Outcome::Chose(action.clone());
                }
            }
            Press::Back => return Outcome::Close,
        }
        Outcome::Stay
    }

    /// Moves the mouse pointer by this much in a game of this size, and
    /// focuses what is under it.
    pub fn point(&mut self, by: [f32; 2], display: [f32; 2]) {
        if by == [0., 0.] {
            return;
        }
        let from = (self.pointer).unwrap_or_else(|| draw::middle(display));
        let to = [0, 1].map(|axis| (from[axis] + by[axis]).clamp(0., display[axis]));
        self.pointer = Some(to);
        if let Some(draw::Spot::Focus(focus)) = draw::layout(self, display).at(to) {
            self.focus = Some(focus);
        }
    }

    /// A click where the pointer is.
    pub fn click(&mut self, display: [f32; 2]) -> Outcome<A> {
        let spot = (self.pointer).and_then(|at| draw::layout(self, display).at(at));
        match spot {
            Some(draw::Spot::Tab(page)) => {
                self.turn_to(page);
                Outcome::Stay
            }
            Some(draw::Spot::Focus(focus)) => {
                self.focus = Some(focus);
                self.press(Press::Accept)
            }
            None => Outcome::Stay,
        }
    }
}
