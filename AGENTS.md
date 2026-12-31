# Agent instructions for veyveytool

## Building UI

Guidance, not laws: what fits depends on the page, who uses it and what for. Know what the app already has, use it, and if a page is better off another way, do that and say why.

What exists, so use it before drawing something new:

- Controls of a page: `src/app/panes/` (`controls.rs`, `tiles.rs`). Players choose how these look (Settings → Controls, `crates/looks`) and rearrange them with "Edit layout", so don't fix one style in a page.
- Colors: the theme (`src/app/colors.rs`, `crates/theme`), never fixed values. Themes can be light, too.
- Headers, cards, icon buttons, tooltips, searchable selects, fades where something scrolls: `src/app/widgets.rs`.
- Dropdowns: `choose_with` in `src/app/choices.rs`, or `menu_with` behind an icon such as ⋮. Every dropdown should scroll and open the fuzzy picker on Shift+click; these do both.
- Dragging, right-click menus and list keys work like on the other pages.

What usually makes a page calm:

- One header row: title, search, one or two dropdowns, ⋮ for rare things, and one highlighted button that says what it does.
- Short rows, with the rest about the selected item in a pane beside the list; in a narrow window they take turns.
- Counts, sizes, states and IDs where they change what you do next, not the same note on every row.
- Nothing alone in a corner: an icon, grip or button belongs to a row, title or group.
- Long lists have fuzzy search and work with the keyboard. When space gets tight, names stay whole and extras go first; the page scrolls instead of squeezing its panes.

Where things go:

- An action is where you need it; Settings has what you set once.
- Confirming, renaming, progress and errors show up at what was clicked.
- New pages and actions are in Ctrl+K; new settings are found by the settings search and can be set in `init.lua`.

Text:

- No text that explains the UI, such as a muted sentence under a heading or toolbar. Labels, icons and controls speak for themselves; if help is really needed, use a tooltip.
- Under a heading only real data and state, and one short line when a pane is empty.
- No decoration for its own sake: no extra outlines, no pill clutter, no "coming soon".

## Checking changes

- Look at every visible change in the running app, with `mise run dev --mock`: it uses a copy of the settings and data in `.dev/` (`--fresh` copies again, `--empty` starts without), so the real ones stay untouched. A new lookup of a user folder goes through `crates/folders`. If the desktop can't be used, start a headless one (`labwc` with `WLR_BACKENDS=headless`, `grim` for screenshots).
- Judge UI from screenshots: wide and narrow (1600 and 700 px), dark and light, beside a finished page such as Items. Nothing cut off, overlapping or more crowded than there; take out what most visits don't need.
- Then let subagents or other models judge the screenshots, if available, and fix what they find before the user sees them.
- If the design is open, show 2–3 versions as pictures and let the user pick with the questions tool. Otherwise decide and build.
- When the user reports a UI mistake, look for the same one on the other pages.
- Check what happens in a game with `veyveytool agent`; `veyveytool agent --help` lists the steps. Keep gamepad steps in one `batch`, as a new virtual gamepad takes about 4 s to show up.
- Keep reports short, with real screenshots, before and after. Say what was checked live and what only by tests.

## Commits

- One logical change per commit, with its code, tests, docs and changelog line. Each one builds and passes the checks on its own. Never squash separate features or fixes together.
- A small refactor stays with the change it serves; a big one gets its own commit first.
- Clean up unpushed history freely. Never rewrite what is on `master`.
- Messages follow `.agents/skills/commit-message/SKILL.md`; no need to ask first.
- Keep the configured author. End with the agent's `Co-authored-by` trailer and one `AI-Model: <model-id>` line per model that contributed, `unknown` if it can't be told. No prompts or session IDs. In a jj checkout (`.jj`) all of this goes for change descriptions too.

## Changelog and versions

- Collect finished changes into one release; only a fix for something broken goes out alone.
- Every change users can see gets a line in `CHANGELOG.md` under the current version (Added / Changed / Fixed), written for players.
- [ZeroVer](https://0ver.org): always `0.MINOR.PATCH`. Bump PATCH in the root `Cargo.toml` for every push to `master` that users can see, MINOR for a big milestone, together with the `## 0.x.y — YYYY-MM-DD` heading. Crates under `crates/` keep their own versions.
- Once CI passes on `master`: `git tag -a v0.x.y -m v0.x.y <commit>` and `git push origin v0.x.y`. The tag builds and publishes the release. `gh workflow run release.yml` only builds, to try a change to the release itself.
- Published binaries only have the `distributable` features (`mise run build:release`); never attach any other.
