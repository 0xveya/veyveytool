# Agent instructions for veyveytool

## UI copy rules

- **No explanatory subheadings or hint lines.** Don't put a muted sentence under a heading, card title, pane header, tab strip or toolbar that explains what the thing is or how to use it. Examples that are banned: "Click an act for attacks and follow-ups; ▶ plays it.", "Stats and modifiers" under a "Player" card, "Build your own view from any panes.", "Options applied when attaching". Labels, icons and controls must explain themselves. If guidance is truly needed, put it in a tooltip on hover.
- Allowed under a heading: real data and state (counts, values, current selection, connection state, errors), and one short empty-state line when a pane has nothing to show yet.
- No AI-looking decoration: no extra outlines and borders, no pill clutter, no "coming soon" placeholders in primary navigation.

## Verifying changes

Use a combination of computer use and the `veyveytool agent` CLI. Don't rely on screenshots alone, and don't skip the app when the CLI passes.

- **Computer use / screenshots** for anything visual: layout, readability, what the user sees. Run the app with `--mock` and a sandboxed `XDG_CONFIG_HOME` so real settings are never touched. If the desktop is locked or clicks don't land, run a private headless compositor instead (e.g. `labwc` with `WLR_BACKENDS=headless`, `grim` for screenshots, a wlroots virtual pointer and `wtype` for input).
- **`veyveytool agent`** when computer use doesn't work or the game ignores synthetic input, and to check game-side effects precisely. Every step prints one JSON object:
  - `status`, `state <game>`, `progress <game>`, `wait <game> attached|loaded [s]`
  - `run <game> <command> [value]` (e.g. `run ds1 no-death on`), `warp <game> <target>`, `flag <game> <id> [on|off]`, `item <game> <name> [count]`, `places <game> --query Q`, `damage er [s]` (every hit the game works out meanwhile), `record er [on|off|attempt|practice]`, `fights er [boss]`, `fight <number>` (recorded boss fights)
  - input: `focus <game>`, `key <game> <key> [s] ...`, `pad <button> [s] ...` (virtual gamepad; works where the compositor drops virtual keyboards)
  - `batch FILE|-` runs several steps in one process (a new virtual gamepad needs ~4 s before the game sees it, so keep pad steps in one batch).
- Typical loop: drive the UI with clicks, confirm the effect with `agent state`/`progress`, and take a screenshot of the result. Report what was verified live and what was only unit-tested.

## Version control (jj) and commits

- Each commit (or `jj` change) makes one logical change. Include everything the change needs — code, tests, docs, `CHANGELOG.md` when user-visible, dependencies, and dev-env changes — and nothing unrelated.
- Don't split a change into pieces that don't make sense on their own. Each commit has a clear purpose that doesn't depend on a later commit. Don't recommend delaying a necessary part of the change without a good reason.
- Keep small refactors (renaming a local helper, extracting a small function) in the commit they serve. Commit a substantial refactor (splitting a module, a project-wide rename) separately and first when it is useful on its own and makes the main change easier to review. Keep a refactor and a fix together when the refactor itself fixes the bug, since splitting them would mean deliberately reintroducing the bug in the refactored code.
- **Never squash distinct features, refactors, or review/polish passes into one giant commit** — not at the end of a long session, not across a handoff, and not before pushing. Keep each logical layer or piece (new crates, core wiring, UI features, UX/perf fixes, UI declutter passes) in its own self-contained, buildable change, and split with `jj split` if changes accumulated together.
- Every commit passes the project's checks on its own.
- Rewrite unpushed history freely to keep it clean: move changes into the commits they belong to, and split, squash, reorder, or reword commits that got messy.
- Never rewrite commits that have been pushed to `master`. Fix them with a new commit or a revert.
- Write commit messages and `jj` descriptions directly following the repository's `commit-message` skill (`.agents/skills/commit-message/SKILL.md`) without asking for confirmation first. When a task leaves changes uncommitted for the user to review, suggest a commit message (and changelog entry when relevant) once, and update it only if asked or when the change no longer matches it.
- Make one `jj` change per logical step (`jj describe -m "..."` then `jj new`) instead of bundling unrelated work into a single working-copy change.
- For every AI-assisted change, keep the configured author and add the agent's attribution trailer. In the same trailer block, add one `AI-Model: <model-id>` line per distinct model that contributed, including subagents. Use the exact runtime model ID when available, otherwise the reported model name. Use `unknown` if neither is available. Never guess or log prompts or session IDs.
- When pushing to git, advance `master` (`jj bookmark set master -r @-`) and run `jj git push`.

## Changelog

Every user-visible change gets a line in `CHANGELOG.md` under the current version heading (Added / Changed / Fixed), in the same jj change as the code. Write it for players, not for developers.

## Versioning

veyveytool uses [ZeroVer](https://0ver.org): the app version (`version` in the root `Cargo.toml`) is always `0.MINOR.PATCH` and never reaches 1.0.

- Bump PATCH (`0.1.1` → `0.1.2`) for every push to master that changes something users can see; bump MINOR (`0.1.x` → `0.2.0`) for a big milestone (e.g. moving user data to SQLite).
- The bump, the `## 0.x.y — YYYY-MM-DD` heading in `CHANGELOG.md` and the code go in the same jj change.
- Library crates under `crates/` keep their own versions; only the app is bumped.
- Tag every version once its push passes CI: `git tag -a v0.x.y -m v0.x.y <commit>`, then `git push origin v0.x.y`. The tag starts `.github/workflows/release.yml`, which builds the binaries for Linux and Windows and publishes them with that version's changelog section. `gh workflow run release.yml` only builds, to try a change to the release itself.
- Published binaries contain only the `distributable` features (`mise run build:release`). Never attach a binary built another way.
