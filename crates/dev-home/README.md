# veyveytool-dev-home

Makes the folder that `veyveytool dev` runs in: a copy of your settings, data
and saves in which everything can be changed, while the real ones are only read.

- Copied: the settings (`init.lua` too, also if it's a link into your
  dotfiles), notes, workspaces, runs, recorded fights, and the save library with
  bawa's keys. Databases are copied by SQLite, so the app may be open.
- Not copied: caches, backups and the source of updates.
- A copy that fails leaves nothing behind, and only a folder made here is ever
  replaced. It's known by its `.gitignore`, which also keeps it out of commits.
- Where files can share their data (btrfs, XFS, ReFS), a copy takes no space.
  Elsewhere saves of more than 500 MB are left out.

The folders in it are those of [veyveytool-folders](../folders/README.md).

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
