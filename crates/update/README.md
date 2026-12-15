# veyveytool-update

Update checks and source updates for a build that knows its provenance (the
app's `build.rs` stamps the commit, dirty state, origin remote, branch and
source checkout).

- `check(provenance, history)`: asks the remote for the branch head with `git`
  itself, so private repositories work through the user's SSH keys or
  credential helper (prompts are disabled, so it never hangs). With `history`
  it fetches a cache clone in the data directory and lists the commits in
  between, the new version (from the fetched `Cargo.toml`) and the
  `CHANGELOG.md` sections since the installed version. A build that isn't on
  the branch is reported as `Diverged`, never offered a "downgrade".
- `update(provenance, commit, executable, progress)`: in that cache clone it
  first runs `cargo fetch --locked` (git dependencies through the git CLI, so a
  private gubtool-fork uses the same credentials and fails early with a clear
  reason), then `cargo build --release --locked` (through mise when the
  checkout uses it) into a temporary target folder that is always deleted
  afterwards, copies the result next to the running binary and swaps it
  in, keeping `<name>.old`. A failed build leaves the installed binary
  untouched; the user's own checkout is never touched. Progress arrives as
  `Step`s (fetching, fetching dependencies, build output lines with
  compiled/total crate counts from `Cargo.lock`, installing).
- `explain(stderr)`: a plain reason and fix for the git failures people hit
  with a private repository (no access, no SSH key, unknown host...).
- `unsupported(provenance)`: why a build can't update itself (for example a
  release build: downloading release binaries isn't implemented yet).
- `changes_since` and `package_version`: the changelog excerpt and version
  parsing used by `check`.

Everything blocks (network, builds): call it off the UI thread. The desktop
shows it in Settings → Updates.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses `git`
and Cargo (`--locked`) for provenance-verified source updates.
