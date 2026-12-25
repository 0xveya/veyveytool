//! Undo and redo. A step is one command, or one stay in insert mode.
use crate::text::{difference, first_word, last_line, line_of, start_of};

struct Change {
    at: usize,
    old: String,
    new: String,
    /// Where the cursor was before it.
    cursor: usize,
}

#[derive(Default)]
pub struct History {
    changes: Vec<Change>,
    /// How many of them are done; the rest can be redone.
    done: usize,
    /// The fewest there were since [`History::start`].
    fewest: usize,
}

/// Where steps start that may become one.
#[derive(Clone, Copy)]
pub struct Start {
    done: usize,
    /// For the start this one is in.
    fewest: usize,
}

impl History {
    pub fn add(&mut self, before: &str, after: &str, cursor: usize) {
        let Some((range, new)) = difference(before, after) else {
            return;
        };
        self.changes.truncate(self.done);
        self.changes.push(Change {
            at: range.start,
            old: before[range].to_owned(),
            new: new.to_owned(),
            cursor,
        });
        self.done += 1;
    }

    pub fn start(&mut self) -> Start {
        let start = Start {
            done: self.done,
            fewest: self.fewest,
        };
        self.fewest = self.done;
        start
    }

    /// Makes one step of those since `start`, unless older ones were undone.
    pub fn join(&mut self, start: Start, before: &str, after: &str, cursor: usize) {
        if self.done > start.done + 1 && self.fewest >= start.done {
            self.done = start.done;
            self.add(before, after, cursor);
        }
        self.fewest = self.fewest.min(start.fewest);
    }

    /// The text before the last change, and the cursor there.
    pub fn undo(&mut self, text: &str) -> Option<(String, usize)> {
        self.done = self.done.checked_sub(1)?;
        self.fewest = self.fewest.min(self.done);
        let change = &self.changes[self.done];
        Some(swapped(text, change, &change.new, &change.old))
    }

    pub fn redo(&mut self, text: &str) -> Option<(String, usize)> {
        let change = self.changes.get(self.done)?;
        self.done += 1;
        Some(swapped(text, change, &change.old, &change.new))
    }
}

fn swapped(text: &str, change: &Change, from: &str, to: &str) -> (String, usize) {
    let end = change.at + from.len();
    let new = [&text[..change.at], to, &text[end..]].concat();
    // Back where it was if that's at the change, else to the first changed line.
    let first = line_of(&new, change.at);
    let last = line_of(&new, change.at + to.len());
    // Where it was is a place in the text before the change.
    let (old, _) = if from == change.new {
        (new.as_str(), ())
    } else {
        (text, ())
    };
    let line = line_of(old, change.cursor.min(old.len()));
    let column = change.cursor.min(old.len()) - start_of(old, line);
    let starts_after = to.starts_with('\n') || from.starts_with('\n');
    let is_near = line + 1 >= first && line <= last + 1 && line <= last_line(&new);
    let cursor = if is_near {
        let start = start_of(&new, line);
        let end = crate::text::line_end(&new, start);
        let mut at = (start + column).min(end);
        while !new.is_char_boundary(at) {
            at -= 1;
        }
        at
    } else {
        let line = (first + usize::from(starts_after)).min(last_line(&new));
        first_word(&new, start_of(&new, line))
    };
    (new, cursor)
}
