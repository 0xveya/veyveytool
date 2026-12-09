# veyveytool-update

Update checks and source updates for a build that knows its provenance (the
app's `build.rs` stamps the commit, dirty state, origin remote, branch and
source checkout).

- `check(provenance, history)`: asks the remote for the branch head with `git`
  itself, so private repositories work through the user's SSH keys or
  credential helper (prompts are disabled, so it never hangs). With `history`
  it fetches a cache clone in the data directory and lists the commits in
  between; a build that isn't on the branch is reported as `Diverged`, never
  offered a "downgrade".
- `update(provenance, commit, executable, progress)`: builds the commit in that
  cache clone (`cargo build --release --locked`, through mise when the checkout
  uses it), copies the result next to the running binary and swaps it in,
  keeping `<name>.old`. A failed build leaves the installed binary untouched;
  the user's own checkout is never touched.

Everything blocks (network, builds): call it off the UI thread. The desktop
shows it in Settings → Updates.
