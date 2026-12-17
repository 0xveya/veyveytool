# veyveytool-ds2

Dark Souls II, both the original release (1.0.10) and Scholar of the First Sin
(1.03).

- **Practice (`player`, `target`, `utility`, `chr_ctrl`, `speffect`)**: no death,
  stats, souls, speed, target HP, special effects and position slots.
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

Written with AI as part of [veyveytool](../../../README.md#credits), rebuilt from
the [gubtool](https://github.com/scolopendraa/gubtool) fork (GPL-3.0).
