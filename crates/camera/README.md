# veyveytool-camera

Game-independent free camera, keyframe paths and overlay marker geometry.
Uses a right-handed, Y-up, local `-Z` forward basis with seconds and radians;
game backends convert to and from their own coordinate system.

Depended on by `veyveytool-core` (the camera worker in
`crates/core/src/camera*`), `veyveytool-storage` (SQLite persistence of paths,
saved poses, quick slots and config) and the root `veyveytool` app (the Camera
tab UI). Depends on `veyveytool-controller` for normalized gamepad `Button`s.

- **Space (`Pose`, `Transform`)**: world or local camera position, unit
  quaternion orientation and vertical FoV (radians); `Transform::apply` and
  `Transform::relative` map between world and player-relative frames.
- **Free camera (`Controller`)**: integrates keyboard, mouse and gamepad
  movement, rotation and FoV with first-order low-pass smoothing that is the
  same at every frame rate, turning as seen on screen while tilted, camera
  lock, gliding quarter-roll / tilt reset and output-only camera shake.
- **Paths (`CameraPath`, `Node`, `Frame`, `Mode`, `Playback`, `State`)**:
  keyframe timelines in `Mode::World` or `Mode::PlayerRelative` space.
  Evaluates centripetal Catmull-Rom position splines, unit-sphere quaternion
  Hermite rotations, smoothstep FoV, wrapped 24-hour time-of-day and game
  speed tracks, with per-node `tension`/`ease`, looping and optional
  arc-length `constant_speed` playback.
- **Sharing (`SharedPath`)**: versioned JSON (`to_json`/`from_json`) and
  deflated base64url share codes (`vvcam1:…`, `to_code`/`from_code`) with
  format, version, game and payload-size validation.
- **Input and config (`Input`, `Gamepad`, `Device`, `Bindings`, `Action`,
  `Chord`, `Settings`, `Config`, `Slot`)**: physical-key edge tracking and
  chord matching for keyboard/mouse and controller bindings, plus three quick
  pose slots.
- **Backend and loop (`CameraBackend`, `MockBackend`, `CameraTool`, `Event`)**:
  `CameraTool::tick` dispatches bindings, steps playback or free-camera
  control, updates game controls (pause, frame step, speed, HUD, lighting
  clock, `Effect`, optional pawn movement) and emits overlay markers through
  `CameraBackend`. `MockBackend` provides an in-memory backend for tests.
- **Overlay geometry (`Marker`, `Style`, `CameraPath::overlay`, `project`)**:
  builds world-space path polylines, keyframe frustums, node labels and
  playhead markers, plus perspective projection to screen pixels.

## Testing

```sh
cargo test --locked -p veyveytool-camera
```

All tests run offline against `MockBackend`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses
[glam](https://github.com/bitshifter/glam-rs) and
[serde](https://serde.rs/).
