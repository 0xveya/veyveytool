# veyveytool-update

Update checks and updates from releases, source or a chosen binary, for a build
that knows its provenance (the app's `build.rs` stamps the commit, dirty state, origin remote,
branch and source checkout).

- **Configuration (`UpdateConfig`, `UpdateMode`)**: persisted in `update.toml`
  (`load_config`, `save_config`, `config_path`, overridable with
  `VEYVEYTOOL_UPDATE_CONFIG`). Selects `UpdateMode::Release` (the default when
  the provenance's kind is `release`), `UpdateMode::Source` (with optional
  `repo_dir` to keep `target/` across incremental updates) or
  `UpdateMode::Binary` (`binary_path`: a local file, a folder containing
  `veyveytool[.exe]`, or an HTTP(S) URL), plus `auto_update`, which plain
  `http://` addresses can't use. A file that can't be read is an error and is
  kept as `update.toml.invalid` when new settings are saved.
- Release mode reads the GitHub releases of the provenance's remote over HTTP
  (`curl`). It offers the newest one that has a binary for this platform
  (`veyveytool-<version>-linux-x86_64`, `veyveytool-<version>-windows-x86_64.exe`)
  with the notes of every release since the installed one, checks the download
  against the release's `SHA256SUMS` and swaps it in. It asks without signing in
  first; if the repository is private it uses a token from `GH_TOKEN`,
  `gh auth token` or `git credential fill`, passed to curl on standard input and
  never to another server than the API.
- `check(provenance, history)` / `check_with_config(provenance, history, config)`:
  in Source mode asks the remote for the branch head with `git` itself, so
  private repositories work through the user's SSH keys or credential helper
  (prompts disabled). With `history` it fetches a cache clone (or configured
  `repo_dir`) and lists the commits in between, the new version (from the
  fetched `Cargo.toml`) and the `CHANGELOG.md` sections since the installed
  version. A build that isn't on the branch is reported as `Diverged`, never
  offered a "downgrade". In Binary mode checks the configured binary source.
- `update(provenance, commit, executable, progress)` / `update_with_config` /
  `update_if_changed`: in Source mode runs `cargo fetch --locked` (git
  dependencies through the git CLI, so private dependencies use the same
  credentials and fail early with a clear reason), then
  `cargo build --release --locked` (through mise when available, falling back
  to system cargo) into a private temporary target folder. With `repo_dir` it
  builds in a git worktree in `<repo_dir>/target/update-source`, so the
  checkout's branch, changes and `origin` stay as they are, and into
  `<repo_dir>/target` (or a separate folder there when running out of
  `target/release`),
  and swaps the new binary in, keeping `<name>.old`. In Binary mode downloads
  or copies the configured binary and swaps it in once it answers `--version`.
  A failed build leaves the installed binary untouched. A new build takes its
  updates from the same remote and branch. Progress arrives as `Step`s (fetching, fetching
  dependencies, build output lines with compiled/total crate counts from
  `Cargo.lock`, installing).
- `InstallLock` lets one update or setup at a time work on an installation, and
  one process at a time uses a checkout. The lock files are in veyveytool's cache
  folder.
- `self_test` / `self_test_with_config` and `diagnostics` /
  `diagnostics_with_config`: probe directory permissions, git, cargo,
  remote/binary access and binary swap mechanics in temporary folders without
  installing, producing a credential-sanitized troubleshooting report.
- `explain(stderr)` / `sanitize_remote` / `redact`: plain reasons and fixes for git
  failures on private repositories, and credential stripping.
- `unsupported(provenance)` / `unsupported_for(provenance, config)`: why a
  build can't update itself under the active mode.
- `changes_since`, `package_version` and `cache_dir` (prefers Local AppData on
  Windows and probes writability).

Everything blocks (network, builds): call it off the UI thread. The desktop
exposes it in Settings → Updates and the CLI in `veyveytool update`. Example:
`update`; run tests with `cargo test --locked -p veyveytool-update`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
