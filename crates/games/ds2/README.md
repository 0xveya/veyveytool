# veyveytool-ds2

Dark Souls II, both the original release (1.0.10) and Scholar of the First Sin
(1.03).

- **Practice (`player`, `target`, `utility`, `chr_ctrl`, `speffect`)**: no death,
  no damage, no hit, one shot, stats, souls, stamina, speed, special effects,
  position slots (`place`), and the target's HP, resistances and current attack.
- **Switches (`code_switch`, `health`)**: `code_switch` swaps a few bytes of game
  code and only touches bytes it knows; `health` holds the flags that the
  `keep_health` and `one_shot` hooks read.
- **Travel and progress (`travel`, `bonfire`, `event`, `covenant`, `item`)**:
  bonfire warps, unlocking bonfires, event flags, covenants and item spawns.
- **Enemy AI (`event::esd`)**: reads the live ezstate (ESD) state of enemies for
  the Bosses & AI views.
- **Camera (`camera`, `camera.tsv`)**: free camera, HUD toggle, game speed and
  hiding the player model (the model tint's alpha, found on Scholar 1.03).
- `menu`, `utils`: shops, menus and small helpers.

Each release has its own signatures and assembly: `resources/vanilla_patterns.tsv`
with `resources/asm_vanilla`, and `resources/scholar_patterns.tsv` with
`resources/asm_scholar`.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) as a reference, and addresses from [SilkySouls2](https://github.com/borgCode/SilkySouls2) (MIT).
