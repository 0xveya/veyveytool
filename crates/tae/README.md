# veyveytool-tae

FromSoftware TAE animation event files (DS1/DSR, DS2, DS3, Sekiro, Elden Ring): animations, timed events with start/end times and parameters, and Dark Souls event semantics (attack behaviors, i-frames, hyper armor, parry and cancel windows, movement) grouped into timeline categories.

## Performance

- `Event.params` stores up to 16 parameter bytes inline (`SmallVec<[u8; 16]>`), eliminating per-event heap allocations across thousands of events per character.
- `category(event, flavor)` classifies events with zero string allocations (used by `Animation::active_length` in a single pass and by thumbnail/timeline queries).
- Pre-validates animation and event header tables with `Reader::table`, advances sequentially, and skips sorting when events are already ordered.

Examples: `dump <anibnd|tae>`, `judges <anibnd> <anim id>`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) (GPL-3.0) — TAE event meanings and templates.
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) / [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) (GPL-3.0) — TAE container layout across generations.
