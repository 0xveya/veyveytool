/// What something was before each change, to go back and forth.
#[derive(Clone, Debug)]
pub struct History<T> {
    before: Vec<T>,
    after: Vec<T>,
}

impl<T> Default for History<T> {
    fn default() -> Self {
        Self {
            before: Vec::new(),
            after: Vec::new(),
        }
    }
}

/// Nobody goes back further than this.
const MOST: usize = 200;

impl<T: PartialEq> History<T> {
    /// Remembers how it was before a change.
    pub fn push(&mut self, was: T) {
        if self.before.last() == Some(&was) {
            return;
        }
        self.after.clear();
        self.before.push(was);
        if self.before.len() > MOST {
            self.before.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.before.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.after.is_empty()
    }

    /// How it was before the last change, if `now` isn't the first.
    pub fn undo(&mut self, now: T) -> Option<T> {
        Self::step(&mut self.before, &mut self.after, now)
    }

    pub fn redo(&mut self, now: T) -> Option<T> {
        Self::step(&mut self.after, &mut self.before, now)
    }

    fn step(from: &mut Vec<T>, to: &mut Vec<T>, now: T) -> Option<T> {
        // A change that changed nothing isn't worth a step.
        while from.last() == Some(&now) {
            from.pop();
        }
        let then = from.pop()?;
        to.push(now);
        Some(then)
    }
}

#[cfg(test)]
mod tests {
    use super::History;

    #[test]
    fn changes_are_undone_and_done_again() {
        let mut history = History::default();
        history.push(1);
        history.push(2);
        assert_eq!(history.undo(3), Some(2));
        assert_eq!(history.undo(2), Some(1));
        assert_eq!(history.undo(1), None);
        assert_eq!(history.redo(1), Some(2));
        // Another change is the end of what could be done again.
        history.push(2);
        assert!(!history.can_redo());
        assert_eq!(history.undo(7), Some(2));
    }

    #[test]
    fn changes_that_change_nothing_are_no_steps() {
        let mut history = History::default();
        history.push(1);
        history.push(1);
        assert_eq!(history.undo(1), None);
        assert!(!history.can_undo() && !history.can_redo());
    }
}
