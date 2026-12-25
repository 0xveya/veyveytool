# Agent instructions for veyveytool

## UI text

- No text that explains the UI: no muted sentence under a heading, card title, tab strip or toolbar. Labels, icons and controls speak for themselves; if help is really needed, use a tooltip.
- Under a heading only real data and state (counts, values, selection, connection, errors), and one short line when a pane is empty.
- No decoration for its own sake: no extra outlines, no pill clutter, no "coming soon" in the navigation.

## Checking changes

- Look at every visible change in the running app, with `--mock` and an own `XDG_CONFIG_HOME` so real settings stay untouched. If the desktop can't be used, start a headless one (`labwc` with `WLR_BACKENDS=headless`, `grim` for screenshots).
- Check what happens in a game with `veyveytool agent`; `veyveytool agent --help` lists the steps. Keep gamepad steps in one `batch`, as a new virtual gamepad takes about 4 s to show up.
- Say what was checked live and what only by tests.

## Commits

- One logical change per commit, with its code, tests, docs and changelog line. Each one builds and passes the checks on its own. Never squash separate features or fixes together.
- A small refactor stays with the change it serves; a big one gets its own commit first.
- Clean up unpushed history freely. Never rewrite what is on `master`.
- Messages follow `.agents/skills/commit-message/SKILL.md`; no need to ask first.
- Keep the configured author. End with the agent's `Co-authored-by` trailer and one `AI-Model: <model-id>` line per model that contributed, `unknown` if it can't be told. No prompts or session IDs.

## Changelog and versions

- Every change users can see gets a line in `CHANGELOG.md` under the current version (Added / Changed / Fixed), written for players.
- [ZeroVer](https://0ver.org): always `0.MINOR.PATCH`. Bump PATCH in the root `Cargo.toml` for every push to `master` that users can see, MINOR for a big milestone, together with the `## 0.x.y — YYYY-MM-DD` heading. Crates under `crates/` keep their own versions.
- Once CI passes on `master`: `git tag -a v0.x.y -m v0.x.y <commit>` and `git push origin v0.x.y`. The tag builds and publishes the release. `gh workflow run release.yml` only builds, to try a change to the release itself.
- Published binaries only have the `distributable` features (`mise run build:release`); never attach any other.
