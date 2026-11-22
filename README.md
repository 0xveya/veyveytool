# Veyveytool

A desktop workspace for Souls practice. Build with mise and GCC, with the
[gubtool-fork](https://github.com/0xveya/gubtool-fork) checkout at `../gubtool-fork`.

```nu
mise run run
mise run run -- --tab practice
mise run run -- --tab saves
mise run run -- --tab runs
```

- **Practice** uses Gubtool’s command registry for Dark Souls II, Dark Souls
  III, Bloodborne via shadPS4, and Elden Ring. Start the game, scan for its
  process, and attach to enable command controls.
- **Saves** shares [Bawa](https://github.com/sarowish/bawa) games and profiles.
  Add any game with a single live save file by giving its absolute path. Close
  the game before restoring a backup.
- **Runs** creates a local SQLite database by default. If a database already
  exists at the standard Ermokie location, or `ERMOKIE_DATA_DIR` points to
  one, Runs opens that database directly. Use **Open database** for a different
  Ermokie `app.db`. A split’s backup filename opens the Saves tab with that
  filename as its filter. Select the matching Bawa game and profile there.

Open **Customize sidebar** on Home to reorder or hide tabs. Home keeps all
tools available. The default tab shortcuts are Alt+1 through Alt+4.
Change them from the CLI and reopen the app to pick up the new bindings.

```nu
mise run run -- keybind list
mise run run -- keybind set practice Alt+P
mise run run -- keybind reset practice
```

For a desktop-level shortcut, point your shortcut manager at the built binary
with a tab flag, for example `veyveytool --tab practice`.
