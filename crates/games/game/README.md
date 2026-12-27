# veyveytool-game

What every game crate shares.

- **Commands (`command`, `command_registry`, `macros`)**: typed toggle, action
  and value commands with their display name, CLI name and argument kind; each
  game registers its commands once and the app, the CLI, hotkeys and
  `veyveytool agent` all run the same objects.
- **Pointer caches (`pointer_cache`, `obj_ref`)**: resolved base pointers and
  game objects kept per attach and cleared when the game reloads. A cache is a
  fixed, cache-line-aligned array indexed by the key enum
  (`pointer_key_index!`), so a lookup is an index and a compare.
- **Attach options (`config`)**: per-game options applied when attaching
  (Dark Souls II, Dark Souls III, Elden Ring, Bloodborne), with typed errors.
- **Counting hits (`hits`)**: hooks a game's own hit handling so that each hit
  on the player adds one to a counter in the game's memory. They go in all or
  none, only over code that's known, and come out again. A game crate gives the
  routines and a table with their places per version.
- **Boss phases (`phases`)**: which phase a boss is in, which ones it can be
  forced into, and the steps that do it. A game crate gives a table of its bosses
  and how to reach a character.
- `act_array`, `event_log`, `event_flags`, `map_flags`: act lists for the
  repeat-act tools, the in-game event log reader and where games keep their
  event flags.
- `code_switch`, `warp`, `restore`: switches that change a few known bytes of
  game code, what warping to a position needs, and switches that a loading
  screen makes a game forget.

## Testing

```sh
cargo test --locked -p veyveytool-game
```

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) as a reference.
