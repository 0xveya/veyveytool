# veyveytool-ds3

Dark Souls III, from the launch patch through 1.15.2.

- **Practice (`player`, `target`, `chr_ins`, `utility`)**: no death, no damage,
  no hit, stats, souls, speed and position slots; the target's HP, resistances,
  effects and current act, and repeating an act.
- **Boss phases (`phases`)**: which phase the target is in, and putting it into
  another one, like the four forms of the Soul of Cinder and Gwyn. The table is
  `src/resources/phases.rs`.
- **Travel and items (`travel`, `event`, `item`)**: bonfire and boss warps, event
  flags and item spawns.
- **Enemy AI (`esd`)**: live ezstate (ESD) state for the Bosses & AI views.
- **Camera (`camera`, `camera.tsv`)**: free camera, HUD toggle and Hide player.
  On 1.13 and newer the player model is faded out; on 1.12 and older Hide player
  makes enemies unable to see or hear you instead.
- **Debug draws (`debug_draw`)**: what the game can draw for its developers.
- `utils`: shops, menus and talk scripts.
- **Counting hits (`hits`)**: which places in the game to hook so that hits on
  the player are counted, for 1.03.1 to 1.15.2 (`src/hits.tsv`, routines in
  `src/resources/asm_hits`).

Offsets per version live in `src/offsets/module_offsets/versions.tsv`.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) as a reference, and addresses from [SilkySouls3](https://github.com/borgCode/SilkySouls3) (MIT).

How the Soul of Cinder changes his form and how a character is found by its ID port
SilkySouls3 (Shilkey; license kept in
[`src/resources/LICENSE.SilkySouls3`](src/resources/LICENSE.SilkySouls3)).

How hits are counted and `StutterFix` port
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT,
Shilkey/borgCode; license kept in
[`src/resources/LICENSE.AutoHitCounter`](src/resources/LICENSE.AutoHitCounter)).
