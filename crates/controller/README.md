# veyveytool-controller

Recognizes controller hotkeys from normalized button events: chords such as
R1+R2 held together and sequences such as R1 twice or Select then R1+R2. It
reads no devices and runs nothing; a backend feeds it events and the app
routes the binding ids it returns to its own typed commands.

```rust
use std::time::Duration;
use veyveytool_controller::{Button::*, DeviceId, Event, Gesture, Recognizer, Source, Timing};

let mut r = Recognizer::new(
    vec![
        ("no-death", Gesture::chord(&[R1, R2])),
        ("warp", Gesture::sequence(&[&[R1], &[R1]])),
    ],
    Timing::default(), // 150 ms chord window, 400 ms between steps
)?;
let fired = r.event(Event {
    device: DeviceId(1),
    source: Source::Physical,
    button: R1,
    pressed: true,
    at: Duration::from_millis(0),
});
// Call `r.tick(now)` when `r.next_deadline()` passes: a binding that is the
// start of a longer one fires only once the longer one is ruled out.
```

- **Steps:** a step is the set of buttons held when a button goes down. A
  chord is one step; a sequence is several, each started within
  `Timing::step_gap` of the previous one.
- **No repeats:** holding a chord fires it once. Releasing one of its buttons
  and pressing it again fires it again. Releases never fire anything.
- **Ambiguity:** R1 versus R1+R2 waits `chord_window` (or until R1 is let go).
  R1 versus R1 twice waits `step_gap`. The longer binding wins when it
  completes.
- **Recovery:** a press that continues nothing starts a new sequence, so a
  stray button doesn't block the next gesture.
- **Devices:** `Source::Synthetic` (the app's own virtual pad) is ignored.
  During a gesture only the device that started it counts, so Steam Input's
  virtual pad mirroring a physical controller never triggers twice. A chord
  must come from one device.
- `Recognizer::new` refuses empty bindings and two bindings with the same
  gesture.

- **Reading controllers** (feature `listen`): `listen(bindings, timing, sender)`
  reads every controller through gilrs (evdev on Linux, XInput and
  Windows.Gaming.Input on Windows) on a background thread and sends
  `Signal::Fired(id)`, raw `Signal::Event`s and `Signal::Failed`. `PadReader`
  polls instantaneous `PadState` (buttons, both sticks and both triggers) from
  the most recently active non-synthetic controller, used by `veyveytool-core`'s
  camera worker. Steam Input's virtual pads (Valve's vendor id) are
  `Source::Virtual`; a pad whose name contains "veyveytool" is
  `Source::Synthetic`. Dropping the `Listener` stops it.
- **Recording**: `Recorder` turns presses into a `Gesture` once every button
  has been let go for `step_gap`, for binding fields.
- **Text**: `Gesture` parses and prints `"Select, R1+R2"`; button names accept
  common aliases (RB, LT, Cross, Back...).

`cargo run -p veyveytool-controller --features listen --example watch -- "R1+R2"`
prints what a controller sends and what it triggers; run unit tests with
`cargo test --locked -p veyveytool-controller`. The desktop app uses this
for controller hotkeys in Settings → Global hotkeys and for gamepad camera
control.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Hardware
gamepad polling uses [gilrs](https://gitlab.com/gilrs-project/gilrs).
