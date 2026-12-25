use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Behind by more than this, it goes on from where it is instead of running to
/// catch up.
const LATE: Duration = Duration::from_millis(250);

/// The frames of an animation that are ready, and when the next one is due.
/// What a frame is doesn't matter here.
pub struct Reel<F> {
    /// The one that's shown comes first.
    ready: VecDeque<(F, Duration)>,
    /// When the next one is due. `None` while it stands still.
    due: Option<Instant>,
    /// It has all of them, so they go around.
    is_whole: bool,
}

impl<F: Clone> Reel<F> {
    /// It stands still at this frame.
    pub fn new(frame: F, lasts: Duration) -> Self {
        Self {
            ready: [(frame, lasts)].into(),
            due: None,
            is_whole: false,
        }
    }

    /// All frames, starting with the first.
    pub fn whole(frames: impl IntoIterator<Item = (F, Duration)>) -> Option<Self> {
        let ready: VecDeque<_> = frames.into_iter().collect();
        (!ready.is_empty()).then_some(Self {
            ready,
            due: None,
            is_whole: true,
        })
    }

    pub fn shown(&self) -> &F {
        &self.ready[0].0
    }

    /// The frames that come after the ones it has.
    pub fn add(&mut self, frames: impl IntoIterator<Item = (F, Duration)>) {
        self.ready.extend(frames);
    }

    /// How many frames are ready after the one that's shown.
    pub fn ahead(&self) -> usize {
        self.ready.len() - 1
    }

    pub fn is_whole(&self) -> bool {
        self.is_whole
    }

    /// When it has to be looked at again, once it plays.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Goes on to the frame that's shown at this time, or starts to. Gives back
    /// the frames that were shown until now.
    pub fn play(&mut self, now: Instant) -> Vec<F> {
        let mut due = self.due.unwrap_or(now + self.ready[0].1);
        let mut gone = Vec::new();
        while due <= now && self.ready.len() > 1 {
            let Some(last) = self.ready.pop_front() else {
                break;
            };
            gone.push(last.0.clone());
            if self.is_whole {
                self.ready.push_back(last);
            }
            if due + LATE < now {
                due = now;
            }
            due += self.ready[0].1;
        }
        self.due = Some(due);
        gone
    }

    /// Stands still, and goes on from here the next time.
    pub fn rest(&mut self) {
        self.due = None;
    }

    /// Stands still at the frame that's shown and gives back the others.
    pub fn unload(&mut self) -> Vec<F> {
        self.rest();
        self.is_whole = false;
        self.ready.drain(1..).map(|(frame, _)| frame).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Reel;
    use std::time::{Duration, Instant};

    const fn ms(time: u64) -> Duration {
        Duration::from_millis(time)
    }

    #[test]
    fn frames_are_shown_as_long_as_they_say_over_and_over() {
        let mut reel = Reel::whole([('a', ms(100)), ('b', ms(20)), ('c', ms(50))]).unwrap();
        let start = Instant::now();
        assert!(reel.play(start).is_empty());
        let mut at = |time| {
            let gone = reel.play(start + ms(time));
            (*reel.shown(), gone)
        };
        assert_eq!(at(99), ('a', vec![]));
        assert_eq!(at(100), ('b', vec!['a']));
        assert_eq!(at(125), ('c', vec!['b']));
        // Late by one frame, but still in time.
        assert_eq!(at(275), ('b', vec!['c', 'a']));
        assert_eq!(at(290), ('c', vec!['b']));
        assert_eq!(reel.due(), Some(start + ms(340)));
    }

    #[test]
    fn a_long_pause_is_not_caught_up_with() {
        let mut reel = Reel::whole([('a', ms(10)), ('b', ms(10)), ('c', ms(10))]).unwrap();
        let start = Instant::now();
        reel.play(start);
        assert_eq!(reel.play(start + ms(5000)), ['a']);
        assert_eq!(reel.due(), Some(start + ms(5010)));
        reel.rest();
        assert!(reel.play(start + ms(9000)).is_empty());
        assert_eq!(*reel.shown(), 'b');
    }

    #[test]
    fn it_waits_for_frames_that_are_not_decoded_yet() {
        let mut reel = Reel::new('a', ms(10));
        let start = Instant::now();
        reel.play(start);
        assert!(reel.play(start + ms(30)).is_empty());
        assert_eq!((*reel.shown(), reel.ahead()), ('a', 0));
        reel.add([('b', ms(10)), ('c', ms(40))]);
        assert_eq!(reel.play(start + ms(35)), ['a', 'b']);
        assert_eq!((*reel.shown(), reel.ahead()), ('c', 0));
        // Frames that were shown aren't kept.
        assert!(reel.play(start + ms(99)).is_empty());
        reel.add([('d', ms(10)), ('e', ms(10))]);
        assert_eq!(reel.unload(), ['d', 'e']);
        assert_eq!((*reel.shown(), reel.due()), ('c', None));
    }
}
