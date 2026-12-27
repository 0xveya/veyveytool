# veyveytool-ds1

Dark Souls Remastered (1.01 through 1.03.1).

- **Practice (`player`, `target`, `practice`, `utility`, `state`)**: no death,
  infinite stamina and items, speed controls, target HP and speed, position
  slots, heal over time and the SilkySouls hotkey actions.
- **Repeat act (`repeat_act`)**: hooks that make the locked target repeat one
  act, for practising a single attack.
- **Boss phases (`phases`)**: which phase the target is in, and putting it into
  another one. Not tried in the game yet.
- **Travel and items (`travel`, `item`, `event`)**: bonfire and boss warps, event
  flags, item spawns and startup spawns on a new game.
- **Noclip and debug draws (`noclip`, `debug_draw`)**: free movement with
  keyboard or triggers, collision and sound view draws.
- **Skin color (`skin`)**: turns an RGB color into the character's body color
  and back.
- **Camera (`camera`, `camera.tsv`)**: free camera, HUD toggle and model hiding
  for the Camera tab.
- **Menus and scripts (`menu`, `script`)**: open shops and menus, run event and
  talk scripts.
- **Counting hits (`hits`)**: which places in the game to hook so that hits on
  the player are counted, for 1.03.0 and 1.03.1 (`src/hits.tsv`, routines in
  `src/resources/asm_hits`).

Offsets per version live in `src/offsets/versions.tsv`; assembled hooks are in
`src/resources`. [FEATURE_PARITY.md](FEATURE_PARITY.md) tracks coverage against
SilkySouls.

Runtime verification was done on Steam DSR 1.03.1 under Proton (older layouts
are not live-tested; Disable Events is restricted to 1.03.1, and Prepare to Die
Edition is not supported). Heal over time restores 3.3% of max HP every 64 ms.
Skin colors take effect on the next loading screen (or via **Reload area**),
and each character's original coefficients are backed up in
`darksouls1-skin-originals.toml` before the first change.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits). Practice
tools port [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT, Shilkey;
license kept in [`src/resources/LICENSE.SilkySouls`](src/resources/LICENSE.SilkySouls)),
with memory layout references from
[DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget). Changing the skin color
was the idea of goofball564's
[DSSkinColorRandomizer](https://github.com/goofball564/DSSkinColorRandomizer),
which showed where the game keeps it. The colors themselves are worked out from
the game's own face data (`mise run skin:model`).

How hits are counted ports
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT,
Shilkey/borgCode; license kept in
[`src/resources/LICENSE.AutoHitCounter`](src/resources/LICENSE.AutoHitCounter)).
