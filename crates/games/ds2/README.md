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
- **Counting hits (`hits`)**: which places in the game to hook so that hits on
  the player are counted, for 1.0.11 and 1.0.12, and Scholar of the First Sin
  1.0.2 and 1.0.3 (`src/hits.tsv`, routines in `src/resources/asm_hits_*`).

Each release has its own signatures and assembly: `resources/vanilla_patterns.tsv`
with `resources/asm_vanilla`, and `resources/scholar_patterns.tsv` with
`resources/asm_scholar`.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using [gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) as a reference.

How hits are counted ports
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT,
Shilkey/borgCode; license kept in
[`src/resources/LICENSE.AutoHitCounter`](src/resources/LICENSE.AutoHitCounter)).
