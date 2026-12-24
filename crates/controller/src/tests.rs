use super::*;
use Button::*;

const PAD: DeviceId = DeviceId(1);
const STEAM: DeviceId = DeviceId(2);

struct Run {
    r: Recognizer<&'static str>,
    fired: Vec<(&'static str, u64)>,
}

impl Run {
    fn new(bindings: &[(&'static str, Gesture)]) -> Self {
        Self {
            r: Recognizer::new(bindings.to_vec(), Timing::default()).unwrap(),
            fired: Vec::new(),
        }
    }

    fn send(&mut self, device: DeviceId, source: Source, button: Button, pressed: bool, ms: u64) {
        let at = Duration::from_millis(ms);
        for id in self.r.event(Event {
            device,
            source,
            button,
            pressed,
            at,
        }) {
            self.fired.push((id, ms));
        }
    }

    fn down(&mut self, button: Button, ms: u64) {
        self.send(PAD, Source::Physical, button, true, ms);
    }

    fn up(&mut self, button: Button, ms: u64) {
        self.send(PAD, Source::Physical, button, false, ms);
    }

    fn tap(&mut self, button: Button, ms: u64) {
        self.down(button, ms);
        self.up(button, ms + 40);
    }

    /// Advance time the way a caller would, by the recognizer's deadline.
    fn wait(&mut self, ms: u64) {
        let until = Duration::from_millis(ms);
        while let Some(deadline) = self.r.next_deadline().filter(|d| *d <= until) {
            for id in self.r.tick(deadline) {
                self.fired.push((id, deadline.as_millis() as u64));
            }
        }
        for id in self.r.tick(until) {
            self.fired.push((id, ms));
        }
    }

    fn ids(&self) -> Vec<&'static str> {
        self.fired.iter().map(|(id, _)| *id).collect()
    }
}

#[test]
fn chord_fires_once_while_held_and_rearms_after_a_release() {
    let mut run = Run::new(&[("both", Gesture::chord(&[R1, R2]))]);
    run.down(R1, 0);
    run.down(R2, 30);
    run.down(R2, 60); // key repeat
    run.wait(1000);
    assert_eq!(run.ids(), ["both"]);
    run.up(R2, 1100);
    run.down(R2, 1200);
    assert_eq!(run.ids(), ["both", "both"]);
}

#[test]
fn chord_buttons_may_arrive_slowly() {
    let mut run = Run::new(&[("both", Gesture::chord(&[R1, R2]))]);
    run.down(R1, 0);
    run.down(R2, 900);
    assert_eq!(run.fired, [("both", 900)]);
}

#[test]
fn smaller_chord_waits_for_the_bigger_one() {
    let bindings = [
        ("r1", Gesture::chord(&[R1])),
        ("both", Gesture::chord(&[R1, R2])),
    ];
    // R2 joins within the window: only the bigger chord.
    let mut run = Run::new(&bindings);
    run.down(R1, 0);
    run.down(R2, 60);
    run.wait(2000);
    assert_eq!(run.ids(), ["both"]);
    // R1 alone, held: fires once the window passes.
    let mut run = Run::new(&bindings);
    run.down(R1, 0);
    run.wait(2000);
    assert_eq!(run.fired, [("r1", 150)]);
    // R1 tapped: fires on release, without waiting out the window.
    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    assert_eq!(run.fired, [("r1", 40)]);
}

#[test]
fn smaller_chord_still_fires_when_another_button_joins() {
    let mut run = Run::new(&[
        ("r1", Gesture::chord(&[R1])),
        ("both", Gesture::chord(&[R1, R2])),
    ]);
    run.down(R1, 0);
    run.down(L1, 50); // not part of any binding with R1
    run.wait(2000);
    assert_eq!(run.ids(), ["r1"]);
}

#[test]
fn double_tap_sequence() {
    let mut run = Run::new(&[("twice", Gesture::sequence(&[&[R1], &[R1]]))]);
    run.tap(R1, 0);
    run.tap(R1, 100); // fast: still two steps
    assert_eq!(run.fired, [("twice", 100)]);
    // Too slow: the first tap expired.
    run.tap(R1, 1000);
    run.tap(R1, 1500);
    assert_eq!(run.ids(), ["twice"]);
    run.tap(R1, 1700);
    assert_eq!(run.ids(), ["twice", "twice"]);
}

#[test]
fn single_waits_for_double_and_double_beats_single() {
    let bindings = [
        ("once", Gesture::chord(&[R1])),
        ("twice", Gesture::sequence(&[&[R1], &[R1]])),
    ];
    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    run.tap(R1, 200);
    run.wait(3000);
    assert_eq!(run.ids(), ["twice"]);
    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    assert!(run.fired.is_empty(), "waits for a second tap");
    run.wait(3000);
    assert_eq!(run.fired, [("once", 400)]);
}

#[test]
fn single_chord_and_double_on_one_button_all_work() {
    let bindings = [
        ("one", Gesture::chord(&[R1])),
        ("both", Gesture::chord(&[R1, R2])),
        ("twice", Gesture::sequence(&[&[R1], &[R1]])),
    ];
    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    run.wait(1000);
    assert_eq!(run.ids(), ["one"]);

    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    run.tap(R1, 150);
    run.wait(1000);
    assert_eq!(run.ids(), ["twice"]);

    let mut run = Run::new(&bindings);
    run.down(R1, 0);
    run.down(R2, 30);
    run.wait(1000);
    assert_eq!(run.ids(), ["both"]);

    // Held too long to grow, but not to be the first of two.
    let mut run = Run::new(&bindings);
    run.down(R1, 0);
    run.wait(200);
    run.up(R1, 210);
    run.tap(R1, 280);
    run.wait(1000);
    assert_eq!(run.ids(), ["twice"]);
}

#[test]
fn a_sequence_left_halfway_runs_what_its_steps_do() {
    let bindings = [
        ("one", Gesture::chord(&[R1])),
        ("thrice", Gesture::sequence(&[&[R1], &[R1], &[R1]])),
        ("r1 l1", Gesture::sequence(&[&[R1], &[L1]])),
    ];
    let taps = |buttons: &[Button]| {
        let mut run = Run::new(&bindings);
        for (at, button) in (0..).step_by(200).zip(buttons) {
            run.tap(*button, at);
        }
        run.wait(5000);
        run.ids()
    };
    assert_eq!(taps(&[R1, R1, R1]), ["thrice"]);
    assert_eq!(taps(&[R1, R1]), ["one", "one"]);
    assert_eq!(taps(&[R1, R1, South]), ["one", "one"]);
    // The end of what didn't finish can start something else.
    assert_eq!(taps(&[R1, R1, L1]), ["one", "r1 l1"]);
    assert_eq!(taps(&[South, R1, R1, R1, R1]), ["thrice", "one"]);
}

#[test]
fn sequence_with_a_chord_step() {
    let mut run = Run::new(&[("menu", Gesture::sequence(&[&[Select], &[R1, R2]]))]);
    run.tap(Select, 0);
    run.down(R1, 200);
    run.down(R2, 230);
    assert_eq!(run.fired, [("menu", 230)]);
}

#[test]
fn a_stray_press_starts_over_instead_of_blocking() {
    let bindings = [
        ("once", Gesture::chord(&[R1])),
        ("twice", Gesture::sequence(&[&[R1], &[R1]])),
        ("l1", Gesture::chord(&[L1])),
    ];
    let mut run = Run::new(&bindings);
    run.tap(R1, 0);
    run.tap(L1, 100); // ends the R1 sequence: R1 fires, then L1
    assert_eq!(run.ids(), ["once", "l1"]);
    let mut run = Run::new(&[("twice", Gesture::sequence(&[&[R1], &[R1]]))]);
    run.tap(South, 0);
    run.tap(R1, 100);
    run.tap(R1, 200);
    assert_eq!(run.ids(), ["twice"]);
}

#[test]
fn synthetic_input_never_triggers() {
    let mut run = Run::new(&[("r1", Gesture::chord(&[R1]))]);
    run.send(PAD, Source::Synthetic, R1, true, 0);
    run.send(PAD, Source::Synthetic, R1, false, 40);
    assert!(run.fired.is_empty());
}

#[test]
fn a_mirroring_device_does_not_trigger_twice() {
    let mut run = Run::new(&[("twice", Gesture::sequence(&[&[R1], &[R1]]))]);
    // Steam Input repeats every physical event on its virtual pad.
    for (ms, pressed) in [(0, true), (40, false), (120, true), (160, false)] {
        run.send(PAD, Source::Physical, R1, pressed, ms);
        run.send(STEAM, Source::Virtual, R1, pressed, ms + 2);
    }
    assert_eq!(run.ids(), ["twice"]);
    // Between gestures either device may start the next one.
    run.wait(2000);
    for (ms, pressed) in [(2000, true), (2040, false), (2100, true), (2140, false)] {
        run.send(STEAM, Source::Virtual, R1, pressed, ms);
    }
    assert_eq!(run.ids(), ["twice", "twice"]);
}

#[test]
fn a_pad_that_vanishes_does_not_block_the_others() {
    let mut run = Run::new(&[
        ("r1", Gesture::chord(&[R1])),
        ("both", Gesture::chord(&[R1, R2])),
    ]);
    run.down(R1, 0);
    run.r.disconnect(PAD);
    run.wait(1000);
    assert!(run.ids().is_empty());
    run.send(STEAM, Source::Virtual, R1, true, 1100);
    run.send(STEAM, Source::Virtual, R2, true, 1120);
    assert_eq!(run.ids(), ["both"]);
    // Back again, the pad holds nothing.
    run.send(STEAM, Source::Virtual, R1, false, 1200);
    run.send(STEAM, Source::Virtual, R2, false, 1200);
    run.wait(2000);
    run.down(R1, 2100);
    run.wait(3000);
    assert_eq!(run.ids(), ["both", "r1"]);
}

#[test]
fn chords_need_one_device() {
    let mut run = Run::new(&[("both", Gesture::chord(&[R1, R2]))]);
    run.send(PAD, Source::Physical, R1, true, 0);
    run.send(STEAM, Source::Virtual, R2, true, 10);
    assert!(run.fired.is_empty());
}

#[test]
fn invalid_bindings_are_refused() {
    let r = Recognizer::new(
        vec![
            ("a", Gesture::chord(&[R1, R2])),
            ("b", Gesture::chord(&[R2, R1])),
        ],
        Timing::default(),
    );
    assert_eq!(
        r.err().unwrap().to_string(),
        "bindings 1 and 2 both use R1+R2"
    );
    assert!(Recognizer::new(vec![("a", Gesture::chord(&[]))], Timing::default()).is_err());
    assert!(Recognizer::new(vec![("a", Gesture::sequence(&[]))], Timing::default()).is_err());
}

#[test]
fn deadlines_only_while_something_waits() {
    let mut run = Run::new(&[
        ("once", Gesture::chord(&[R1])),
        ("twice", Gesture::sequence(&[&[R1], &[R1]])),
    ]);
    assert_eq!(run.r.next_deadline(), None);
    run.tap(R1, 0);
    assert_eq!(run.r.next_deadline(), Some(Duration::from_millis(400)));
    run.wait(1000);
    assert_eq!(run.r.next_deadline(), None);
    assert_eq!(
        Gesture::sequence(&[&[Select], &[R1, R2]]).to_string(),
        "Select, R1+R2"
    );
}

#[test]
fn timing_round_trips_as_config() {
    let text = serde_json::to_string(&Timing::default()).unwrap();
    assert_eq!(
        serde_json::from_str::<Timing>(&text).unwrap(),
        Timing::default()
    );
}

#[test]
fn gestures_parse_from_text_and_back() {
    let gesture: Gesture = "select, rb+RT".parse().unwrap();
    assert_eq!(gesture, Gesture::sequence(&[&[Select], &[R1, R2]]));
    assert_eq!(gesture.to_string(), "Select, R1+R2");
    assert_eq!("Cross".parse::<Gesture>().unwrap().to_string(), "A");
    assert!("R1+Z".parse::<Gesture>().unwrap_err().contains("\"Z\""));
    assert!("".parse::<Gesture>().is_err());
    assert!("R1,,R2".parse::<Gesture>().is_err());
}

fn record(recorder: &mut Recorder, button: Button, pressed: bool, ms: u64) {
    recorder.event(Event {
        device: PAD,
        source: Source::Physical,
        button,
        pressed,
        at: Duration::from_millis(ms),
    });
}

#[test]
fn recorder_captures_chords_and_sequences() {
    let ms = Duration::from_millis;
    // A chord pressed together.
    let mut r = Recorder::new(Timing::default());
    record(&mut r, R1, true, 0);
    record(&mut r, R2, true, 40);
    assert_eq!(r.finish(ms(5000)), None, "still held");
    record(&mut r, R1, false, 300);
    record(&mut r, R2, false, 320);
    assert_eq!(r.finish(ms(500)), None, "may still continue");
    assert_eq!(r.finish(ms(720)).unwrap().to_string(), "R1+R2");
    // A double tap, then a chord step.
    let mut r = Recorder::new(Timing::default());
    for at in [0, 150] {
        record(&mut r, R1, true, at);
        record(&mut r, R1, false, at + 50);
    }
    record(&mut r, Select, true, 400);
    record(&mut r, Start, true, 420);
    record(&mut r, Select, false, 500);
    record(&mut r, Start, false, 500);
    assert_eq!(
        r.finish(ms(1000)).unwrap().to_string(),
        "R1, R1, Select+Start"
    );
    // The app's own virtual pad is ignored.
    let mut r = Recorder::new(Timing::default());
    r.event(Event {
        device: STEAM,
        source: Source::Synthetic,
        button: R1,
        pressed: true,
        at: ms(0),
    });
    assert_eq!(r.finish(ms(5000)), None);
}

#[test]
fn letting_go_of_another_controller_does_not_choose_it() {
    let mut r = Recorder::new(Timing::default());
    r.event(Event {
        device: STEAM,
        source: Source::Virtual,
        button: L1,
        pressed: false,
        at: Duration::ZERO,
    });
    record(&mut r, R1, true, 10);
    record(&mut r, R1, false, 60);
    let gesture = r.finish(Duration::from_millis(1000)).unwrap();
    assert_eq!(gesture.to_string(), "R1");
}

#[test]
fn recording_starts_over_when_the_pad_vanishes() {
    let mut r = Recorder::new(Timing::default());
    record(&mut r, R1, true, 0);
    r.disconnect(STEAM);
    r.disconnect(PAD);
    assert_eq!(r.finish(Duration::from_millis(5000)), None);
    for (pressed, at) in [(true, 6000), (false, 6050)] {
        r.event(Event {
            device: STEAM,
            source: Source::Virtual,
            button: L1,
            pressed,
            at: Duration::from_millis(at),
        });
    }
    // What was recorded in full stays, also without the pad.
    r.disconnect(STEAM);
    let gesture = r.finish(Duration::from_millis(7000)).unwrap();
    assert_eq!(gesture.to_string(), "L1");
}

#[cfg(feature = "listen")]
#[test]
fn a_waiting_chord_fires_while_a_stick_keeps_moving() {
    use crate::listen::{Input, Reader, Signal};
    let (send, signals) = std::sync::mpsc::channel();
    // R1 waits a moment in case R2 follows.
    let bindings = vec![
        ("r1", Gesture::chord(&[R1])),
        ("both", Gesture::chord(&[R1, R2])),
    ];
    let mut reader = Reader {
        recognizer: Recognizer::new(bindings, Timing::default()).unwrap(),
        sources: Vec::new(),
        send,
    };
    let mut step = |input, at| {
        reader
            .step(Some((0usize, input)), Duration::from_millis(at), |_| {
                Source::Physical
            })
            .unwrap();
        signals
            .try_iter()
            .any(|signal| matches!(signal, Signal::Fired("r1")))
    };
    assert!(!step(Input::Button(R1, true), 0));
    // Never a pause between events that would let the listener time out.
    assert!((1..=400).any(|at| step(Input::Other, at * 5)));
}
