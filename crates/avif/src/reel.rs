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

impl<F> Reel<F> {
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

    /// Adds the rest of the frames after the first, so from now on they go
    /// around.
    pub fn finish(&mut self, frames: impl IntoIterator<Item = (F, Duration)>) {
        self.ready.extend(frames);
        self.is_whole = true;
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

    /// Goes on to the frame that's shown at this time, or starts to. Appends
    /// frames that won't be shown again to `gone` and returns whether the
    /// shown frame changed.
    pub fn play(&mut self, now: Instant, gone: &mut Vec<F>) -> bool {
        let mut due = self.due.unwrap_or(now + self.ready[0].1);
        let mut steps = 0usize;
        while due <= now && self.ready.len() > 1 {
            let Some(last) = self.ready.pop_front() else {
                break;
            };
            if self.is_whole {
                self.ready.push_back(last);
            } else {
                gone.push(last.0);
            }
            steps += 1;
            if due + LATE < now {
                due = now;
            }
            due += self.ready[0].1;
        }
        self.due = Some(due);
        if self.is_whole {
            !steps.is_multiple_of(self.ready.len())
        } else {
            steps > 0
        }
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
        let mut gone = Vec::new();
        assert!(!reel.play(start, &mut gone));
        assert!(gone.is_empty());
        let mut at = |time| {
            let changed = reel.play(start + ms(time), &mut gone);
            (*reel.shown(), changed)
        };
        assert_eq!(at(99), ('a', false));
        assert_eq!(at(100), ('b', true));
        assert_eq!(at(125), ('c', true));
        // Late by one frame, but still in time.
        assert_eq!(at(275), ('b', true));
        assert_eq!(at(290), ('c', true));
        assert_eq!(reel.due(), Some(start + ms(340)));
        // Looping frames stay alive until unloaded.
        assert!(gone.is_empty());
        assert_eq!(reel.unload(), ['a', 'b']);
    }

    #[test]
    fn a_long_pause_is_not_caught_up_with() {
        let mut reel = Reel::whole([('a', ms(10)), ('b', ms(10)), ('c', ms(10))]).unwrap();
        let start = Instant::now();
        let mut gone = Vec::new();
        assert!(!reel.play(start, &mut gone));
        assert!(reel.play(start + ms(5000), &mut gone));
        assert_eq!(*reel.shown(), 'b');
        assert_eq!(reel.due(), Some(start + ms(5010)));
        reel.rest();
        assert!(!reel.play(start + ms(9000), &mut gone));
        assert_eq!(*reel.shown(), 'b');
        assert!(gone.is_empty());
    }

    #[test]
    fn it_waits_for_frames_that_are_not_decoded_yet() {
        let mut reel = Reel::new('a', ms(10));
        let start = Instant::now();
        let mut gone = Vec::new();
        assert!(!reel.play(start, &mut gone));
        assert!(!reel.play(start + ms(30), &mut gone));
        assert!(gone.is_empty());
        assert_eq!((*reel.shown(), reel.ahead()), ('a', 0));
        reel.add([('b', ms(10)), ('c', ms(40))]);
        assert!(reel.play(start + ms(35), &mut gone));
        assert_eq!(gone, ['a', 'b']);
        gone.clear();
        assert_eq!((*reel.shown(), reel.ahead()), ('c', 0));
        // Frames that were shown aren't kept.
        assert!(!reel.play(start + ms(99), &mut gone));
        assert!(gone.is_empty());
        reel.add([('d', ms(10)), ('e', ms(10))]);
        assert_eq!(reel.unload(), ['d', 'e']);
        assert_eq!((*reel.shown(), reel.due()), ('c', None));
    }

    #[test]
    fn finishing_keeps_the_first_frame_and_loops() {
        let mut reel = Reel::new('a', ms(10));
        reel.finish([('b', ms(20)), ('c', ms(30))]);
        assert!(reel.is_whole());
        assert_eq!((*reel.shown(), reel.ahead()), ('a', 2));
        let start = Instant::now();
        let mut gone = Vec::new();
        assert!(!reel.play(start, &mut gone));
        assert!(reel.play(start + ms(10), &mut gone));
        assert_eq!(*reel.shown(), 'b');
        assert!(reel.play(start + ms(30), &mut gone));
        assert_eq!(*reel.shown(), 'c');
        assert!(reel.play(start + ms(60), &mut gone));
        assert_eq!(*reel.shown(), 'a');
        assert!(gone.is_empty());
    }
}
