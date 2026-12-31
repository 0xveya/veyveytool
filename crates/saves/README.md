# veyveytool-saves

The save organizer behind the Saves tab, on
[bawa-core](https://github.com/sarowish/bawa/tree/master/bawa-core), the library
[bawa](https://github.com/sarowish/bawa) itself runs on. Both apps share one
folder (`~/.local/state/bawa` on Linux, `%AppData%\bawa` on Windows), one format
and one set of locks, so they can be used side by side.

- `Organizer`: blocking operations on the library. Loading keeps the game's save
  file read-only if it was. A library of bawa 0.1 is upgraded only when asked
  (`is_v0`), and its old state files stay in `.bawa-0.1-backup`.
- `Worker`: runs an `Organizer` on a thread, watches the folder and publishes
  immutable `View`s. Waits and retries while another process holds the lock.
- `tree`: selection, marks, folding, search and moves over a `View`, as in bawa.
- `keys`: bawa's commands and default keys, with what its `config.toml` changes.
  A config bawa refuses is refused here too.
- `settings`: changes to that `config.toml`. Comments and everything else in it
  stay, a file with a mistake is left alone, and a link into someone's dotfiles
  stays a link.
- `filter`: the filter above the tree (`boss:sif -#wip level:<40`).
- `characters`: who is in an Elden Ring save, read from the file: name, level and
  play time of everyone, and who was played last.
- `origin`: which save a recorded fight was played from: the last one of that
  character by play time, or the one that was loaded.
- `meta`: what a save is bound to, in bawa's per-entry metadata.
- `icons`: what the icons of saves, folders and profiles are kept under. They
  aren't in the library, so other apps never see them.
- `import`: other organizers' saves. Originals are only read, and importing again
  adds only what's new.
- `prefix`: Wine and Proton prefixes, where Windows organizers may be.
- `paths`: paths as people read and type them.
- `quick`: the actions a hotkey runs.
- `games`: known games and where their save files are, in every Steam library.

## Metadata

Keys under `veyveytool.`; everything else is shown and never changed.

| Key | Value |
|---|---|
| `veyveytool.note` | Markdown text |
| `veyveytool.links` | `[{ "kind", "game", "id", "name" }]`; kinds are `place`, `item`, `workspace`, `loadout` and `graces` |
| `veyveytool.snapshot` | The attached game at import: `at_ms`, `game`, `place`, `position`, `map`, `stats`, and what was detected |
| `veyveytool.fields` | Details that were set by hand, by name; these come before detected ones |
| `veyveytool.tags` | `["hitless", "pb"]` |
| `veyveytool.runs` | The runs and splits it's paired with, by their keys, see [veyveytool-runs](../runs/) |
| `veyveytool.fought` | `["Malenia, Blade of Miquella"]`: bosses that were fought within ten minutes of play after the save. The first one is its `boss` unless something else says that |
| `veyveytool.read_only` | `true` when the game may not save over it once it's loaded |
| `veyveytool.settings` | `[{ "command", "value" }]`: what is turned on or off when it's loaded, like `no-death`. A folder's count for everything in it, and the closest one wins |

## Organizers

| From | Found through |
|---|---|
| [SoulsSpeedruns Save Organizer](https://github.com/Kahmul/SoulsSpeedruns-Save-Organizer) | Its Java preferences (registry on Windows, and in Wine and Proton prefixes) |
| SpeedSouls Save Organizer, its older name | The same, under the old name |
| [Sekiro Save Organizer](https://github.com/Asiern/Sekiro-Save-Organizer) | Its `user.config` (Windows, Wine and Proton) |
| Dark Souls Save Manager | Choose its folder; its `settings.json` is read |
| Any other | Choose a folder of saves; folders in it become profiles |

Paths into a renamed home folder or a moved Steam library are looked up again
where they'd be now.

Part of [veyveytool](../../README.md).
