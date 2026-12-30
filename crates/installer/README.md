# veyveytool-installer

`veyveytool-setup`: downloads the newest release of veyveytool from GitHub
through `veyveytool-update`, checks it against `SHA256SUMS`, installs it for the
current user without administrator rights and removes it again.

- **Windows**: installs `veyveytool.exe`, `veyveytool.ico` and a copy of
  `veyveytool-setup.exe` in `%LOCALAPPDATA%\Programs\veyveytool`, creates a
  Start menu shortcut (and an optional desktop shortcut) and registers an
  uninstall entry under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\veyveytool`.
- **Linux**: installs `veyveytool` in `~/.local/bin` and writes the desktop
  entry (`X-Veyveytool-Setup=true`) and icon under `$XDG_DATA_HOME`. Refuses to
  overwrite an existing installation that setup did not create, unless told to
  replace it. A failed installation puts back what was there.
- **Window and CLI**: opens an animated setup window by default (respecting
  reduced motion) with install, update/repair, uninstall and launch steps. GPUI
  draws it on Windows, the much smaller [`veyveytool-pane`](../pane) on Linux.
  Pass `--silent` for unattended runs (`--open`, `--desktop-shortcut`,
  `--replace`, `--uninstall`); hidden `--api` and `--repository` flags override
  GitHub for tests.
- **Import**: after a first installation, setup lists what the app found with
  `veyveytool import --json` (saves of other organizers, runs and hits of other
  hit counters, hotkeys, options, loadouts, graces and positions of other
  practice tools) and has it import what you tick with
  `veyveytool import --json -- ID…`. Setup shows whatever the installed version
  offers, so new kinds of imports only need the app.
- **Uninstall**: removes only files setup and later updates wrote; user settings
  and saves stay untouched.

Build a size-optimised binary with `mise run build:setup`.
Run unit tests with `cargo test --locked -p veyveytool-installer`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
