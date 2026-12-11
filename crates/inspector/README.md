# veyveytool-inspector

The data side of **Bosses & AI**: pick a boss or enemy of an installed game
and read its AI, animations and model straight from the game files (loose for
DSR, single-file archive reads for the rest via `veyveytool-unpacker`).

- `Title`, `Installation`: supported games, every Steam copy (Linux, Windows,
  macOS; leftover folders of uninstalled copies are ignored) plus manually
  added folders (Lutris, standalone), each with its own identity, and the
  folder chosen per game.
- `Catalog`: enemies with names and battle script ids; `load` decompiles the
  battle scripts (following sub-goal scripts; Dark Souls II's ezstate AI via
  `veyveytool-esd`) and reads the TAE.
- `model` (feature `viewer3d`): FLVER model, textures (TPFs, DS1 split
  binders, Elden Ring MATBINs), Havok skeleton or Dark Souls II morpheme rig,
  animation index, attack params and NpcParam display masks;
  `Model::active_at` gives the attack and common-behavior hitboxes active
  at a moment, and simulates every bullet fired so far: from its dummy poly
  at the event, fanned and pitched, flying at its speed until its life,
  distance or the ground ends it, leaving bullets along its path and
  exploding where it lands, growing over its spread time, colored by the
  damage it deals.
- `effects` (feature `viewer3d`, Elden Ring): `Catalog::effects` loads the
  effects an enemy's animations and bullets spawn (the chr's own binder, the
  common and DLC ones, following references) with their textures;
  `Model::active_at` plays them as particles on their dummy polys and bullets.
- Name tables: `data/ds2s.tsv` and `data/er.tsv` from the gubtool fork
  (GPL-3.0); `data/ds1r.tsv` and `data/ds3.tsv` are boss tables written for
  this project.

Example: `inspect <game dir> [enemy]` (`DUMP=1` for pseudo-Lua), `model <game
dir> <chr>`. The CLI equivalent is `veyveytool inspect … [--check | --tree | --render ID | --gif ID,… | --extract PATH]`.
