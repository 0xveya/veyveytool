# veyveytool-ds2

Dark Souls II, both the original release (1.0.10 to 1.0.12) and Scholar of the
First Sin (1.0.1 to 1.0.3).

- **Practice (`player`, `target`, `utility`, `chr_ctrl`, `speffect`)**: no death,
  no damage, no hit, one shot, stats, souls, stamina, speed, special effects,
  position slots (`place`), and the target's HP, resistances and current attack.
- **Switches (`code_switch`, `health`)**: `code_switch` swaps a few bytes of game
  code and only touches bytes it knows; `health` holds the flags that the
  `keep_health` and `one_shot` hooks read.
- **Boss phases (`phases`)**: which phase the target is in, and putting it into
  another one by its health. Not tried in the game yet.
- **Travel and progress (`travel`, `bonfire`, `event`, `covenant`, `item`)**:
  bonfire warps, unlocking bonfires, event flags, covenants and item spawns.
- **Enemy AI (`event::esd`)**: reads the live ezstate (ESD) state of enemies for
  the Bosses & AI views.
- **Camera (`camera`, `camera.tsv`)**: free camera, HUD toggle, game speed and
  hiding the player model (the model tint's alpha, found on Scholar 1.03).
- `menu`, `utils`: shops, menus and small helpers.
- **Counting hits (`hits`)**: which places in the game to hook so that hits on
  the player are counted, for 1.0.11 and 1.0.12, and Scholar of the First Sin
  1.0.2 and 1.0.3 (`src/hits.tsv`, routines in `src/resources/asm_hits_*`).

Each release has its own signatures and assembly: `resources/vanilla_patterns.tsv`
with `resources/asm_vanilla`, and `resources/scholar_patterns.tsv` with
`resources/asm_scholar`.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) as a reference, and addresses from [SilkySouls2](https://github.com/borgCode/SilkySouls2) (MIT).

How hits are counted, `NoBabyJumps` and `DisableDoubleClick` port
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT,
Shilkey/borgCode; license kept in
[`src/resources/LICENSE.AutoHitCounter`](src/resources/LICENSE.AutoHitCounter)).
