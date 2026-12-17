# veyveytool-ds3

Dark Souls III, from the launch patch through 1.15.2.

- **Practice (`player`, `target`, `chr_ins`, `utility`)**: no death, stats,
  souls, speed, target HP and position slots.
- **Travel and items (`travel`, `event`, `item`)**: bonfire and boss warps, event
  flags and item spawns.
- **Enemy AI (`esd`)**: live ezstate (ESD) state for the Bosses & AI views.
- **Camera (`camera`, `camera.tsv`)**: free camera, HUD toggle and Hide player.
  On 1.13 and newer the player model is faded out; on 1.12 and older Hide player
  makes enemies unable to see or hear you instead.
- `utils`: shops, menus and talk scripts.

Offsets per version live in `src/offsets/module_offsets/versions.tsv`.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), rebuilt from
the [gubtool](https://github.com/scolopendraa/gubtool) fork (GPL-3.0).
