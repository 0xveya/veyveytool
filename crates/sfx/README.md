# veyveytool-sfx

Plays an Elden Ring effect (`veyveytool-fxr`) at any moment, statelessly: for
an age and a transform it returns the particles alive as `Sprite`s (center,
size, rotation, HDR color, texture id, blend mode, sprite sheet frame, and a
plane for flat ones).

- Emitters: one-time, periodic and equal-distance emission (capped per node),
  delays, durations and a stop time (the TAE event's end), shapes and spread.
- Movement: speed, acceleration and gravity integrated per particle,
  node translation, spin and speed chained through parent nodes, attach modes
  (follow the dummy poly or stay where emitted), node emitters copying whole
  sub-effects.
- Appearances: billboards, multi-texture billboards, point sprites, lines
  and tracers stretched along their velocity, and point lights as soft glows.
  Colors multiply the action's color properties, its modifiers and the RGB and
  alpha multipliers.

`resources` lists the textures and referenced effects an effect needs, so a
loader can fetch everything up front. The 3D view and Copy GIF draw the
sprites through `veyveytool-viewport` (on the GPU via `veyveytool-gpu`).
Model particles and screen distortion are not drawn.
