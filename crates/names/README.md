# veyveytool-names

Readable names for the IDs FromSoftware games use, for Dark Souls Remastered,
Dark Souls II: Scholar of the First Sin, Dark Souls III and Elden Ring:

- characters (`c2500` → "Hollow"),
- maps (`m10_01_00_00` → "Undead Burg / Undead Parish"; sub-maps fall back to
  their area),
- objects and Elden Ring assets (`o0105`, `aeg001_003`),
- equipment parts (`wp_a_0100`),
- event flags (where a table exists).

The tables are bundled TSV files under `data/`. The app copies them into
`data.sqlite` (`name_alias`, re-seeded when `DATA_VERSION` changes) and
`install`s what it reads back, so lookups are served from the database. The
CLI and tests fall back to the bundled tables.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). The name
tables are converted from [Smithbox](https://github.com/vawser/Smithbox)'s
community alias lists (`src/Smithbox.Data/Assets/Aliases`, GPL-3.0); the
exact commit is in `data/SOURCE`.
