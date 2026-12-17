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
- `act_array`, `event_log`, `parse_input`: act lists for the repeat-act tools,
  the in-game event log reader and argument parsing for value commands.

## Testing

```sh
cargo test --locked -p veyveytool-game
```

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), rebuilt from
the [gubtool](https://github.com/scolopendraa/gubtool) fork.
