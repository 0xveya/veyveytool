# veyveytool-er

Elden Ring (1.02 and newer).

- **Practice (`player`, `target`, `chr_ins`, `utility`)**: no death, stats,
  runes, speed, target HP, poise and stagger, target-only AI, no heal and
  kill everything but the target.
- **Boss practice (`encounter`, `phases`, `ai`)**: force phases and
  act sequences, Rykard without the mega attack, and phase locks and forced
  elemental phases for both Divine Beast Dancing Lion fights.
- **Debug views (`utility`)**: collision draw mode, navigation route, targeting
  views (every enemy, or only those within a distance), map tile and minimap
  draws, event draws and stopping event scripts.
- **Travel and items (`travel`, `item`, `event`, `emevd`)**: grace and block
  warps, event flags, EMEVD commands and item, Ash of War and affinity spawns.
- **Frame rate (`effects`)**: effects without the stack checks of a debug build, on
  by default.
- **Waiting less (`dialogue`, `utility`)**: lines of dialogue can be skipped as fast
  as you press, and questions in menus take the answer at once (1.12 and newer).
- **Hiding Melina (`melina`)**: her model isn't drawn at graces, and she still talks
  (1.08 and newer). Cutscenes draw her in another way, so she's still in those.
- **Camera (`camera`, `camera.tsv`)**: free camera, pause, HUD toggle, time of
  day and sun angle.
- **Boss stats (`fight`, `damage`, `motion`, `casts`)**: what a recorder of boss
  fights reads once per frame, every hit the game works out, what the player's
  animations are, and who belongs to a boss in which phase. Only for 1.17.2.
- **Counting hits (`hits`)**: which places in the game to hook so that hits on
  the player are counted, for 1.02 to 1.17.2 (`src/hits.tsv`, routines in
  `src/resources/asm_hits`).

Offsets for 1.02 through 1.17.2 (2.7.2 in the exe) live in
`src/offsets/module_offsets/versions.tsv`.
Newer controls find their code by signature (`src/scanned.tsv`) so they keep
working on game updates; their hooks are in `src/resources/asm`.

## Testing

```sh
cargo test --locked -p veyveytool-er
```

The tests check that every assembled hook fits its code cave slot.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), using
[gubtool](https://github.com/scolopendraa/gubtool) (GPL-3.0) as an early reference. Many
practice controls, debug views and boss hooks port
[TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT, Shilkey/borgCode;
license kept in [`src/resources/LICENSE.TarnishedTool`](src/resources/LICENSE.TarnishedTool)).

The fix for effects is `FunnyFxrFix` by
[Recycle](https://www.youtube.com/@1recyclebin1), written again in Rust.

How hits are counted and `DisableAchievements` port
[AutoHitCounter](https://github.com/borgCode/AutoHitCounter) (MIT,
Shilkey/borgCode; license kept in
[`src/resources/LICENSE.AutoHitCounter`](src/resources/LICENSE.AutoHitCounter)).
