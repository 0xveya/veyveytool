# veyveytool-ds1

Dark Souls Remastered (1.01 through 1.03.1).

- **Practice (`player`, `target`, `practice`, `utility`, `state`)**: no death,
  infinite stamina and items, speed controls, target HP and speed, position
  slots, heal over time and the SilkySouls hotkey actions.
- **Repeat act (`repeat_act`)**: hooks that make the locked target repeat one
  act, for practising a single attack.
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

Offsets per version live in `src/offsets/versions.tsv`; assembled hooks are in
`src/resources`. [FEATURE_PARITY.md](FEATURE_PARITY.md) tracks coverage against
SilkySouls.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits). Practice
tools port [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT, Shilkey;
license kept in [`src/resources/LICENSE.SilkySouls`](src/resources/LICENSE.SilkySouls)),
with memory layout references from
[DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget). Skin colors come from
goofball564's [DSSkinColorRandomizer](https://github.com/goofball564/DSSkinColorRandomizer),
which uses AndrovT's Color Picker model.
