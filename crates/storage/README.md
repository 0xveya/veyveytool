# veyveytool-storage

User data in `data.sqlite`, using standard SQLite bundled into the executable
through SQLx (`sqlite` feature, which builds `libsqlite3-sys` with `bundled`).
Queries are handwritten SQL; there is no ORM and no separate SQLite library to
ship.

- **Session and cache:** `session.sqlite` next to it holds disposable
  per-machine state (detached pane windows, canvas views) as JSON by key
  (`session()`, `Session::get/set/load`) and `cache_blob`, a compressed,
  LRU size-bounded cache for decrypted BHD5 headers, parsed game catalogs and
  map indices (`CacheStats`, `CacheKindStats`, `DEFAULT_CACHE_BUDGET_BYTES`).
  It has its own migrations (`migrations/session/`); a damaged one is moved
  aside as `session.sqlite.broken-<time>` and started fresh instead of
  blocking the app. `detached-panes.toml` is imported once.
- **Fights:** `fights.sqlite` next to it holds recorded boss fights
  (`fights()`, `Fights`), opened the first time something needs it. It has its
  own migrations (`migrations/fights/`) and follows the same rules as
  `data.sqlite`.
  - `attempt` has one row per fight. What happened in it is in one table per
    kind of event (`mark`, `thing`, `animation`, `contact`, `act`, `changed`,
    `missed`), numbered in order by `seq`. Results are worked out from those by
    `veyveytool-fights`, never stored.
  - Where everyone was is in `fights/<time>-<id>.move`, one file per attempt in
    the format of `veyveytool-fights`. A missing file is fine: only what is
    drawn from it is gone.
  - `setting` keeps what recording remembers between starts.
  - Deleting commits to the database first. Files that can't be removed yet
    are listed in `unwanted_file` and removed the next time.
- **Location:** `<data dir>/veyveytool/data.sqlite`, which is
  `~/.local/share/veyveytool` on Linux and `%APPDATA%\veyveytool` on Windows.
  Backups go in `backups/` next to it. Tests that start all of veyveytool call
  `use_data_dir` first, so that they leave it alone.
- **Tables:** strategy notes (`note` with ordered `note_target`, `note_media`
  and `note_tag`; `note.strat` is JSON, set for notes about a recorded moment
  of a boss fight), AI symbol names (`symbol_label`), act names (`act_name`),
  `item`, `event_record`, `pinned_entity`, `camera` and `legacy_import`.
  - `event_record` keeps event-log history per game (`events`,
    `append_events`, `clear_events`, `exclude_event`), pruned to the newest
    `EVENT_HISTORY_LIMIT` rows.
  - `pinned_entity` keeps pinned bosses and enemies in Bosses & AI per game.
  - `camera` stores per-game camera paths, saved poses, quick slots and config
    (`CameraData`, `camera`, `save_camera_*`, `delete_camera_*`).
  - `item` holds app-shaped state the app serializes itself as JSON: one row
    per workspace, layout preset, saved pane layout, map instance, run, tally
    of a run or icon, grouped by `Collection` and ordered by `position`.
  - A `List` (`WORKSPACES`, `LAYOUT_PRESETS`, `BROWSER_LAYOUTS`,
    `PANE_LAYOUTS`, `FEATURE_LAYOUTS`, `MAP_INSTANCES`, `RUNS`, `TALLIES`,
    `ICONS`) maps a `{ entries = [...], ..fields }` value onto one item per
    entry plus a `state` item for the other fields; `load_list` and `save_list` read
    and write it with any serde type.
- **Migrations:** `migrations/data/NNNN_*.sql`, embedded with `include_str!`
  and applied in order by SQLx's migrator.
  - Before applying new ones to an existing database, the crate takes a
    `VACUUM INTO` backup.
  - A database with a schema newer than this build knows is refused and left
    untouched.
  - A database that fails to open or fails `PRAGMA quick_check` is reported,
    never recreated.
  - Never edit a published migration; add the next number.
- **Concurrency:** WAL, foreign keys, `synchronous = NORMAL` and a 5 s busy
  timeout, so the app and the CLI can share the file.
  - A save writes only the rows that changed since this process last loaded or
    saved.
  - It deletes only the rows this process removed, so rows another process
    added in the meantime survive.
- **Threads:** `Storage` owns a one-worker Tokio runtime. Its methods block
  until their transaction commits, so call them from background tasks. They
  also work from inside other async code, because the caller waits on a plain
  channel, not `block_on`.
- **Legacy files:** `strategy-notes.json`, `symbol-labels.json`,
  `act-names.toml`, `workspaces.toml`, `layout-presets.toml`,
  `browser-layouts.toml`, `pane-layouts.toml` and `map-instances.toml` from the
  config directory are imported once each, in one transaction per file. The
  list files become items through the same `List` mapping the app saves with.
  - When a row already exists, the database copy wins.
  - A new list entry whose key another process stored first is not written;
    `save_list` saves everything else and then says so.
  - The files are never changed or removed.
  - A file that can't be read is reported through `Storage::warnings` and
    retried on the next start.

```rust
let storage = veyveytool_storage::global()?; // opens, migrates, imports once
let mut notes = storage.notes()?;
notes.notes[0].body.push_str("\nRoll left");
storage.save_notes(&notes)?;
```

Run `cargo test --locked -p veyveytool-storage` to test migrations, legacy
imports, diffs and session caching.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Persistence is
built on [SQLx](https://github.com/launchbadge/sqlx) and bundled
[SQLite](https://www.sqlite.org/).
