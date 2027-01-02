# Changelog

What changed, newest first. veyveytool uses [ZeroVer](https://0ver.org):
versions stay `0.MINOR.PATCH`. Settings → Updates lists the individual commits
since your build.

## 0.7.18 — 2027-01-02

### Added

- Elden Ring: `Effects FPS Fix`, by Recycle. Far fewer frames are lost in big effects
  like Night Maiden's Mist or Promised Consort's attacks. It's on for everyone. Switch
  it off in Attach options or Utility.
- Elden Ring: `Fast Dialogue` skips lines as fast as you press. The game ignores the
  button for half a second after each line.
- Elden Ring: `No Menu Delay`, like in Tarnished Tool. Questions in menus take your answer
  at once. The game ignores the button for a moment after each one opens.
- Elden Ring: `Hide Melina`. She still joins you at graces and talks, you only don't see
  her. Cutscenes still show her.

## 0.7.17 — 2027-01-01

### Added

- `Rainbow outlines` for everything over the game, in the Overlay window of the
  panel and in Settings → Game panel.
- Search your saves in the panel in the game. Just type while the Saves window is
  selected. It's the same search as in Saves, and it stays when you close the
  panel.

### Changed

- The panel in the game uses your desktop's own mouse pointer, at its usual speed.
- `Right Shift` opens the panel in the game without setting up any hotkey, and
  the game tells you so once when you enter the world.

### Fixed

- Text over the game is sharp at every resolution. It was blurry on monitors with
  1440p or more.

## 0.7.16 — 2026-12-31

### Added

- Replace a texture by dropping a picture onto Unpack or onto the texture. It's
  found by its name, or pick it from pictures. "Edit as PNG" opens a texture in
  your picture editor, and every save goes into the game at the next start. My
  textures, in the ⋮ menu of Unpack and in the launch window, lists them all, to
  switch off, edit, remove or export as a mod folder.
- The same on the command line with `veyveytool textures replace`, `list` and
  `remove`. Games start with your textures on top of your mods or without any,
  and their own files stay untouched. Dark Souls II can't load them yet.
- My textures also shows what your mods replace, beside the game's own picture.
  Edit one, and yours goes on top of the mod.
- Keep your mods in a folder `Mods` in your home folder, for example in
  `Mods/Elden Ring`, and they are in the list under the arrow next to `Start`.
- Boss stats know which save a fight was played from, also if another tool
  loaded it. Pick a save in the Filters, open the save from a fight, or see in
  Saves which bosses you fought from it. This works for fights recorded from
  now on.
- Elden Ring saves show the name, level and play time of the character that was
  played last, without the game. Search them with `character:` and `level:`.
- A save finds out which boss it's for from the first fight after it.
- In Read and Live, follow links directly from a note. Put them on their own
  line for attack, place, video, save, run, workspace and note cards. Pictures
  from imported notes appear alongside the text.
- Drag an attack, map pin, save, picture or video to the spot you want in a
  note. Dropping Markdown, a folder or a `.veynote` still previews the import.
- Tick and untick checkboxes in Read and Live. Undo a click with Ctrl+Z.
- Hit counter designs for OBS: set how round the corners are, and whether the
  design sits on the left, on the right or fills the whole source.
- The panel in the game comes in with an animation: slide in, drop, pop, zoom,
  unfold or fade, slow or fast, with the game darkened behind it if you like.
  Choose in Settings → Game panel, or in the Overlay window of the panel, which
  shows each one right away.
- Unpack opens the files inside too, so you don't need Yabber: look into the
  archives of a game, a mod folder or a single file, search, see the textures,
  and unpack only what you ticked. Textures come out as PNG or DDS, scripts as
  readable Lua, texts as JSON and params as CSV or TOML.
- The Unpack page is much tidier: the game, a search and the kind of file on top,
  the files below, and the selected one beside them. Your games unfold below
  Unpack in the sidebar, and "Details" in the ⋮ menu hides the pane beside the
  files.
- Edit what you unpacked and pack it again with one click. What you didn't touch
  stays exactly as it was in the game, and the old file is kept as `.bak`.
  Edited PNGs go back in the format of the game. Folders made with Yabber or
  WitchyBND work too.
- The same on the command line with `veyveytool unpack open` and `pack`, or drop
  files and folders onto `veyveytool-unpack`.
- Choose how the controls look in Settings → Controls: Cards as before,
  Switches one below the other with the toggle on the right, Checkboxes,
  Compact or Buttons. Make your own with columns, sizes, spacing, sliders for
  numbers and hotkeys beside the names. A page can have another look than the
  rest, from the Layouts button at its top.
- Arrange every page yourself with "Edit layout": drag single switches, buttons
  and numbers into any order and group, take off what you don't need, and bring
  in controls of the game's other pages. Click one to change how it's drawn, its
  name, width, color, icon or hotkey. Add your own groups, headings and space.
  Ctrl+Z takes back a step.
- Share your own look with the pages you arranged, as a code or a file, from the
  menu of "Look options" in Settings → Controls. Whoever adds it can switch to
  the pages with one click, and gets their own back from the Layouts button.
  Importing a look or layout never replaces one with the same name.
- `veyveytool dev` runs the app with a copy of your settings, notes, runs and
  saves, so you can try things without changing your own. `--fresh` copies them
  again, `--empty` starts without them, and `--home FOLDER` says where the copy
  is.

### Changed

- The code that says which practice changes are on is no longer shown in the
  game by itself. Switch on "Code of what is on" in Settings → Game panel to get
  it back, or in the Overlay window of the panel for one game. The list of names
  there now works without the code.
- Items and Travel list what's there under a heading for each category or area
  instead of repeating it beside every entry. Click a heading to fold it.
- The hit counter in OBS is only as wide as its text, whatever size the browser
  source has. Choose "Full width" for the old look; the Bar still fills it.
- Every dropdown scrolls when it's long, and opens as a search if you hold Shift
  while you click it.

### Fixed

- Reading a game's archives no longer gets stuck now and then. Bosses & AI, the
  map or Boss stats said "Reading…" or "Loading…" forever when that happened.
- In a narrow window, the scroll bar no longer covers the buttons at the right
  edge of a page.
- Codes for runs, layouts, workspaces, act names and camera paths come through
  Discord whole. It made an emoji of the `:run:` in them. Codes you already have
  still work, but the new ones need 0.7.16.
- The Easy Anti-Cheat launcher of another game is no longer taken for Elden
  Ring, and an error while attaching says which game it's about.
- Dark Souls Remastered is in the list of games in Unpack.
- A mod made for another version of the game is only asked about once, not at
  every start. A new version of either asks again.
- Mods in the game's folder are found with the `modengine.toml` beside the game,
  also if there's an unused ModEngine folder next to it. DLLs named in it were
  missing, and a part of ModEngine was loaded as a mod.
- Files dropped into the window are taken right after using the keyboard, too.
  They were ignored until the mouse had moved over the window again.

## 0.7.15 — 2026-12-31

### Added

- Share notes and runs as one Markdown file, or include pictures in a
  `.veynote`. Preview a file or Obsidian folder with `notes import` and
  undo the whole import with `notes undo`.
- Import and export notes directly from the app (workspace, boss, map,
  save and split notes, `Ctrl+K`, or by dropping a file or folder), with
  a preview of new, changed, same and conflicting notes, mine/theirs/both
  resolution, and one-click undo.

## 0.7.14 — 2026-12-31

### Added

- Unpack game files from the command line with the standalone
  `veyveytool-unpack` download for Linux and Windows.
- Check a folder with `unpack status` and restore only missing or changed files
  with `unpack update`. Extra files stay in place.
- The Unpack tab compares game archives with a separate folder. Select archives
  or paths, pause extraction and resume by scanning again.
- Browse folders and see how much needs unpacking before you start. The tab
  remembers the last game and output folder and flags changed files.

## 0.7.13 — 2026-12-31

### Added

- Play with mods: pick a mod's folder or `.zip` under the arrow next to `Start`, or
  drop it onto the window, and press `Start`. It works out what's inside: loose
  files, a `mod` folder, a ModEngine 2 or me3 folder, or DLLs. Mods next to the game
  and in Downloads are offered in the list. Works in Elden Ring, Dark Souls III and
  Dark Souls Remastered; Dark Souls II loads DLL mods.
- Several mods at once, with a switch for each and an order you can drag. If two of
  them change the same file, the upper one wins and you see which files those are.
- Games with mods get their own save file, copied from your normal one at the first
  start. A switch turns it off.
- `veyveytool launch er --mods <folder>`, `--vanilla` and `--list-mods` do the same
  from the command line.

### Fixed

- Dark Souls Remastered could crash right after `Start` when its logos were skipped
  too early.

## 0.7.12 — 2026-12-31

### Changed

- Animated icons start sooner, reuse frames when they loop and free their
  textures when they leave the screen.
- Animated AVIF icons use much less memory and decode faster.

### Fixed

- An AVIF file made to waste time or memory is refused as an icon.

## 0.7.11 — 2026-12-31

### Added

- Start any installed game from the split Start button in the Practice and Home
  headers, installed game tiles on Home, or Ctrl+K without editing Steam launch
  options. Per-game options live in the compact popover under `Start` (offline
  without Easy Anti-Cheat, automatic attach, skip title logos, workspace on
  start, custom executable, extra arguments/environment, and on Linux MangoHud,
  GameMode, gamescope, HDR, and Proton version) and are remembered in
  `launch.toml`, with cancel-while-starting, Stop, and Proton log output on
  failure.
- `veyveytool launch <game>` starts installed games from the command line with
  their remembered options (and hands off to an open veyveytool window to
  attach automatically).
- Dark Souls Remastered can skip the startup logos in memory (`Disable logos`).

### Changed

- Dark Souls II, Dark Souls III, and Elden Ring apply the startup logo skip during
  startup when launched from veyveytool.

### Fixed

- A global hotkey changed in `init.lua` counts at once on niri, Hyprland and
  GNOME, once you've pressed Apply in Settings → Global hotkeys.

## 0.7.10 — 2026-12-31

### Added

- Settings in Lua: an `init.lua` in the settings folder can set everything the
  TOML files can, by the same names. It counts on top of them, is read again
  when you save it, and a mistake is told with its line while the rest still
  works. Settings shows what comes from it with a lock and the line. What you
  still change some other way, like the size with `Ctrl++`, counts until the
  next start, and the status bar says so.
  `veyveytool config check` says what's wrong with the file.
- Themes in `init.lua`: `vt.themes["Blood Moon"] = { base = "Rose", colors =
  { accent = "#c0392b" } }`. They change as you save the file, and stand in for
  one of yours with the same name.
- Workspaces in `init.lua`, with panes in columns or from a share code:
  `vt.workspaces.Malenia = { game = "elden-ring", panes = { { "player/stats",
  "notes" }, { "target/target-health" } } }`. `widths` and `heights` size the
  panes and `canvas` puts them anywhere. Notes you write there are kept, and
  one with the name of a workspace you have stands in for it.
- Home can have its workspace by name in `init.lua`:
  `vt.home.workspaces["elden-ring"] = "Malenia"`.
- Vim's keys for notes can be in `init.lua` as well, in the words Neovim has:
  `vim.keymap.set("i", "jk", "<Esc>")`. Your `notes.lua` still works, is read
  after it, and counts as soon as you save it.
- Keys of the app for whatever you like in `init.lua`: another key, a command
  that hotkeys have, or a function. `vt.keymap.set("<C-S-e>", "saves next")`,
  `vt.keymap.del("<C-b>")`. `vt.palette.add` puts a row into Ctrl+K, and
  `vt.on("split", …)`, `"attach"`, `"detach"` and `"theme"` run a function when
  that happens. Settings → Shortcuts lists your keys.
- Global hotkeys in `init.lua` have a line each, for every game that has the
  command or some of them: `vt.hotkey.set("<C-A-F9>", "saves next")`.
- Settings → General → Edit init.lua opens the file, or makes one with every
  setting in it to switch on, and lets an editor with lua-language-server
  complete all the names.
- Copy next to it and `veyveytool config export` write your settings as an
  `init.lua`: only what you changed, sorted by what it's about, with your
  themes, hotkeys and workspaces.

## 0.7.9 — 2026-12-31

### Added

- A small code in the corner of the game says which practice changes are on and
  which viewers are in view, in the background or minimized. Paste it into
  Ctrl+K or run `veyveytool decode` with it to read it from a screenshot; it
  doesn't matter if you mix up I, l and 1 or O and 0. The Overlay window of the
  panel can show the whole list instead. The code stays while something is on,
  also when you close the app or switch it on with a command or hotkey while
  the app isn't open.
- The panel in the game is a window for each kind of thing now, which you can
  drag, fold and scroll. Arrange in its Overlay window moves and scales all of
  it, and what stays on the screen. It also works with a pad or the keyboard
  alone, and each game keeps its own places.
- Hits, the splits around the current one and values like the play time, your
  position or the target's health can stay on the screen.
- Loading a save from the panel works while you play: the game quits to its
  title screen first, and says what was loaded.
- Right Shift opens and closes the panel, unless it has a hotkey already.
  Hotkeys can be Right Shift or Right Ctrl alone now, which only work in the
  game.
- The import from the practice tools for Elden Ring and Dark Souls III also
  takes over the key of their own panel and what they show on the screen, like
  the play time and position.

## 0.7.8 — 2026-12-31

### Changed

- Setup is a download of less than 1 MB instead of 15 MB on Linux and 6 MB on
  Windows, with the same window. Screen readers now read its titles, buttons and
  errors.

### Fixed

- On Windows, setup only loads libraries from Windows itself, never one that
  lies next to it in the download folder.
- On Windows, veyveytool and setup only start the `curl` and `git` that are
  installed, never one that lies next to them.

## 0.7.7 — 2026-12-31

### Fixed

- On Linux, the in-game panel, the camera's markers and messages over the game
  stayed invisible in the downloaded versions.
- An update built from source says so when the in-game panel had to be left out.
- The hotkey for the in-game panel answers only once the game shows the panel,
  and says what went wrong if it can't. Until then the game keeps its input.

## 0.7.6 — 2026-12-30

### Added

- Settings has a search, `Ctrl+F` or `/`. It goes through every page and shows
  what it finds ready to change. Ctrl+K finds single settings as well.

## 0.7.5 — 2026-12-30

### Added

- In Hits, copy a local HTML file path or a server address for OBS, preview
  the overlay and see the browser source size. The file needs no server.
- AutoHitCounter imports include practice mode, reset on new game, separate
  timer shortcuts, the address hits are sent to and the selected overlay,
  including older settings files.
- A hotkey that niri, Hyprland or GNOME already uses for something else says so
  below its field, and what for. On Windows it says when another program has it.
- On Windows, Settings → Global hotkeys can limit hotkeys to the time the
  attached game has the focus, and let the game have their keys too. An
  AutoHitCounter import takes both over, and leaves hotkeys that are off there.
- Right-click a split in Hits to clear its hits or to set or clear the
  farthest split without a hit.

### Changed

- Hits shows which run counts automatically, with Previous split and the
  manual timer beside Split. You can turn on the in-game counter there too.
- When a save could belong to more than one game, setup leaves each guess
  unticked so you can pick the right one.
- Setup is a smaller download on Linux and Windows, with the same mascot
  and animations.

### Fixed

- On Windows, pressing or releasing a modifier while holding a key no longer
  triggers another shortcut. The extra key beside left Shift on ISO keyboards
  can also be bound.
- Hotkeys on the keypad's numbers also work without Num Lock, on niri, Hyprland
  and Windows, and on Windows with Shift held. On Linux you can set one by
  pressing it.

## 0.7.4 — 2026-12-30

### Added

- Attacks, Boss and You have colors of their own in a theme. Boss stats, attack
  pictures and flowcharts use them.

### Fixed

- A game that was closed no longer stays at the top as one to attach to.
- Errors at the bottom leave after a while and no longer hide what the recorder
  is doing.
- "Read details from the game" asks you to load your character when only that is
  missing, instead of to attach the game.
- Attaching no longer switches to the game's window and back.

## 0.7.3 — 2026-12-30

### Added

- ERTool's builds and grace profiles open in Items and Travel, like the files of
  TarnishedTool and SilkySouls. What is here already doesn't come twice.
- Positions with a name, in Travel: save where you stand, and go back there from
  anywhere, in all four games. ERTool's saved positions and the custom warps of
  TarnishedTool, SilkySouls 2 and 3 open there too.
- Import from other practice tools, in the app and in setup, brings their
  loadouts, grace presets and positions along.
- Setup offers saves it can't tell the game of, once for each it could be.
- Dark Souls II: Places and Tree say what a boss does where it doesn't attack:
  wait, turn, walk around or walk up to you.
- Dark Souls II: the code of a boss reads like a script somebody wrote, with
  `if`, `while` and `return` instead of jumps, and names for what is known:
  `DistanceToTarget() < 5`, `Random(1, 100)`. Point at an attack in it to see
  its animation, and give groups, states and memory your own names.

### Changed

- The circle with you around the boss is beside the flowchart, above the selected
  attack, and no longer covers any. It is big, with the likeliest attacks in
  it, until you pick one.
- The Script tab is part of Lua: "Whole script" shows all of it, to copy or
  save.
- Lua groups unused constants on one line and shows unused, unnamed arguments
  and variables as `_`.
- Lua names shared distances, act weights and random thresholds after how the
  enemy uses them, and what the game's own functions are given: `act01Odds`,
  `responseDist` or `backstepOdds`, where it said `v5` or `arg4`.
- Lua breaks long lines, with every condition of an `if` on its own, and has an
  empty line between the parts of a function.
- Unpacking a game is five to fifty times faster, most of all with lots of small
  files.
- The first time you open a game, reading its archives is up to nine times
  faster: a tenth of a second for Elden Ring, not a whole one.
- Large folders of game files list faster.
- Loadouts in Elden Ring can have a weapon with an affinity and its own skill,
  without an Ash of War.
- Dark Souls III: a saved position works from another area too, with a warp.
- Dark Souls II: Blocks and List show a state right where it is reached, and
  "Back to State 2" where it starts over. States that only go on to the next one
  are left out.
- Dark Souls II: the groups of states that choose between the most attacks come
  first; point at one to see how many.
- Dark Souls II: attacks have short numbers beside their act, `A12 1010`. The
  whole number is in the tooltip.
- Dark Souls II: a boss only lists the scripts it uses, the one for the fight
  first. "logic" is the one that only decides which mode of the fight is on.

### Fixed

- Dark Souls II: limits like "under 5 m" were read the wrong way round.
- Dark Souls II: the odds of the attacks add up.
- Dark Souls II: Places and Tree follow a boss that walks up to you, turns to
  you or changes its weapon, to the attack that comes then. Most of what The
  Pursuer and Scorpioness Najka do was missing.
- Dark Souls II: attacks at a spot beside a boss, like the feet of the Ancient
  Dragon, are where they belong.
- Dark Souls II: "Under attack" in a flowchart is "Attacking": it is the boss
  that does.
- Dark Souls II: the second Duke's Dear Freja has her AI, and the blue Smelter
  Demon's is named as such.

## 0.7.2 — 2026-12-30

Everything in this version is by [sarowish](https://github.com/sarowish), who
also makes [bawa](https://github.com/sarowish/bawa).

### Added

- Boss stats knows the phases of over 30 bosses, which so far was only Morgott
  and Maliketh: their times, and what the boss does in each, like Malenia's
  second phase or Fire Giant's 1.5. Fights that were recorded before have them
  too.
- An opened fight in Boss stats shows how long you had after each attack of the
  boss and while its stance was broken.
- Boss stats lists every attack of a boss on its own, no matter which combo it
  comes in: how often it came and hit you, and which of its hits mostly does.
  Open one to see what you were doing at each of its hits and how often that
  worked. Click something you did to see how only those tries went on. An attack
  that swings, tracks or lunges differently in another phase is listed once for
  each, like Morgott's 3035. Hover the phase to see what is different.
- "Punishes" beside "What you did" lists everything you did to the boss after
  that attack: how often it landed, how often something hit you before you were
  free again, and how much time was left until the next attack could hit. Click
  a punish to see what the boss did next, how likely that was and what else it
  could have done. "Didn't reach you" is for the ones that only work because the
  next attack misses you there.
- "Combos" in Boss stats follows a boss attack by attack: choose how a combo
  begins, and the next column has what came then and how often, until the combo
  is over. "Anywhere" finds an attack inside of combos, with what came before
  it. What you chose is replayed with your most typical try first, and shows how
  much time each punish had left.
- Click a line of an opened fight in Boss stats to replay its combo.
- Attacks in Boss stats can have names, like "Tail slam" instead of 3020. They
  are the names from Bosses & AI, so what you name on one page has its name on
  the other.
- Two pictures of each attack in the list of Boss stats: how the boss winds up
  for it, at the moment that looks the least like its other attacks, and its
  first hit with the path of the weapon or of what is thrown.
- Boss stats plays an attack in 3D when you open it, with the path of the weapon
  and what erupts drawn in, and a time bar with the moment of each hit. Drag to
  look from another side, click or drag the time bar or use Space, "," and "."
  to stop at a moment.
- Click a number of tries in Boss stats to replay exactly those in 3D, newest
  first: where you and the boss were, its weapon and what it shot, through the
  whole combo and what came right after. The time bar shows its attacks, what
  you did and when you were hit. Enter replays the chosen line, Esc goes back.
  It needs the recorded positions.
- A map beside the 3D in Boss stats: the ground the boss's weapon goes over,
  where you stood during each of the chosen tries, and where it hit you. Hover a
  dot to see which fight it is from, click it to replay that try.
- Replaying a try that hit you in Boss stats also shows one that began the same
  way and didn't, in green: where you were on the map, what you did under the
  time bar, and how close it was, like "Missed you by 12 cm". The arrows go to
  the next one.
- "Compare with Phase 2" in a replay in Boss stats shows the version of that
  attack from the other phase as a blue boss beside the real one, going after
  you where you were: how it moves and when it swings, and whether it would hit
  you or by how much it'd miss. It is there for each attack that is listed once
  per phase.
- `veyveytool agent paths er "Fire Giant"` calculates where Elden Ring lets a
  boss and you go during its attacks, and tells how far that is from your
  fights.

### Changed

- "Attacks" and "Combos" replace the list of acts in Boss stats with its dodges,
  punishes and openings. How long openings usually are and what makes the next
  attack more likely are gone with it.
- "Weapons" under Filters in Boss stats lists each weapon on its own instead of
  what was in both hands.
- An opened fight in Boss stats is shown as one strip with a mark for each of
  your hits, the phases and the longest gap without one, instead of how long you
  spent hitting, chasing and waiting. A click on a gap goes to that moment.
- Punishes in Boss stats list only what you have tried. "Should fit", with
  attacks that you hadn't, is gone.

### Fixed

- Punishes in Boss stats tell which weapon attacked, and whether you held it in
  both hands, like "Iron Ball, two-handed". An R1 with a dagger in one hand and
  one with the weapon in the other hand counted as the same attack, which mixed
  their damage and speed.
- Boss stats counts the attacks of the first form of the Fire Giant. The same
  goes for other bosses whose health bar belongs to someone else, like the
  Godskin Duo, and for the serpents of Messmer.
- Boss stats tells a swing apart from what the boss shoots with it, like the
  clone that follows one of Malenia's slashes a second later. Both counted as
  one part of the attack, at the time of only one of them.
- Boss stats knows when something erupts a while after the attack that left it
  behind, like Morgott's fire or the rocks of the Fire Giant, also before it
  ever hit you.
- What an Elden Ring boss shoots falls, speeds up and stops by the game's own
  numbers, in Boss stats and in the 3D view of Bosses & AI. Malenia's flower
  wasn't shown at all, and the Fire Giant's fireballs raced off at once.
- What an Elden Ring boss shoots goes at the player, as far as it can be turned,
  in Boss stats and in the 3D view of Bosses & AI, where that is the one you put
  there. It went wherever the hand of the boss pointed. Volleys spread like in
  the game, too.
- An explosion that waits on the ground for a while, like the marks that Morgott
  leaves in his second phase, counts in Boss stats for the attack that left it.
  The attack during which it went off got the blame.
- Projectiles that go through many stages are there to the end in Boss stats and
  in the 3D view of Bosses & AI, like the geysers of Morgott's slam in his
  second phase and the lightning that the Ancient Dragons call down. Everything
  after the fifth stage was missing.
- An explosion can only hit you in Boss stats while it is there. It counted for
  0.3 seconds longer, as it fades out in the 3D view.
- Boss stats works out when a projectile gets to you from where you stand. It
  took the time that it usually needed before, also when you were much closer,
  and mixed up the attacks of two phases when the later one shoots something in
  between.
- "Punishes" in Boss stats leaves out those with a move that the category
  forbids, like a jumping R2 with No Jump.
- A hit that lands in the moment you begin another attack counts for one punish
  in Boss stats, no longer for both.
- An attack that a boss picked and never began, as it was staggered or fell
  first, no longer counts for what it does next in Boss stats.
- Boss stats knows how far the attacks of a later phase reach, so they no longer
  count as close when you were too far away for them. So far it only knew that
  for attacks that look different than in the first phase.
- Boss stats blamed some hits that came right at the start of a swing on what
  the boss did before it.
- Boss stats counts attacks that it took for the link between two others, like
  three of Morgott's. Their hits went to the attack before, and what you did
  about that one was looked up seconds too late: a charged R2 could be listed as
  walking.
- Boss stats counts what a boss does right after you parried or staggered it,
  like Malenia's answer to a parry, and the dive that begins her second phase.
  The time you had after a parry ends when she attacks again.
- A jumping attack in Boss stats takes from the jump until you can act after the
  landing. With some weapons it was cut in two and looked as quick as 0.1 s.
- What you did about a grab in Boss stats is what you did when it caught you,
  not when it hurt you.
- "No buffs" knows which effects come from consumables, greases, the physick and
  buff spells, instead of guessing by how long they last. A buff that is still
  on when the fight begins breaks it too, and so does a physick whose tears are
  over at once.
- The flowcharts leave out no more values that a script works out once and uses
  in several places, such as the odds behind some of Malenia's follow-ups.
- The flowcharts of Dark Souls III and Elden Ring know how big a boss is, so the
  distances of large ones like the Fire Giant are right.
- An act tells how close the boss walks up to you for more bosses, as "Closes in
  to".

## 0.7.1 — 2026-12-28

### Added

- Turning has an animation too, in Dark Souls Remastered, Dark Souls III and
  Elden Ring. Playing an act shows the turns, strafes and steps between its
  attacks, and a click on one of them plays it alone.
- Settings → General: the flowchart you want (Places, Blocks, List or Lua), and
  switches for the turns, strafes and steps, and for pictures that play under
  the mouse.
- Settings → General: what Home shows.
- The Lua names its variables after what they are for: `successDist` or
  `odds`, where it only said `v12`.
- Import a list of special effect names (CSV or text, `ID,Name`) for each game,
  in Settings → General or the menu of the Lua. The names show in the
  flowcharts, the Lua and the effect lists, under the ones you gave yourself.
- Name special effects by hand like acts: a selected attack lists the ones it
  starts, each with a pencil.
- Another flowchart, Tree: the same questions as Places from top to bottom, with
  a picture of every attack.
- Bosses with a script for each phase or weapon, like Soul of Cinder and the two
  Gundyrs, have them side by side above the flowchart, first one first.
- Where a boss fights differently after an animation, that animation is shown and
  plays with a click.

### Changed

- Home is tidier: nothing is listed twice, and its pages open and scroll
  faster, most of all the bosses.
- Blocks, List and Lua put steps that only remember something together, as "20
  steps" that opens with a click, and weights no longer look like odds.

### Fixed

- A text left in "Find a boss" no longer hides things on the other pages of
  Home.
- A right click on a condition offers its special effects to rename, not "OR".
- Naming a special effect that is on screen twice no longer closes the app.
- The last rows of a flowchart can be moved out from under the circle.

## 0.7.0 — 2026-12-28

### Added

- Steps, strafes, walking and backing off have an animation in the flowchart
  and the 3D viewer, in every game that has one for them.
- Four ways to look at a fight, switched above it: Places, by where you stand;
  Blocks and List, every question of the script in its own order; and Lua, the
  script beside its blocks. The last one used is kept.
- Point at an act, an attack or a special effect in the Lua and its animation
  plays beside the mouse.
- The Lua reads like the script that was written: `if` and `elseif`, `and` and
  `or`, loops and tables, no more `goto`. It is exact, too: compiled again it
  gives the game's own file for every script of Dark Souls Remastered, Dark Souls
  III and Elden Ring. `veyveytool inspect` prints it as well.
- Lua: click a line and its block of the flowchart lights up, click a block and
  its lines do.
- Elden Ring: put the boss you target into the phase you want with the command
  Force Phase, by its name or number, like `2` or `2.5`. Over 30 bosses, with the
  steps between two phases: Radahn's 1.5, Rennala's 2.5, Placidusax's four, and
  those with several bodies like Godfrey, the Fire Giant or the Scadutree Avatar.
- Dark Souls III: Force Phase and Next Phase. Choose the form of the Soul of
  Cinder (Sword, Lance, Curved sword, Staff, Gwyn), or a phase of 20 other bosses.
  Gwyn begins with your next hit, as the game wants it.
- Dark Souls Remastered: Force Phase and Next Phase for the Bell Gargoyles,
  Pinwheel, Sif, the Gaping Dragon, the Centipede Demon, Manus, and Ornstein and
  Smough. Point at a phase to see whether it was tried in the game yet.
- Dark Souls II: Force Phase and Next Phase for 23 bosses. Only the Fume Knight's
  were tried in the game yet.
- Bloodborne: Force Phase and Next Phase for the Blood-starved Beast, Father
  Gascoigne, Laurence and Ludwig. Untested, by the health that guides give.
- `veyveytool agent phases <game>` lists the phases of the boss you target: which
  one it is in and which it can be put into.
- Hotkeys imported from SilkySouls3 for the forms of the Soul of Cinder and the
  second phases of Oceiros, the Nameless King and the Deacons work here too. The
  boss has to be your target.
- The target's overview has a button for each phase of a boss, with the one it is
  in marked. So has the fight in Bosses & AI while it follows the game.
- Dark Souls II fights have Blocks and List too: every state with its questions,
  its attacks and the state it goes on in. A click on a state goes there. Code
  shows them beside the script.
- Home has five screens now, to choose from in its header; the one you pick
  stays. **Runs**: pick a run, and Set up opens its game, its splits, the save of
  the split you are at and a workspace for it, which is made if there is none.
- **Workspace**: Home is a workspace of your own. It starts with your splits,
  saves, target and notes; change its panes or use another workspace instead.
- **Carry on**: the last run, workspace, save, boss and note, each one click away,
  and one button for all of them together.
- **Bosses**: every boss of the game with its picture, pinned ones first. Practise
  loads a save before it or warps there, and opens its fight. Its saves, notes,
  splits and your recorded fights are beside it.
- **Launcher**: one search for your runs, workspaces, saves, bosses and every
  feature, with the arrow keys and Enter. Ctrl+D pins what you use the most.

### Changed

- Attacks and acts are no longer given names like "Fire shot" or "Steps aside"
  that nobody uses. An act shows the numbers of its animations, a move without
  an attack the script's own word for it, and either shows the name you gave it.
- The questions in a flowchart are short facts now: "Max distance: 5.5",
  "Angle start: 0", "HP ≤ 80%", instead of "How far away?" and "Where are you?".
- Script shows the whole script with its names to copy, save and share. Its
  "Plain words" and "Lua flowchart" are gone: they left questions out that Blocks
  has, and Lua has every function on its own.

### Fixed

- Elden Ring: the Lua and the flowchart of c2120 (212000_battle) name the special
  effect check that stood there as `?(150)`.
- Soul of Cinder: the flowchart says which of its five forms it shows, and a
  click on a form opens it.
- A click on the script a fight goes on in opens it for every boss: the Dancer of
  the Boreal Valley's did nothing.
- AI charts keep the source move when a cooldown copies its weight to a
  different move, and show choices passed directly to the move picker.
- The hit counter only changes the game's code once every part of the game is
  known to stand still. Before, it could crash the game in rare cases.
- If the hit counter can't start, nothing of it stays in the game.
- Starting the hit counter over and over no longer takes more and more of the
  game's memory.
- Splits that end with a boss or an event no longer risk a crash at the moment
  counting starts or stops.
- A save's setting you change during a loading screen stays as you set it.
- Dark Souls II saves can't bring Fast Quitout any more, as it could stay on
  after detaching.
- Dark Souls: showing dark areas is no longer undone by a save that brings its
  own Filter Override.
- What a save has turned on is turned off again after it, even if that doesn't
  work right away. If it doesn't work for long, you're told.
- Attaching to another game no longer starts the hit counter there if that game
  has no run.
- Detaching tries harder to leave nothing in the game, and tells you if
  something is left.
- A split no longer stays open when very much happens in the game at once.
- With 0 seconds between hits, two hits right after each other count as two.
- A new game starts the time over, even if you had no hits or splits yet.
- In a run through several games, a game you're done with no longer adds hits
  and time to the next one.
- Changing the character no longer adds to the time of a split.
- The keys for the next and previous run go through the runs of the game you're
  playing, also while the app shows another one.
- Undoing a load brings back the settings of the save that was there before,
  also after a restart.
- Importing a broken or malicious file of splits can't freeze the app any more.
- Elden Ring overworld tiles in the 3D map (such as Castle Sol) now load the
  walls, towers and buildings stored in their covering medium and large tiles,
  leave out plain shadow-only and reflection-only stand-in boxes, and draw one
  level of detail per model instead of stacking LOD meshes.
- A move that requires an effect to be absent no longer appears as a follow-up to that effect.

## 0.6.7 — 2026-12-26

### Added

- Vim's keys in every note: motions, text objects, counts, registers, macros,
  marks, visual modes, `/` and `:s`. The Vim button above a note turns them on,
  as does Settings → General → Notes.
- Type `[[` or `@` in a note to link something: attacks and acts of the boss with
  their picture, places, items, workspaces, runs, saves and other notes. The list
  narrows as you type. A link shows the name of an attack, not its number.
- Find any note with Ctrl+Shift+N, or search in every line of all of them with
  Ctrl+Shift+F: of bosses, places on the map, workspaces, splits and saves. The
  note is shown beside the list, and Enter goes to the line. `@er` first looks in
  one game only, and patterns like `roll|dodge` work.
- Your own keys for notes: Settings → General → Notes → Edit notes.lua opens a
  file for mappings, options and functions in Lua, written as for Neovim, like
  `vim.keymap.set("i", "jk", "<Esc>")`. It has examples to switch on and is read
  again as soon as you come back. Space f f finds a note, Space f g searches in
  all of them.
- Themes for the whole app: Catppuccin Mocha and Latte, Gruvbox, Nord, Tokyo
  Night, Rosé Pine, Dracula, Erdtree, a light Paper and High contrast, next to
  Rose, Amber and Ice. F12 lists them and shows each one as you go through.
- Make your own theme in Settings → Appearance: every color has a color wheel.
  Change only the background and everything else goes along. Copy a theme as text
  to pass it on, paste one, or edit the files by hand.
- The panel in the game has the colors of the theme too.

### Changed

- Unpacking Elden Ring's files for a map or a model takes about a fifth less
  time.

### Fixed

- Shortcuts stopped working until the next click after a note was closed with
  Escape, as in the splits.
- Shortcuts work right away in a pane that was popped out, and the search only
  opens in the window you're in.

## 0.6.6 — 2026-12-25

### Added

- Dark Souls Remastered shows the active effects of your character and of the
  target, with the time they have left. Give yourself one by its number, or
  take one away.
- Dark Souls II: give yourself an effect by its number. An item's effect has the
  number of the item, like 60010000 for the healing of a Lifegem.
- `veyveytool agent item` gives items in every game that has the Items page, not
  only in Dark Souls Remastered.

### Changed

- The shortest ready-made run of each game is called Any% now, not Story. That
  goes for the ones you already have, too.

## 0.6.5 — 2026-12-25

### Fixed

- Where panes of a workspace lie over each other, a click, the wheel or the
  pointer only reaches the one on top.
- Importing SilkySouls or DSR-Gadget brings all their hotkeys: those for the
  animation speed, target options, resistances and the selected warp stayed
  behind.

## 0.6.4 — 2026-12-25

### Added

- A panel in the game, for those with one monitor: switch practice options,
  load saves and count hits without leaving the game. Give "Open or close the
  panel" a hotkey in Settings → Game panel. It works with keyboard, mouse and
  controller, and the game gets none of that while it's open.
- The current split and its hits can stay in the corner of the game. Turn on
  "Split and hits in the corner" in Settings → Game panel.
- A hotkey that loads the save of the split you're at: "Load the current split's
  save" in Settings → Saves.

### Fixed

- The game gets keyboard, mouse and controller back when veyveytool crashes or
  is closed while the free camera has them.
- Dark Souls III could freeze on Linux when a message of veyveytool came up over
  it. With the panel, the corner line or the camera in use, messages are now
  drawn in the game itself.

## 0.6.3 — 2026-12-25

### Added

- Your own icons, moving ones too: 7TV emotes, AVIF files or one of the app's
  icons for workspaces, saves, save folders, profiles and runs. Right-click one
  and choose "Change icon…", or press B on a save. Search 7TV by a part of a
  name, typos allowed, or paste a link, an emote's ID or a file's path. Icons
  stay when you rename or move something, and work offline afterwards.
- Dark Souls II: "No Baby Jumps" makes a running jump always go its full
  distance, and "No Double Click" turns off actions bound to a double click,
  which delay the ones of a single click.
- Dark Souls III: "Stutter Fix", like the one in Elden Ring.
- Elden Ring: "No Achievements".

### Changed

- What veyveytool writes over the game uses the font of the app.

### Fixed

- The free camera waits until the game has loaded. Turned on during a loading
  screen, it started somewhere far away from the map.
- The numbers of a camera path's keyframes are above their markers in the game,
  not under them.

## 0.6.2 — 2026-12-25

Boss stats, recording boss fights and the fixes in this version are by
[sarowish](https://github.com/sarowish), who also makes
[bawa](https://github.com/sarowish/bawa).

### Added

- Elden Ring 2.7.2: `veyveytool agent damage er` lists every hit during some
  seconds, with the attack, who landed it and its full damage, even with No
  Death on.
- Elden Ring 2.7.2: record boss fights with `veyveytool agent record er on`
  while a veyveytool window is attached. Every fight keeps what the boss did,
  every hit, and how it ended. `veyveytool agent fights er` lists them.
- Practice has a new page for Elden Ring, Boss stats (`Alt+Shift+B`). Its Record
  button records every boss fight from then on, as attempts or as practice.
  The page charts your fights against a boss by how far you got or how long
  they took. Click one to see it from start to end: what the boss did, what hit
  you and what you landed. The status line of every page says what is being
  recorded.
- Boss stats lists every attack of the boss with how often it hit you, sorted by
  what hits you most, how likely it hits, how often it is used, or how many
  attempts it ended. An attack opens to its parts: when each one comes, how
  often it hit you, and how the numbers differ between the ways a combo can go
  on. Attacks you haven't met and bosses you haven't fought are there too, read
  from the installed game.
- Boss stats tells what worked against each part of an attack: how often it hit
  you while you rolled, jumped, ducked, attacked or walked, with every try in a
  chart by how early you dodged or how far away you were. A try opens its fight
  at that attack. Attacks that never got near you don't count.
- Boss stats measures the opening after each attack: how long it usually is,
  how short it ever was, and which ones you let pass although something you did
  before would have fit. Every punish you tried is listed with how often it
  landed, its damage, stance damage and damage per second, how often you were
  hit, and a timeline of how it fits. Attacks can be sorted by their opening and
  by what you land after them. "Should fit" lists what you never tried against an
  attack although it is quick enough, reaches far enough and you have the
  stamina, going by how it went against its other attacks or other bosses.
- Boss stats shows what a boss does after each attack and what makes that more
  likely, such as drinking, and how often it uses the attack by where you stand.
- Boss stats keeps fights in categories, each with its own numbers. A category
  has a name, fails on death or on the first hit, and can have rules: no roll,
  jump, sprint, Ashes of War, status effects, buffs or talismans. Fights say
  which rules they broke, and "Should fit" leaves out what the rules forbid.
  Several categories can be shown combined, and a fight can be moved to another
  one.
- Boss stats has filters: only fights with some weapons, only what you did before
  an attempt failed, and without fights that had No Death on or where hits may be
  missing. Each filter that is on shows beside the menu and goes away with a
  click.
- Boss stats can show the attacks of one phase of Morgott and Maliketh, with
  numbers from that phase only.
- Boss stats has a list for each boss of a fight against several, such as the
  Godskin Duo, and can show only what they did while both were alive, or alone.
- Boss stats can save a dodge, a punish or any moment of a fight as a strat: click
  its star and name it. A strat is a strategy note with a timeline of what the
  boss and you did, so it still makes sense in an exported note or without the
  recording. The star above the attacks lists every strat against the boss. The
  notes in Bosses & AI can show only strats, or leave them out.
- An attack in Boss stats opens in Bosses & AI, where it plays in 3D and on its
  timeline. Bosses & AI says how often you met each act in recorded fights, and
  leads back to its numbers.
- Drag along the chart of Boss stats to count only the fights in that range.
- An opened fight in Boss stats says how long you spent hitting, chasing the boss
  and waiting.
- Hotkeys that start and stop recording boss fights, and that switch between
  attempts and practice. A line over the game says what they did. Add them in
  Settings → Global hotkeys.

### Fixed

- Elden Ring 1.17: No Hit, and No Attack and No Move of the target, work again.
  They changed the wrong place in the game's memory, which could crash it.
- Map, Camera and Bosses & AI keep the arrangement of their panes after a
  restart, like the other pages.
- Small pictures of attacks are smooth instead of grainy.
- A rare SQLite bug that could damage the file with your notes, workspaces and
  settings while two veyveytool windows were writing to it.

## 0.6.1 — 2026-12-25

### Added

- Camera: sliders for how fast the free camera flies and turns and how smooth it
  is, and a switch to invert looking up and down.
- Right click a split in Hits or in a run to load its saves, warp to its boss or
  show it on the map, open what's linked to it, make it the current one or tie
  more to it.

### Changed

- The free camera starts, stops and turns smoothly instead of at once. Quarter
  tilts and the way back upright glide, too.

### Fixed

- Free camera: while tilted, left is left and up is up on your screen. Flying
  diagonally is no longer faster than straight ahead.
- Free camera: flying and turning no longer stutter. A frame was skipped about
  twice a second.
- Free camera: looking around with the mouse did nothing in games that keep
  putting the pointer back in the middle, like Elden Ring.
- Free camera: while you fly, your character no longer walks, attacks or uses
  items from the keys, buttons and mouse you fly with.
- Elden Ring's 3D map with textures drew some ground bright red and purple, for
  example around the Black Blade Kindred in Greyoll's Dragonbarrow.
- The 3D maps of the Depths, Sen's Fortress and New Londo Ruins were hidden in a
  plain box.
- 3D maps no longer open right under a ceiling or inside a tree. The Depths,
  New Londo Ruins and parts of the open world did.
- Dark Souls II: Stamina showed a number in the billions. It's now the one the
  game's own menu shows.

## 0.6.0 — 2026-12-25

### Added

- Hits: a new tab that counts the hits you take in each split of a run. It
  keeps the best attempt, the shortest times and what happened in earlier
  attempts, and shows how you're doing against the best. It works as a pane in
  your own workspaces too.
- Hits count on their own in Dark Souls Remastered, II, III and Elden Ring.
  Hits within 3 seconds are one, a boss's death goes to the next split and a
  new game starts another attempt. Each can be changed or turned off in
  Settings → Hits.
- Pause the counting to practice, change the number of the attempt and the best
  attempt's hits, or forget the best. A split can also end with any event, by its
  number. For games that aren't attached the time can be started and stopped by
  hand.
- Send each hit to a web address, as AutoHitCounter does, for bots and pages
  that already work with it.
- Keys and gamepad buttons for the hit counter that work while the game has the
  focus: add, take back, split, undo, reset, pause, the time and more.
- Click a run's name to switch to another one: search, favorites, how each one
  went, and ready-made runs for every game, such as all bosses or only the
  story. Pick several games to play them in a row.
- Hits opens up in the sidebar too, to jump to a run or to another game's runs.
- "Look" in the Hits tab changes the splits: colors, alternating rows, columns
  and their order, sizes, and areas as a column or as headings that fold.
- Splits know what they're about: the boss that ends them, places, items and
  workspaces, their saves with a Load button, and a note with `[[links]]`. Each
  opens where it belongs, and a boss or place on the map lists its splits.
- Saves can bring settings along: with "Setting when loaded" a save, or a whole
  folder of them, always has No Death on, or whatever else you choose. The
  details list what will change, and it's put back when you load a save without
  it or detach. What you switch by hand stays the way you set it.
- Share a run as a code: "Share" in its menu copies it, and Import… adds the one
  you copied. Saves, hits and other links stay with you, notes only go along if
  you choose that.
- An overlay for OBS: put one address into a browser source and leave it there.
  The app chooses the design, and hits, runs and colors change on stream right
  away. It comes with looks after HitCounterManager's pink and classic designs,
  AutoHitCounter and peepoRun, each with its own colors from a color wheel,
  font, sizes and areas that fold. Your own CSS goes on top, and at the end it
  says "Run complete". HTML designs made for AutoHitCounter or HitCounterManager
  can be added as they are.
- Import from AutoHitCounter, HitCounterManager and peepoRun: runs with their
  splits, areas, attempts and best hits, plus hotkeys and overlays. The app and
  the setup find them by themselves, or open one of their files. Their own files
  stay as they are, and importing again only adds what's new.
- Setup's import in the app: Settings → General → Import… (or search for a
  tool's name with Ctrl+K) looks for other save organizers and hit counters and
  brings along what you tick.
- Import hotkeys from other practice tools: TarnishedTool, SilkySouls 1 to 3,
  ERTool, DS3Tool, johndisandonato's tools for Elden Ring and Dark Souls III,
  DSR-Gadget and DS2S META. Keys that make something faster or slower come along
  too. What TarnishedTool switches on from the start becomes attach options.
  Keys you type with get Alt or Ctrl+Alt here, since hotkeys work everywhere,
  and the list shows which.
- The import, in the app and in setup, lists all that comes along and what stays
  behind, and only replaces what you've set here if you tick that. A file or
  folder it doesn't find by itself can be chosen.
- Saves imported from another organizer take no extra space on Btrfs, XFS and
  Windows' Dev Drives. On other disks only what's really in a save is copied,
  which is about a quarter of an Elden Ring save, and even less on Windows. The
  import says how much it takes before it starts and never fills up the disk.
  Your copies and the other organizer's files never change each other.

### Fixed

- "Kill All But Target" works in Elden Ring 1.17.2.
- "Live" shows on which side of the enemy you stand in Elden Ring too. It always
  said you were in front.
- The flowcharts of the Tree Sentinel, Loretta, Radahn and a few others have the
  first part of the fight. Only the opening or a later part was shown.
- In the flowcharts, two answers for the same side say from which angle to which
  they go, and steps, dashes and teleports of Dark Souls III have proper names.

## 0.5.54 — 2026-12-25

### Fixed

- Health, stats, your place on the map and switches like No Death work right after
  a warp to a boss in Elden Ring and Dark Souls III. They were stuck on the
  character from before the loading screen until the next one.

## 0.5.53 — 2026-12-25

### Changed

- Ctrl+J and Ctrl+Shift+J go to the next and previous pane, so it no longer needs
  an F-key. Ctrl+F6 still works.
- While you hold Ctrl, only the pane the shortcut goes to shows it. The hints stay
  for a moment after Ctrl goes up, for keyboards that let go of it when you press
  Fn.

### Fixed

- Attaching to Elden Ring while in the world works again. It never finished since
  0.5.51.
- Ctrl no longer seems stuck after you switch to another window or monitor while
  holding it.
- Shortcuts in the sidebar are no longer cut off or under an arrow.

## 0.5.52 — 2026-12-25

### Added

- Saves opens up in the sidebar, like Practice, to jump to a game or profile.

### Changed

- "All attacks" lists only the attacks in Dark Souls II too, with the number the
  flowchart gives them. "Every animation" still has the rest.

### Fixed

- The flowchart of a boss that opens with one move, like Midra, shows the whole
  fight under "Usually" with that move as the first, not only the move.
- Every grab has its pink dot.
- The demo shows whether a place on the map is killed or found, instead of waiting
  for the game.
- Importing a loadout or a preset selects the one you imported.
- A popped-out pane opens as large as what's in it and can be made as small as a
  single bar. Its status line no longer takes room of its own.
- The sidebar fades out where it goes on, so a small window shows that it scrolls.
- Buttons go on the next line in a narrow pane instead of being cut off.

## 0.5.51 — 2026-12-25

### Added

- "Live" lights up the attack an enemy does in Dark Souls Remastered too, and the
  target view shows its animation.
- Elden Ring: "You are here" on the 2D and 3D map, with your trail, and
  saves note the place they were made at. The 3D map has pins for the graces.

## 0.5.50 — 2026-12-25

### Added

- Global hotkeys can change a number instead of setting it: "up 0.25" and "down
  0.25" as the value of Game Speed, for example, or "1 or 2" to switch between
  the two. It works for every number in every game, and for
  `veyveytool command run` too.
- More of Elden Ring's switches in Dark Souls III. Player: rest, ember, Red
  Tearstone HP, infinite durability, and the active effects with a button to
  remove each, or add one by its number. Target: no AI for everyone else.
  Utility: freeze the world, no roll, guaranteed drops, disable events, hide the
  map, objects, characters or effects, and draw hitboxes, collision, ragdolls,
  event areas, paths and what enemies see.
- Dark Souls Remastered: die, and hide the map, objects, characters or effects.
- The target view says who you target in Dark Souls Remastered and III.

## 0.5.49 — 2026-12-25

### Added

- Travel shows which bosses are dead and which bonfires or graces are lit in
  the game you play.
- Dark Souls III knows which bosses are dead and which bonfires are lit, on the
  map too. Travel can light one bonfire, all of them, or a preset of your own.
- Bosses can be revived in Dark Souls Remastered, III and Bloodborne: they are
  back the next time their area loads. In Dark Souls III also as if you had
  never met them.

### Changed

- Dark Souls Remastered: checking which bosses are dead no longer runs anything
  inside the game.

## 0.5.48 — 2026-12-25

### Added

- Dark Souls II catches up. Player: no hit, one shot, infinite casts, no soul
  gain, no soul memory gain, stamina, animation speed, heal, Red Tearstone HP,
  die, restore casts, and two saved positions that also work from another area.
  Target: no damage and speed. Utility: no death, no damage and no AI for
  everyone, hide characters or the map, guaranteed drops, game speed and save
  now. Most can be attach options too.
- The target view in Dark Souls II shows poison, toxic and bleed, damage taken
  per element, and "Live" lights up the attack it does. Its chart can make the
  enemy you target repeat an attack.
- Dark Souls Remastered has a game speed outside the camera.
- Bloodborne: no death, no damage and no hit for everyone.

### Changed

- "Live" in Dark Souls III goes to the part of the fight the boss's effects put
  it in, like in Elden Ring.

### Fixed

- The original Dark Souls II read where characters face from the wrong place.
- A tooltip no longer covers a right-click menu that was just opened.
- "Live" keeps the row of the chart you are in on screen when you move.

## 0.5.47 — 2026-12-25

### Added

- Items: loadouts for Dark Souls Remastered, II and III. Save items with their
  upgrade and infusion under a name and spawn them all at once. Files from
  SilkySouls 2 and 3 can be imported.
- Travel: Dark Souls II has presets of bonfires that are lit together, like
  Elden Ring's graces.
- Dark Souls III catches up. Player: no damage, no hit, infinite poise and
  consumables, HP, FP and stamina, heal, die, animation speed, every stat, and
  two saved positions. Target: HP, speed, no damage, no stagger, no attack, no
  move, no AI, and repeat an attack. Utility: no death, damage, attacks or
  movement for everyone, and freeze.
- The target view in Dark Souls III shows poison, toxic, bleed and frost, damage
  taken per type, active effects and the attack it does, so "Live" lights up its
  attacks too.
- Maps show where you are in Dark Souls III.
- Dark Souls III has attach options: switches that turn on by themselves when
  the game is found.

### Fixed

- Elden Ring loadouts spawned the wrong item when several have the same name: a
  spell like Glintblade Phalanx came as the Ash of War.
- The Cemetery of Ash and Cemetery Shades are spelled right.

## 0.5.46 — 2026-12-25

### Added

- Bosses & AI: "Live" shows the enemy you target in the game: its chart, the
  part of the fight its HP is in and where you stand, all moving along with the
  fight. In Elden Ring the attack it does lights up too, but which side of it
  you're on isn't known there yet.
- Elden Ring can make the enemy you target repeat an attack, like Dark Souls:
  the repeat button beside the attack, or a right click on it in the chart.
  "Stop repeating" is in the bar at the top.

## 0.5.45 — 2026-12-25

### Added

- Dark Souls II: attacks are told by their hits and shots instead of a number.
- Dark Souls II bosses have the fight chart too: which attacks they pick by HP,
  distance and where you stand, with the odds, what they open with and how
  their combos go on.

### Fixed

- Camera: in a small window the page scrolls and shows all of it, and the list
  of keys says which column is the gamepad.
- The search for a boss is no longer squeezed by the game's folder in a small
  window.

## 0.5.44 — 2026-12-25

### Added

- Saves: Delete and F2 delete and rename, and everything a delete takes with it
  is marked.

### Changed

- Dragging looks and works the same everywhere: panes, tiles, pages, saves and
  splits. Escape puts things back, on a canvas too.
- In Items and Travel the first result is selected already, so searching and
  pressing Spawn or Warp is enough.
- Looking at many bosses no longer keeps all of them in memory, only the last
  few. After twelve it's about 45 % less.

### Fixed

- A pane that comes back from its own window, or that you show again, goes back
  to where it was.
- Naming a layout no longer squashes the top of the page.
- The 3D view of an enemy cuts nothing off in a narrow pane.
- A boss's fight fits in a narrow pane of a workspace: the bar above it isn't
  half the pane, the chart gets smaller and the legend stays clear of the
  circle.

## 0.5.43 — 2026-12-25

### Changed

- Dark enemies are lit more in 3D and in pictures, so that you can see them.
- Pictures of attacks are finer, and take a quarter of the memory.
- Bosses & AI starts with a picture of every boss or enemy. The four squares
  beside a boss's name lead back to it.
- Enemies with the same name show what tells them apart.
- A filter that finds nothing says so once and not in every pane, and an attack
  without a name shows its number once.
- The 3D map only says what is in it. How long it took to load is in the
  tooltip.

## 0.5.42 — 2026-12-25

### Changed

- Elden Ring bosses need 400 MB less memory, and the first one you open is ready
  0.7 seconds sooner. For that, 38 MB are kept in the cache folder.
- Memory that reading game files needed is given back a few seconds later, in
  every game.
- Elden Ring's and Sekiro's game files are unpacked on every processor core.
- Textures of the newer games are decoded several times faster.
- Bosses and enemies open up to seven times faster, most at least twice as fast.
- 3D maps are ready sooner, in Dark Souls II in half the time.

### Fixed

- Windows: the app starts with a damaged session file. Now and then it waited
  for the file in a way that kept it open.

## 0.5.41 — 2026-12-25

### Added

- The Saves tab shows the game's save file under the list. When the game saves
  to another one, because of a second Steam account or Seamless Co-op, it says
  so and switches to it with a click.

### Changed

- The Camera page looks like the other ones: switches light up as tiles, what
  belongs together is in named groups, and the controls have the full height.
- Lists of places and items show twice as many entries, with their category in
  a column of its own.
- The filter field has a button that clears it, and panes without a match just
  say so.

### Fixed

- A damaged settings file could keep veyveytool from starting, or its settings
  from ever being saved again. Now it's set aside, the status line says so and
  where, and the defaults are used.

## 0.5.40 — 2026-12-25

### Added

- On a canvas, drag anywhere in a pane with `Alt` held to move it, and with
  `Alt` and the right button to resize it by its nearest corner.
- Right-click a pane's header to add it to a workspace, move it to another one,
  or put another pane of its page beside it.

### Changed

- Zooming a workspace's canvas makes the panes themselves smaller or larger,
  with everything in them, so more fits on the screen. They become icons only
  when zoomed very far out.
- Panes on a canvas can be made smaller, down to a few lines.
- New workspaces are a canvas. A new pane goes where there's room for it and is
  as tall as what's in it.

### Fixed

- Clicking panes on a canvas marked several of them.

## 0.5.39 — 2026-12-25

### Added

- A save can be read-only: right-click it. Once it's loaded the game can't save
  over it, and loading another save lets it again.
- A button for a new folder next to Import.
- Shift+click a selector, such as the map's areas or a save's game, to search
  it instead of opening its list.
- `Ctrl+D` and `Ctrl+U` go half a page down and up in lists and searches.
- The 2D map lists its controls behind "?", like the 3D one.

### Changed

- Renaming a save happens in its row, and deleting or replacing one is asked
  there too, or next to the button that was clicked. Everything else is asked
  above the list instead of below it.
- The menu of a save says what goes where and has its keys at the right edge.
- Images for the app and for workspaces are chosen in the system's file dialog.

## 0.5.38 — 2026-12-25

### Added
- Rearrange every page: drag a group or a pane by its title. "Edit layout" in
  the layouts menu also hides what you don't need, and brings it back.
- Give special effects names, in Bosses & AI by right-clicking them, or in the
  effects of the player and the target. A name counts everywhere in that game.

### Changed
- Switches and buttons are tiles in named groups, such as "Infinite" or the
  boss an event belongs to. Right-click one to copy its command.
- Panes are as tall as what is in them, until you size them yourself. In a
  small window the page scrolls, instead of squeezing every pane.
- Bosses & AI: the wheel button pans the charts, and a drag may start on an
  attack.
- Bosses & AI: the floor below the 3D model reaches as far as the attack does.
- Bosses & AI: the flowchart fits far more on the screen. Questions, arrows and
  one line per attack with its picture, name and odds; special cases and
  follow-ups are tabs above it.
- Bosses & AI: the circle can grow, and then shows the likeliest attacks where
  they happen.
- Bosses & AI: places have words instead of numbers, such as "You are on the
  balcony", in Dark Souls, Dark Souls III and Elden Ring. The usual fight is
  the one in the boss room.
- The event log is on the Events page, beside the flags.
- The pages of Practice are in the sidebar, below Practice, instead of tabs at
  the top. Drag them into your order, and right-click one to hide it.
- `Ctrl+1` to `Ctrl+9` open the pages in the order of the sidebar.
- Search and the layouts are beside the page's name.
- Menus and open lists stand out from what is behind them.

### Fixed
- 3D map: regions of Dark Souls III and Elden Ring show their own number.

## 0.5.37 — 2026-12-25

### Added
- Bosses & AI has a new flowchart. Read it from left to right: where you stand,
  how far away, and what the boss can do there with its odds. It asks for the
  side or the distance first, whichever makes the chart shorter.
- A small circle shows you around the boss. Drag yourself anywhere, and the row
  for that place lights up.
- The chart lists special cases, such as what Morgott does when you are down or
  after eight moves. Click one to see the whole chart for it.
- The chart lists what can follow each attack, by side and distance. The
  attack's pane has them too: pick one after the other to build a combo.
- Attacks have names that say what they do, such as "Dash slash", "Grab" or
  "Slash, leaps back". The names you give them still come first.
- Small marks show which attacks are grabs, can be parried, shoot something,
  or can't be interrupted.
- "All attacks" shows a picture of every attack the enemy has.
- Fights with several bosses, such as Ornstein and Smough, the Godskin Duo or
  the Demon Princes, let you switch between them at the top.

### Changed
- Bosses & AI: the boss list is now a dropdown on the boss's name, with a
  search. Notes, the 3D model and the attack you picked are on the right.
- Bosses & AI: click or drag anywhere on an attack's timeline to go there.
- Bosses & AI: resting on a picture plays the attack at the speed it has in the
  game, for every enemy.
- Bosses & AI: Dark Souls II bosses open with their attacks. Its AI works
  differently, so there are no odds for it yet.
- Bosses & AI: conditions under Assume read like sentences, and one press takes
  them all back.

### Fixed
- Bosses & AI: Morgott's chart is right now. It takes into account the effects
  a boss starts the fight with, and shows his later moves in their own part.
- Bosses & AI: attacks that use another enemy's animation have a picture. They
  used to say that the animation is missing.
- Bosses & AI: playing an attack is smooth. The whole window used to be drawn
  again for every frame, which was slowest with big bosses such as Bayle.
- Bosses & AI: Dark Souls III's Demon in Pain and Demon from Below are no longer
  invisible.
- Bosses & AI: text no longer runs out of its box in the chart.

## 0.5.36 — 2026-12-24

### Fixed
- Bosses & AI: clicking an attack of Morgott, Malenia or another boss with many
  combos no longer freezes veyveytool. The list shows the attacks that can
  follow directly.

## 0.5.35 — 2026-12-24

### Fixed
- An empty or older file with attach options no longer keeps veyveytool from
  attaching. Options the file doesn't have are off, and a damaged file is set
  aside.
- Attaching works even if one of the attach options can't be turned on.
  veyveytool stays attached and says which one it was.
- veyveytool no longer takes settings out of gubtool's folder.
- You can type any letter in the 3D map's search. Letters that are also
  shortcuts used to be swallowed.
- Pressing a button no longer makes all the others flicker, and pressing
  several quickly runs each of them.
- The message after pressing a button no longer moves the whole page up.
- Switching the map to 3D opens the place you selected.
- The 3D map says when it can't find the game's folder. It used to show
  "Reading" without end.
- Bosses & AI: a question the charts can't answer, such as whether you stand in
  a certain part of the arena, no longer counts as a yes. Taurus Demon, Asylum
  Demon and Kalameet show their usual moves again instead of one special one.
  The question is listed under Assume, so you can answer it yourself.
- Bosses & AI: the behavior tree goes on after the move a fight or a phase
  opens with. Morgott, Margit, Friede, Pontiff Sulyvahn, Midir, Rennala and
  about 80 other fights show moves that were missing. The opening move is
  marked First.
- Bosses & AI: moves a boss only has in a certain state, such as while you guard
  or while it has a special effect, get a part of their own in the tree, with
  that condition written in front.
- Bosses & AI: combo follow-ups that depend on where you stand are shown for
  Dark Souls III, and for Margit, the Fire Giant, Mohg, Godrick and more in
  Elden Ring. They are listed under the move they come after, by angle and
  distance.

## 0.5.34 — 2026-12-24

### Fixed
- Setup and updates say so when GitHub's hourly limit for your internet
  connection is used up. They used to claim the repository is private and ask
  you to sign in.

## 0.5.33 — 2026-12-24

### Fixed
- `Ctrl+K` shows again what a search can start with: `@` for games, `#` for
  bosses, checkpoints and items, `>` for commands. Lists with several games
  show the `@` too.

## 0.5.32 — 2026-12-24

### Fixed
- A shared canvas workspace keeps where its panes are. It used to arrive as
  tiles.
- Maximizing a pane works on a canvas.
- On a canvas, Alt and an arrow go to the pane that is really that way, not to
  one beside it.
- Buttons on a heading in the sidebar no longer fold it as well.
- Windows: a damaged file with window positions is replaced even if something
  still has it open for a moment.

## 0.5.31 — 2026-12-24

### Fixed
- Elden Ring: a target from before a loading screen is forgotten instead of
  being read and changed after its character is gone.
- Dark Souls III: gestures are in the list of items.
- Elden Ring: Infinite Poise, Torrent Anywhere and Map In Combat are never left
  half on when the game refuses a part of them.
- A target's health can only be set to 0 to 100 percent.
- Elden Ring: Kill All But Target no longer stops at a character that is just
  appearing.
- A game that can't be read says what to do about it.

## 0.5.30 — 2026-12-24

### Changed
- `veyveytool --help` is shorter and easier to read.
- Game folders in Bosses & AI are shown from your home folder, like
  `~/.local/share/Steam`.

## 0.5.29 — 2026-12-24

### Fixed
- Dark Souls: a target's list of acts no longer has those of another enemy whose
  number ends the same.
- Dark Souls: the second weapon of the right and the left hand are no longer
  mixed up when you break a weapon.

## 0.5.28 — 2026-12-24

### Fixed
- Dark Souls III and Bloodborne: items, warps, menus and events are refused
  until a character is loaded. Before, using them on the title screen could end
  the game.
- Elden Ring: restoring a position works while you ride Torrent.
- "Repeat Last Action" says so when the target hasn't attacked yet.
- Dark Souls II: the attacks of a target are read right after the game
  restarted.
- Dark Souls II: showing whether the Belfry Gargoyles' gate is open made the
  game look it up ten times a second in the Lost Bastille. Opening and closing
  it are now two actions; a hotkey for the old one has to be set again.
- Controller shortcuts that wait for a second button work while a stick moves.
- Dark Souls II and Elden Ring: an item you can't hold any more of isn't
  spawned, instead of asking the game for none or fewer.
- Elden Ring: restoring a position saved in another cave, dungeon or world warps
  there. It moved you within the current one. When the warp fails, you see why.
- Elden Ring 1.02.3 and older: Infinite Poise reads the right value.
- Notes: a video whose name begins with a dash can't pass options to mpv, and a
  video file that is gone is reported.
- Dark Souls II: resetting enemies in an area without any no longer reads past
  its empty list.
- Dark Souls III: a target from before a loading screen isn't used after it.
- Elden Ring: a warp during a loading screen is refused. The game ended on the
  title screen.

## 0.5.27 — 2026-12-24

### Fixed
- When a game stops late, on Linux, it gets its own state back before it goes
  on. Before, that could end the game.
- Dark Souls: attaching for the first time, on Linux, no longer sets the last
  byte of the game's code to 0.
- Dark Souls: when a repeated attack or a warp fails halfway, everything that
  can be undone is undone, and the first error is the one you see.
- Recording a controller shortcut no longer picks the wrong controller when a
  button held on another one is let go.
- `veyveytool agent` takes names with quotes in them.

## 0.5.26 — 2026-12-24

### Fixed
- veyveytool no longer stands still for 15 seconds when the game ends in the
  middle of an action.
- Dark Souls II: lowering a stat no longer changes the game's code back while
  the game still runs it, and changes nothing while an earlier action is
  unfinished.
- Bloodborne: an action waits for one the game hasn't finished, instead of
  replacing it.
- Dark Souls: a Pyromancy Flame from +10 on is shown with its name.
- The window is no longer drawn again every second while nothing changes.
- Updating leaves your own `GIT_SSH_COMMAND` as it is, and respects the SSH
  command of the repository it updates.
- Reading big archives takes less memory, most of all on Windows.
- Archive indexes are decrypted 30% faster on processors with AVX-512.

## 0.5.25 — 2026-12-24

### Fixed
- Setup can be closed while it looks for things to import, and doesn't wait
  forever for an answer. Checking a new version before it is installed doesn't
  either.
- What changes in the camera tool while it stops is saved too, and what can't be
  saved is tried again.
- Fights: a script with very long conditions no longer takes all the memory.
- An effect file that is cut off is an error instead of showing wrong curves.
- A new choice that another veyveytool window saved first is reported, instead
  of silently not being saved.
- Lines on the ground no longer vanish when one end is behind the camera.
- Textures with an odd size keep their last row and column in the distance.
- A 3D map's list of maps keeps your search when its pane moves to another
  window.
- What a loading screen takes away is set again even when the player couldn't be
  found right after it.
- Elden Ring: spawning items no longer lets the game write next to where dialogs
  keep theirs.
- When a game takes too long over an action, the next one waits for it to
  finish. It could replace what the game was still doing.
- Stats that would take the level below 1 are refused before anything changes in
  Elden Ring, Bloodborne and Dark Souls II, and a stat goes back when the game
  can't level up. More than 999,999,999 runes are as many as Elden Ring holds.
- Dark Souls II: a huge number of items gives as many as you can hold.

## 0.5.24 — 2026-12-24

### Fixed
- Dark Souls II: opening a second menu while one is open no longer leaves the
  character unable to act after closing them.

## 0.5.23 — 2026-12-24

### Fixed
- When a load can't be taken back, the copy of what you had stays under a name
  of its own. The next load could write over it.
- An import you stop adds no more games or profiles, and its progress stays where
  it was.
- Detaching while the camera tool changes the game: when something can't be given
  back, the tool stays, so that detaching again tries it again.
- Dark Souls Remastered: noclip gives No Damage back also when the character
  can't be read at first. It stayed on.
- Elden Ring: No Damage is set again after every loading screen. What a load
  resets in Elden Ring and Dark Souls II is also tried again when it fails.
- AI scripts made to exhaust memory are also refused when only their conditions
  are long.
- Setup on Windows no longer reads or changes a desktop shortcut you didn't ask
  for.
- Fight trees: "and" and "or" between comparisons of the same roll give the right
  chance. "1 or 2" of four counted as 44% instead of 50%.
- Updates: a download from your own link gives up when nothing arrives for half a
  minute, and checking the new program never waits longer than 20 seconds.
- Global hotkeys: turning them off on KDE only removes launchers veyveytool made
  and says when it can't. On Hyprland a reload that failed is no longer reported
  as done.
- Dark Souls II: a menu opened from veyveytool keeps the character still until it
  is really closed, also when the game can't be read for a moment.

## 0.5.22 — 2026-12-24

### Fixed
- Canvas workspaces: Delete, Escape and the Alt keys pressed in a pane's own
  window no longer change the canvas in the main window.

## 0.5.21 — 2026-12-24

### Fixed
- Bosses & AI: each game keeps its own playback, chosen script, distance and
  health, so a pane in its own window or a workspace no longer acts on the
  game open in the main window.
- Settings: emptying the value of a global hotkey no longer removes its field.
- 3D map and 3D model: opened in two windows or twice in a workspace, one pane
  shows the view and the others offer to take it, instead of both redrawing it
  for each other. The 2D map fits every pane it is in.
- Elden Ring Nightreign: files of its DLC archives are found.

## 0.5.20 — 2026-12-24

### Fixed
- Dark Souls II: the pseudo-Lua of a boss's states puts what runs after an
  if and else in the right place.
- 3D map: what is selected and the height cuts stay with the game and map they
  were made in, and choosing another game folder loads its maps.
- Bosses & AI: a graph in its own window no longer closes the app when another
  boss is chosen in the main one.
- Bosses & AI: the notes pane no longer shows a note of the game used before.
- Bosses & AI: the list of all enemies scrolls smoothly in every game.

## 0.5.19 — 2026-12-24

### Fixed
- Dark Souls III: turning off what remembers the locked on enemy puts the
  game's own code back. It wrote a wrong instruction, which could crash the next
  lock on.
- Dark Souls II: changing a stat tells the game the right souls, and lowering
  one the right number of levels.
- Dark Souls III: the menus open without a leftover value from the command
  before them.
- Dark Souls: turning on a debug drawing calls the game the way it expects.
- Dark Souls: two kinds of enemies showed their bleed and toxic immunity the
  wrong way round.
- Elden Ring: 30 weapons that can't take an Ash of War, such as the crossbows
  and seals, stop at their last upgrade like the others.
- Elden Ring: the flask of 13 charges can still get its last one.
- Elden Ring: Mass Revive Bosses works without Shadow of the Erdtree.
- Dark Souls II: Alsana's Seal Undone looks at both of the flags it sets.
- Camera: deleting the first keyframe can't push two others onto the same
  moment.
- Camera: letters picked as a key work, also those picked before, and the picker
  only offers keys that reach the game.

## 0.5.18 — 2026-12-24

### Changed
- `veyveytool agent flag` works for Dark Souls II and Elden Ring too.

## 0.5.17 — 2026-12-24

### Fixed
- Elden Ring: No Map Acquired Popups, Reduced Targeting View and the flask
  upgrades call the game the way it expects. They could have crashed it.
- Dark Souls II: Scholar of the First Sin: the same for spawning stacks of items
  and for skipping the Ivory King's gauntlet.
- Elden Ring and Dark Souls III: an FPS cap of 0 and negative speeds are refused
  instead of written into the game.
- Two windows: when both add a map instance or workspace at once, the later one
  no longer changes which one the other has open.
- Camera: a keyframe put before others can't push two of them onto the same
  moment.

## 0.5.16 — 2026-12-24

### Fixed
- Camera: a path stops taking keyframes where it would become too long to load
  again.
- Camera: at constant speed the last keyframe can go to any time after the
  holds; the moves share what's left. It used to stop at a time that showed
  nowhere.
- Importing saves: a folder that a save manager lists as a save is reported
  as unreadable instead of failing the import.

## 0.5.15 — 2026-12-24

### Fixed
- Turning on hotkeys for niri or Hyprland keeps a config that's linked to your
  dotfiles linked, and as readable as it was. veyveytool's own settings too.
- Hyprland: hotkeys load when the config folder isn't `~/.config`.
- Hyprland: a hotkey works when what it runs has a `#` in its name.

## 0.5.14 — 2026-12-24

### Fixed
- Two windows, or veyveytool and bawa, can load a save at the same moment. The
  game's save could end up as a mix of both.
- Dark Souls: one setting that can't be turned on again after a loading screen
  no longer keeps the others off.
- Dark Souls: the picture gets its own colors back after the camera's light
  control even when the game can't be written for a moment.
- Dark Souls II: the character can move again after a menu veyveytool opened,
  also when the first try fails.
- A damaged skeleton or animation file is reported, where a small one could fill
  the memory.
- An enemy bullet that drops others almost without pause no longer freezes the
  3D view.
- Attack chances are right when only one number can be rolled.
- Camera: at constant speed only keys that have a time of their own can be given
  one. The end of a hold goes exactly where you put it, and the moves after it
  keep their length.
- Camera: a key at an extremely late time, typed or from a shared path, no longer
  freezes the app. A path can be up to a day long.

## 0.5.13 — 2026-12-24

### Fixed
- A damaged enemy script is reported, where a few bytes of it could fill the
  memory or close the app.
- Attack chances that depend on a roll being exactly one number, or on several
  comparisons with one roll, are right. They counted as certain.
- Fight trees understand script lines with `table.field` in them.
- The in-game overlay shows its picture again after the game briefly lost it.
- Loading a save writes exactly the file veyveytool checked, also when bawa
  changes the game's save file at that moment. When a load can't be taken back,
  a copy of what you had always stays.
- Linux: an overlay already in the game is found also after its file was cleaned
  out of the cache. The game could end up with two of them. An older one that
  can't be replaced any more asks for a restart of the game.
- A controller button bound on its own and as a triple tap still works when you
  tap it twice. Those taps did nothing.
- Recording a controller hotkey starts over when the controller disconnects
  halfway. It waited for a button that was never let go.
- Camera: what the free camera changed is given back even when the game can't be
  written for a moment. Noclip could leave No Death on or gravity off.
- Camera: with constant speed the timeline shows keys where playback reaches
  them. Game speed keys stop at 5×, the fastest a shot plays.
- Dark Souls II and Elden Ring: what you had on is turned on again after every
  load. One unreadable moment could skip it.
- Elden Ring and Bloodborne: reading event flags while the game loads can no
  longer hang.
- 3D view: an effect or animation never shows the picture of the one before it.
- Damaged Elden Ring effects can't keep the 3D view busy forever.
- 3D maps: a damaged map file is reported, where it could fill the memory.
- Windows: when setup takes an update back, one file it can't restore no longer
  keeps the shortcuts and the list of installed apps from it.

## 0.5.12 — 2026-12-24

### Fixed
- When a controller disconnects while you hold a button on it, hotkeys on other
  controllers keep working.
- Exporting notes names the images it had to leave out, and importing the same
  notes again adds no second copy of one you changed.
- Bright textures of Dark Souls Remastered and Dark Souls III that hold more
  than white show all their colours. Some blocks were black.
- Damaged Elden Ring files, scripts, effects and animations are reported, where
  some still closed the app or took up its memory.
- Loading a save keeps the game's current one also when bawa just changed which
  file the game uses, and a load that fails no longer takes away what you could
  undo.
- A controller button that is bound on its own, together with another one and as
  a double tap works for all three. The double tap never did.
- The in-game overlay keeps showing the last picture when the next one is cut
  off halfway.
- An older overlay that can't leave a running game is named, and no second one
  is loaded beside it.
- Notes with a damaged id or time are refused on import. One of them kept all
  your notes from being saved.
- The 3D map says when the graphics card stopped answering, and recovers. It
  waited forever.
- Updating from a file or an address of your own only takes a veyveytool, no
  other program.
- An update from source can no longer undo another update that finished while it
  was still building.
- Windows: when setup can't finish an update, the shortcuts and the list of
  installed apps go back to the old version too.
- Linux: uninstalling keeps an icon that was there before setup, also when it is
  the same one.

## 0.5.11 — 2026-12-24

### Fixed
- Updates and setup no longer get in each other's way when both run at once: the
  second one says so and changes nothing.
- Updating from a file or an address of your own checks that the new veyveytool
  starts before it replaces yours.
- Updating from source keeps looking for updates where your build came from.
- Setup leaves an icon alone that was there before it, and takes everything back
  when it can't finish, the desktop shortcut on Windows too.
- Open windows, map views and the open run are kept when only the database of
  your notes and workspaces can't be read.
- Damaged game archives are reported instead of being read halfway.
- A note imported without its image never shows or shares an image of yours that
  has the same name.
- Dark Souls Remastered: two characters with the same name each get their own
  original skin color back.
- Dark Souls III and Bloodborne boss warps keep waiting when the game can't be
  read for a moment. They could put you at the wrong place.
- Damaged game files can't use up all memory or close the app.
- KDE hotkeys work from folders with spaces and other unusual characters.
- Setup's **Try again** opens veyveytool again when that failed, instead of
  installing it again, and setup says when it couldn't look for settings to
  import.

## 0.5.10 — 2026-12-24

### Fixed
- Windows: veyveytool's windows have its icon, and its file shows a name and
  version in Explorer.
- Windows setup: **Open veyveytool** brings it to the front. It opened behind
  other windows.

## 0.5.9 — 2026-12-24

### Changed
- The window fills a little sooner at the start (10 to 25 ms): names of
  characters and maps come straight from the app, not from its database.
- Dark Souls Remastered skin colors are now worked out from the game's own face
  data, and the random ones cover the whole color wheel. Characters colored with
  an older version keep their saved original.
- **Attach** in the header attaches right away when the game runs once. It asked
  you to pick the only entry of a list.

### Fixed
- Window positions are remembered again. When no run was open in Saves, the next
  start said it couldn't read them.
- Elden Ring and Dark Souls II: No Damage, No Death, the rune arc, hitboxes and
  the stutter fix say when the game refused them. They looked turned on.
- Bosses: pinning an enemy or resetting a symbol name says when it couldn't be
  stored.
- Windows: a damaged file of window positions is set aside and started fresh.
  Positions weren't remembered until it was deleted by hand.
- Two updates at once, or an update while setup runs, take turns.
- Closing veyveytool during a Dark Souls Remastered warp doesn't wait for the
  loading screen.
- Lists under a narrow control are wide enough to read, and Dark Souls II's
  Reallocate Points menu is in its list only once.
- Elden Ring: warping to a boss no longer crashes the game.
- Dark Souls II: veyveytool keeps working while a shop or another menu it opened
  is up. The game is also told again that a menu is open.
- Dark Souls II: an enemy whose AI was turned off twice stays on once it's
  turned back on.
- Dark Souls II: when lowering a stat fails, the game's level-up code is put
  back.

## 0.5.8 — 2026-12-24

### Added
- Ctrl with + and - makes everything larger or smaller, Ctrl+0 puts it back.
  Also in Settings → General → Size.

### Changed
- Drag pins, workspaces and groups in the sidebar like panes: what you drag
  follows the pointer, the others make room, and Esc puts it back. Pinning,
  folding and moving no longer wait for the disk.
- The 2D map of Elden Ring has the shape of the game: areas, dungeons and graces
  are where the game puts them. The overworld was drawn as if all of it lay in
  one spot, and graces were on a grid.

### Fixed
- veyveytool opens in about a quarter of a second on Linux, also right after a
  restart. With thousands of fonts installed that took almost five seconds: each
  was opened twice before anything showed.
- When the tabs of a game don't all fit, "More" lists them. It was missing in
  windows of medium width.
- Ctrl+K: the highlighted result has room around its text.
- 2D maps: every place is inside its area and none covers another.
- Consecrated Snowfield, Scadu Altus and the Subterranean Shunning-Grounds are
  no longer listed twice on Elden Ring's map.

## 0.5.7 — 2026-12-24

### Added
- `veyveytool licenses` prints the licences of the software and data inside.

### Fixed
- Boss warps in Dark Souls II, Dark Souls III, Elden Ring and Bloodborne give up
  with a message when the game closes or never loads. veyveytool stopped
  responding, and what it had changed in the game stayed changed.
- Closing veyveytool during a warp doesn't wait for the loading screen.
- Searching the places of a map is about three times as fast.
- Window positions are only reset when their file is damaged, and what couldn't
  be read isn't overwritten.
- The 3D map says when its picture can't be drawn or its renderer stops. It
  could keep waiting.
- A new app icon also reaches launchers when `XDG_DATA_HOME` is set, and says
  why when it can't.

## 0.5.6 — 2026-12-24

### Added
- Setup offers to replace a veyveytool that came from somewhere else. It only
  said to move it away.

### Changed
- Setup: the list of what to bring over shows a scrollbar while it moves and
  fades where there is more.

### Fixed
- Setup keeps the previous version until the new one is installed, and puts it
  back when something fails on the way.
- Updating a single-file `veyveytool-0.5.x-…` keeps its backup under its full
  name.
- Building an update from your own source folder leaves its branch, changes and
  `origin` as they are, and works with changes you haven't committed.
- Update settings that can't be read are kept in `update.toml.invalid` and
  reported. They were replaced with the defaults.
- Undoing the load of a save only puts back the file that load replaced. After
  choosing another save file for a game it could overwrite that one.
- When putting back a save fails, the good copy is kept and its place is shown.
- The update report never shows logins or tokens from an address.
- Updates aren't installed on their own from a plain `http://` address, and a
  download that isn't a program for this system is refused.
- Images that an imported note doesn't bring along no longer point to files on
  your computer, which sharing the note would have included.
- The notes of an update include every release since yours, however many.

## 0.5.5 — 2026-12-24

### Added
- Setup looks for saves in other save organizers after installing, lists what it
  found and brings over what you tick.
- Every release starts with a list of downloads, and the README has lines to copy
  that install veyveytool on Windows, Linux and Arch Linux.
- `veyveytool import` lists and imports the saves of other organizers from a
  terminal.

### Changed
- Setup moves more smoothly: pages fade into each other, the button turns into
  the progress bar and back, and the mascot hops when you click it. On desktops
  that tile windows it stays in the middle.

## 0.5.4 — 2026-12-24

### Added
- Home shows your version and whether there's a newer one, with a button to
  update, plus how many hotkeys are set and how many errors came up.
- An installer for Windows and Linux: it downloads the newest version, installs
  it for your user and offers to open it. Run it again to repair or remove veyveytool;
  your settings and saves stay.
- Arch Linux: every release comes with a `PKGBUILD`.

### Changed
- `veyveytool agent warp` answers `"loaded": null` when it saw no loading screen
  and can't tell whether the warp is done.

### Fixed
- Map: every boss and grace of Elden Ring is marked by itself while you play.
  Only the first 256 were.
- Map: the 3D maps of Elden Ring take about half the GPU memory, so they also
  open next to the running game on a 6 GB card. When memory still runs out, the
  map says so and offers to try again instead of staying empty.
- `veyveytool open --enemy` opens Bosses & AI on that enemy. It opened another
  tab.
- Saves: after cancelling a file dialog, the Games window comes back right away
  and no longer after some later window.
- Settings → Updates: **Browse** for a binary lets you pick a file. It opened a
  dialog that only took folders.
- Windows: global hotkeys work with every kind of key, including the numpad,
  `Pause`, `ScrollLock`, shifted digits, `Alt` and `Win`. Settings records them
  as you press them, and neither the Start menu nor menu bars open any more.
- Windows: hotkeys no longer get stuck after a key was released while Windows
  showed a dialog or the lock screen.
- Windows: Dark Souls Remastered's own shortcuts and the save hotkeys work while
  the game is in front.
- Windows: output of `veyveytool` commands can be sent to a file or another
  program again.

## 0.5.3 — 2026-12-24

### Added
- Settings → Updates can update from releases: it downloads the newest
  published version, checks it and replaces the binary, without building
  anything. Downloaded binaries do this by default; choose **Releases** to use
  it with your own build too.

### Changed
- Map: new 2D maps for all five games, made from the games' own files, with
  every boss, bonfire, grace and lamp you can travel to. They replace DS Map's
  drawings, which nobody may redistribute, so NPCs, items and shortcuts are no
  longer on them. Bloodborne's areas have a plain shape for now.

### Fixed
- Dark Souls II: the AI of the Guardian Dragon loads in development builds too.
- Setting the app icon to the image that's already used no longer deletes it.
- Bosses & AI: decompiled scripts no longer show statements after a `return`.
- Bosses & AI: the fight tree covers every direction around a boss. It could
  leave out the last one when the odds change little by little.
- Bosses & AI: after reloading the game's files, names and effects no longer
  come from the previous ones, and scripts without functions don't crash the view.

## 0.5.2 — 2026-12-23

### Fixed
- 3D map: place pins sit exactly on their place, also when selected.
- 3D map: jumping to a place or the player in another map resets the height
  cuts, which could hide the whole new map.
- Bloodborne shows up as a game only once it has loaded in the emulator, so
  attaching early no longer fails.

## 0.5.1 — 2026-12-23

### Fixed
- 3D map: GPU and render errors now appear in the viewport with a **Retry** button instead of failing silently.
- Dark Souls Remastered: turning off random skin colors keeps the color on
  screen. **Original** also stops random changes if the saved color is missing.

## 0.5.0 — 2026-12-23

### Added
- **Saves** tab: a save organizer that shares its library with
  [bawa](https://github.com/sarowish/bawa). Import, load, sort into profiles and
  folders, search, and lock the game's save file, with bawa's keys and your own
  bindings from its config.
- Saves: importing while you're attached to a game fills in what the save is
  about, as far as the game tells: place, area, the boss you're at, killed
  bosses, level and, in Dark Souls Remastered, the weapon. Change any of it or add details of your own.
- Saves: tags, notes, and links to map places, items, workspaces, loadouts and
  grace presets. A place on the map lists the saves linked to it. bawa keeps all
  of it when you move or rename a save.
- Saves: a filter for all of that, like `boss:sif -#wip level:<40`, and bawa's
  fuzzy finder for saves, profiles and games.
- Saves: runs. Pair saves with the splits of a hitless route and step through
  them in order. Splits come from LiveSplit, HitCounterManager, a text file, or
  you type them.
- Saves: bring your saves over from the SoulsSpeedruns (SpeedSouls) Save
  Organizer and Sekiro Save Organizer with one click. They're found by
  themselves, also in Wine and Proton, and moved folders can be pointed out. Any
  other folder of saves works too. The originals stay untouched.
- Settings → **Saves** and **Saves keys** change bawa's own settings and keys, so
  both apps behave the same.
- Saves: drag saves, folders and run splits to reorder or move them, navigate
  with vim-style counts like `5j` and `12G`, search long run lists with `O`,
  and add a **Saves** pane to any custom workspace.
- Hotkeys and controller buttons for loading the active, next, previous,
  random, or split save, importing, and switching read-only — with a brief
  on-screen notice over fullscreen games — and `veyveytool saves` for the
  terminal.
- Dark Souls Remastered: **Skin color** in Utility. Pick any body color, or get
  a new random one with every loading screen, from the hues or the colors you
  choose. **Reload area** shows a new color right where you stand, and
  **Original** gives the character its own color back.

### Changed
- **Settings** has a page for each subject, with a list of them on the side.
- Decluttered the desktop UI: merged the Home game and connection cards,
  removed the redundant Home practice grid, hid the bottom status bar when
  idle, collapsed empty Saves metadata sections into a single **Add** menu,
  sized search pickers to their results, and removed dead or duplicate controls
  across Practice, Bosses, Utility and Settings.

### Fixed
- Long lists of keys at the bottom of the search window no longer break in the
  middle of words, and messages with several lines stay in the status bar.

## 0.4.11 — 2026-12-17

### Added
- Elden Ring: **Flasks** in Utility. **Upgrade** spends a Sacred Tear and
  **Add charge** spends Golden Seeds, each after the game's own
  confirmation, like at a Site of Grace; **Allot** opens the game's menu to
  split charges between Crimson and Cerulean.

## 0.4.10 — 2026-12-17

### Added
- Camera: **Noclip** makes your character follow the free camera through
  walls, safe from death, until you switch it off (Dark Souls Remastered,
  Dark Souls III and Elden Ring, including on Torrent). **Player to camera**
  in Elden Ring now brings Torrent along when you're mounted.

## 0.4.9 — 2026-12-17

### Added
- Camera: **Player to camera** moves your character to where the camera is,
  and **Player back** returns it to where it stood (live-tested on Dark Souls
  Remastered; Dark Souls III and Elden Ring support was added without live
  testing).

## 0.4.8 — 2026-12-17

### Added
- Elden Ring: **loadouts** and **grace presets**. A new Presets pane under
  Items saves a named set of items (with upgrade, Ash of War and affinity) and
  spawns them all at once; the one under Travel saves a set of graces and
  unlocks them together. Import and export use TarnishedTool's files, so
  existing loadouts and grace presets carry over.

## 0.4.7 — 2026-12-17

### Added
- Elden Ring: an **Active effects** pane on the Player tab lists your current
  special effects with the time each has left, and removes one with a click.

## 0.4.6 — 2026-12-17

### Changed
- Camera: Hide player is now two switches. **Stealth** stops enemies seeing or
  hearing you in every game, and **Hide model** fades your character out of
  the shot (Dark Souls Remastered, Dark Souls II and Dark Souls III 1.13+).

### Fixed
- Linux: a game that was slow to respond while veyveytool ran one of its
  functions (for example Dark Souls Remastered on a hidden workspace) could
  stay frozen afterwards. veyveytool now waits for it and lets it go, and
  frees a game it left frozen the next time it runs a function.

## 0.4.5 — 2026-12-17

### Fixed
- Dark Souls Remastered on Windows: bonfire and boss warps, and everything
  else that runs a game function, failed with "Invalid DSR practice template"
  in 0.4.3 and 0.4.4. They work again.

## 0.4.4 — 2026-12-17

### Changed
- Dark Souls Remastered: the camera's time of day grades the picture with the
  game's own color filter (moonlit night, warm dusk) instead of a hazy tint,
  and gives the area's look back when you turn it off.
- Camera: Pause is now called Freeze, and Freeze, Hide HUD and Hide player
  light up while they're on. In Dark Souls Remastered the free camera keeps
  flying while the world is frozen.
- README: says plainly that Elden Ring's Hide player is stealth only; the
  model stays visible there.

### Fixed
- Dark Souls Remastered: warps to a saved spot wait for the game instead of
  giving up after 20 seconds and leaving you at the bonfire, and warping
  without a loaded character says so.
- Free camera: looking straight down stops at the floor instead of flipping
  the picture upside down and reversing the controls, and turning slows down
  as you zoom in so a narrow field of view stays steerable.
- Dark Souls Remastered: on the title screen, warps and practice actions say
  "Load a character first" instead of asking you to wait for loading, and the
  connection status reads "No character".

## 0.4.3 — 2026-12-17

### Added
- Click a status error to copy diagnostics. Search for `err` in the Event log
  to find the last 200 errors from this session, even with flag logging off.

### Changed
- The update button changes from Check for updates to Update and then
  Restart to update. You can type paths with slashes in both source fields.
- Reading player and target values takes less time. In Dark Souls III on
  Linux, a typical poll now reads the game once instead of 17 times.
- Use `veyveytool agent bench ds3 2000` to time control and target reads.

### Fixed
- Attach options carry over from earlier builds. Saving a setting in one
  workspace keeps changes made in another.
- Dark Souls III warps and Elden Ring event logging no longer share memory
  with other practice actions.
- Reconnecting to a game clears stale camera and character addresses.
- Elden Ring can find enabled controls again after reconnecting, including
  No Rune Arc Loss and Guaranteed Drop.
- On Linux, a game that stops responding during a warp no longer leaves the
  practice controls waiting indefinitely.

## 0.4.2 — 2026-12-17

### Changed
- Controls your game version doesn't support answer right away instead of
  searching game memory again on every use.
- The free camera makes half as many memory calls per frame.
- The window redraws less often while a game is attached.

### Fixed
- Signature lookups pick the match closest to where the game keeps that
  code, so patches land on the right instruction when a pattern appears
  twice.
- Elden Ring: the new hooks refuse to overwrite code another mod changed,
  and turning one off leaves other mods' code alone.
- Elden Ring: turning off low or high hit collision no longer brings back a
  map you hid with Hide Map.
- Elden Ring: locking the Lion's phase while that fight isn't loaded changes
  nothing, and unlocking one Lion no longer unlocks the other.
- Camera: the Hide player tooltip in Dark Souls III 1.12 and older says it
  makes enemies ignore you, and patches veyveytool can't identify use that
  mode too.
- Elden Ring target panel: resistances and defenses no longer mix two
  enemies when you switch targets.
- Dark Souls III act names you saved while locked on now show in Bosses &
  AI.
- Command names spell AI, DLC, FP, FPS, HP, HUD and RFBS in capitals:
  Disable AI, FPS Cap, DLC Clear.

## 0.4.1 — 2026-12-17

### Fixed
- Camera "Hide player" in Dark Souls III 1.12 and older no longer writes to
  an unverified address; it makes enemies ignore you there, and hides the
  model on 1.13 and newer.

## 0.4.0 — 2026-12-17

### Added
- Every Camera control now works in Dark Souls Remastered, Dark Souls II and
  Dark Souls III: hide HUD, pause and frame step, game speed, hide player and
  in-game path markers. Hide player hides your model.
- **Simulated lighting** in the Dark Souls games: the time-of-day slider tints
  the screen through the overlay, since those games have no sun to move. Your
  game clock is left alone.
- Elden Ring practice controls from TarnishedTool: no hit, no gravity (also on
  Torrent), set FP and stamina, heal, RFBS, apply or remove a special effect;
  enemy speed, no attack, no move, targeting view and play animation; and
  all-enemy no death, no damage, no hit, no attack, no move and disable AI.
- More Elden Ring controls from TarnishedTool: no rune gain, no rune arc
  loss, guaranteed item drops, full shop lineup, draw player sound, low and
  high hit collision, ragdolls and poise bars, hide
  characters or the map, force save, and two save/restore position slots
  (restoring in another area warps there).
- Elden Ring debug views: collision draw mode, navigation route, targeting
  view for every enemy, map tile and debug minimap draws, tiles on the map
  screen, event draws, and a switch that stops event scripts. The targeting
  view can be limited to nearby enemies with an adjustable distance, and map
  fragment popups can be skipped.
- Elden Ring target controls: no heal (the target's health can't go up),
  disable AI except the target, and kill every other enemy.
- Elden Ring boss practice: Rykard without his mega attack, and the Divine
  Beast Dancing Lion (both fights) with a phase lock and buttons to force
  each phase.
- Elden Ring's Target view has a Resistances pane: the enemy's poison,
  scarlet rot, bleed, frost and sleep buildup (or immunity), the damage it
  takes from each hit type, and its active special effects.
- Camera bindings have a **WASD** layout for compact keyboards: F6 turns the
  camera on, WASD flies, Q/E go down and up, R/F zoom, Z/C tilt, H hides the
  HUD and L locks. It needs no numpad, Insert, Home or page keys. Switch
  between Numpad and WASD at the top of the bindings list.

### Changed
- Practice commands and the in-game overlay now run without a separate UDP helper. Bloodborne support remains incomplete.
- Attaching to a game finds its code about ten times faster.
- Ending a camera shot gives back the HUD and game speed you had before,
  including Dark Souls II's automatic HUD mode.

### Fixed
- One practice command failing badly no longer breaks every other command
  until veyveytool restarts.
- The in-game overlay loads even when the camera starts on a title or
  loading screen, and draws once the game camera exists.
- Raising a stat by one when its value could not be read no longer sets it
  to 1.
- After turning the free camera off, its in-game key turns it back on again.
- Hiding the player in a camera shot gives back exactly the Hidden and Silent
  toggles you had, instead of switching both off.
- If veyveytool closed in the middle of a shot, the next start unpauses the
  game and gives its camera back.
- The camera keys for game speed and time of day now reach the game: they are
  Alt+PageUp/PageDown/End and Alt+Left/Right, and holding Shift changes the
  time slowly.
- Elden Ring's forced act sequence now plays sequences shorter than ten acts
  instead of padding them with act 0, and no longer starts half-written.
- An Elden Ring talk command with no arguments no longer reads stale ones.
- A character ID that isn't loaded gives an error instead of a null pointer.
- A code signature near the end of a game's executable could resolve past
  the end of the file.

## 0.3.2 — 2026-12-16

### Added
- The Camera tab now works in Dark Souls Remastered, Dark Souls II: Scholar
  of the First Sin and Dark Souls III: free camera, FoV, saved shots and
  keyframe paths, plus hide HUD, game speed and hide player where the game
  supports them.
- Camera keyframes have animation curves: each value (motion, FoV, time of
  day, game speed) can be Linear, Smooth, Ease in, Ease out, Hold or a
  custom Bézier curve with handles. Curves travel with shared paths.
- The Camera tab has a **Timeline**: play, stop and loop, one track per
  animated value, drag keys to retime them, and a graph editor where you
  drag keys and Bézier handles directly.
- The 3D map shows the active camera path, its keys, what the selected key
  frames and where the free camera is. Drag keys to move them (Shift for
  height) and view the scene from a key or the camera.

### Changed
- The Camera tab is reorganised: one **Time of day** slider with presets
  (Dawn to Night), game speed presets, a path picker with compact share
  buttons, and an inspector for the selected key (FoV, time of day, speed).

### Fixed
- A time-of-day override now stays when you turn the camera off and on,
  until you switch back to the game's clock.
- The free camera no longer creeps or turns by itself: resting controller
  sticks and triggers are ignored, smoothed movement comes to a full stop,
  and without raw mouse input only a right-button drag turns the camera.

## 0.3.1 — 2026-12-16

### Added
- Camera keyframes record the active game speed override and smoothly
  interpolate it during playback.
- Share Elden Ring camera paths as `.json` files or compact share codes
  (`vvcam1:…`) from the **Keyframe paths** pane, keeping keyframes, path
  settings, time of day and game speed.

## 0.3.0 — 2026-12-16

### Added
- Elden Ring’s **Camera** tab lets you frame shots with a controller, adjust
  lighting, save camera spots and play back keyframed paths in the world or
  relative to your character.
- veyveytool can now draw inside the game (lines, shapes, markers and text
  in the world and on screen) through a small overlay it loads into the
  game. `veyveytool agent overlay <game> test` shows a test pattern.
- The Elden Ring camera shows your keyframes, what each one frames and the
  path between them right in the game, and takes its keyboard and mouse
  controls from the game window.

## 0.2.34 — 2026-12-16

### Added
- Turn on **Auto-update and restart** in Settings → Updates to install updates
  in the background using your selected Source or Binary mode. The app checks
  when you turn it on, at startup, and hourly, then saves before restarting.

## 0.2.33 — 2026-12-16

### Fixed
- Source updates now build in a separate folder when you run veyveytool
  from the configured repo’s `target/release` folder. This prevents Windows
  from blocking the update with “Access is denied” and keeps the installed
  version in place if the build fails.

## 0.2.32 — 2026-12-16

### Fixed
- Windows hotkeys track both sides of each modifier as you press and release
  them. Recording a shortcut no longer runs an existing binding.

## 0.2.31 — 2026-12-16

### Changed
- **Fuzzy picker for adding workspace panes**: clicking **Add pane** in a custom
  workspace now opens a ranked fuzzy picker directly (matching pane names,
  sections, and game aliases like `er`, `ds1`, `ds2`, `ds3` with live match
  counts) instead of navigating nested submenus.
- **3D map sticky Shift+Middle pan**: holding `Shift+Middle` on the 3D map
  locks into pan for the entire hold (even outside the viewport) and smoothly
  glides faster when held near or past a viewport edge to cross large maps
  quickly; 2D maps also support middle-button panning.

### Fixed
- **Workspace panning no longer moves 3D viewports**: middle-mouse panning in a
  custom canvas workspace now captures cleanly and never orbits or pans a 3D map
  or 3D model pane underneath, and scrolling inside a 3D map pane no longer
  drifts the workspace canvas.
- **Windows updater "Access is denied (os error 5)" during binary swap**:
  flushing the staged `.new` binary before renaming now opens the handle with
  write access instead of read-only (Windows' `FlushFileBuffers` always rejects
  read-only handles with `ERROR_ACCESS_DENIED`), fixing both real updates and
  `Test update` on Windows.

## 0.2.30 — 2026-12-16

### Added
- **Configurable update repo path & binary mode**: Settings → Updates (and
  `veyveytool update config`) now let you switch between **Source** and
  **Binary** update modes. In Source mode, setting a **Repo folder** keeps its
  `target/` directory across updates so Cargo compiles incrementally instead of
  rebuilding from scratch. In Binary mode, point at a local binary, a folder
  containing `veyveytool`, or an HTTP(S) URL to swap in prebuilt updates.
- **3D map controls overlay**: click the `?` button in the 3D viewport (or
  press `?`, `F1`, or `H`) to open a quick reference for camera, height
  slicing, map picker, and trigger color legend.
- **Color-coded, edge-hoverable 3D triggers**: MSB trigger volumes are now
  color-coded by kind (Boss, Hazard/Kill, Transition/Gate, Spawn, Invasion,
  Enemy/Patrol, Environment, Trigger), can be hovered and clicked directly along
  their wireframe edges (highlighting the volume and showing a live hover
  callout), toggled with `T`, and inspected with full details (category, MSB
  subtype, shape & dimensions, entity ID, raw MSB name, rotation, and copyable
  coordinates).
- **Fuzzy 3D map picker**: clicking the map selector in 3D mode (or pressing
  `M` / `Ctrl+P`) opens a searchable picker that fuzzy-matches map names and
  map IDs with arrow-key and Enter selection.
- **3D map ceiling & floor slicing**: slice maps from the top or bottom even
  without a game attached — press `C` to cut ceilings, `B` (or `Shift+C`) to cut
  lower floors from the bottom up, `[`/`]` (or `PageDown`/`PageUp`) to move the
  ceiling cut, `Shift+[`/`Shift+]` (`{`/`}`) to move the floor cut (hold `Ctrl`
  for 0.5 m steps or `Alt` for 12 m steps), `Alt+scroll` (`Alt+Shift+scroll` for
  floor), and `\` to reset, with live `−`/`+`/`Reset` controls shown while active.

### Fixed
- **Dark Souls II transparency & alpha cutouts**: fixed DXT1/BC1 1-bit
  punch-through alpha decoding so trees, leaves, vines, grass, hair, and cloth
  edges render transparently instead of solid black squares, used alpha-weighted
  mipmaps to stop dark halos at distance, and hid DS2's invisible shadow-caster
  proxy and additive light-shaft meshes.

## 0.2.29 — 2026-12-16

### Added
- **Update self-test & failure diagnostics**: Settings → Updates now has a
  **Test update** button (also `veyveytool update test`) that creates and cleans
  up temporary test folders (including read-only files and binary-swap probes)
  to verify permissions, git, cargo, and remote access without installing. When
  a check, test, or update fails, **Copy diagnostics** copies a shareable
  troubleshooting report with credentials stripped.
- **Dark Souls II 3D map**: DS2 maps now load level geometry, objects, and
  textures in the 3D map view, with distant skybox shells filtered out so the
  camera frames the playable area cleanly.
- **3D map navigation controls**: Blender-style zoom speed setting (Slow,
  Normal, Fast, Very fast), zoom-to-mouse-position toggle, invert-zoom toggle,
  Ctrl/Shift wheel panning, double-click to orbit around the clicked surface,
  and Frame All (`Home`) / Frame Selected (`F`) viewport buttons.

### Changed
- **Faster app startup**: user data and session storage now open in parallel
  while the window initializes, and readable-name table seeding runs in the
  background so the app opens straight onto the workspace without a blank wait.
- **Faster Lua AI decompilation**: Lua 5.0 bytecode decoding, control-flow
  scanning, and attack extraction now use AVX-512 SIMD on CPUs that support it
  (with AVX2 fallback) alongside a more compact instruction representation.
- **Instant Raw Lua view**: opening and scrolling large boss AI scripts in
  Bosses & AI → Code → Raw Lua is now instant and smooth instead of stalling on
  large scripts, highlighting and resolving symbols lazily for visible lines.
- **3D map performance & framing**: zooming out now scales the far plane so
  entire dungeons and overworld areas stay visible, Simplified mode actually
  picks the lowest LOD mesh instead of full detail, sub-pixel distant clutter
  is skipped, and dragging renders smoothly at 60 FPS even in Full-Res mode.

### Fixed
- **Windows updates into unwritable folders**: updates now prefer Local AppData
  instead of Roaming AppData, probe directory write permissions up front (with
  automatic fallback if an existing update clone or temp folder is not
  writable), clear read-only `.git` packfile attributes before recloning, avoid
  git "dubious ownership" errors, and check install-folder write permissions
  before compiling.
- **Elden Ring 3D map textures**: map pieces and assets now load their
  textures from `/asset/aet/` with mipmaps so Textured mode works properly
  without distant shimmering.
- **3D map pin clicks**: clicking an enemy, place, trigger, or note pin no
  longer locks the camera into an orbit drag, and clicking empty space clears
  the selection.

## 0.2.28 — 2026-12-15

### Changed
- Readable names instead of IDs in all four games: rank-and-file enemies in
  Bosses & AI and on the 3D map ("Hollow", "Undead Soldier", "Black Knight
  (Greatsword)" instead of c2500), the 3D map picker ("Undead Burg / Undead
  Parish" instead of m10_01_00_00) and the position line in Player. Search
  finds enemies by these names too. The names come from Smithbox's
  community tables and are kept in the app's database.

## 0.2.27 — 2026-12-15

### Added
- **3D map**: the Map tab has a 2D / 3D switch. The 3D view shows the real
  level geometry with the same places, items, bonfires, bosses and notes as
  the 2D map, plus enemy spawns and event triggers. Hover anything to see
  what it is, turn on Labels to float names above every pin, and warp to a
  point straight from the 3D view.
- The 3D map works like the boss 3D view: a settings gear for layers (map
  pieces, objects, enemies, triggers, grid, markers, labels, gizmo), shading
  spheres for Wireframe, MatCap, Depth and Textured, an XYZ gizmo, and the
  Blender numpad keys (1/3/7, 5, period).
- While attached, the 3D map opens on the map you're standing in. Press P
  (or numpad 0) to look down at your character from above.
- Cut ceilings (C, or the settings gear) hides roofs and upper floors above
  the view so you can see inside buildings, tunnels and archways.
- Pin bosses and enemies in Bosses & AI. Pinned ones stay at the top of the
  list across restarts.

### Changed
- Unpacked game files are cached compressed with a size cap, so the cache
  takes far less disk space and old entries are cleared out on their own.
- Archive decryption uses AVX-512 on CPUs that have it.

## 0.2.26 — 2026-12-15

### Changed
- Opening **Bosses & AI** is much faster across Dark Souls Remastered, Dark
  Souls II, Dark Souls III, and Elden Ring: archive indexes are decrypted in
  parallel and cached locally so repeat launches open near-instantly, and
  switching bosses in Elden Ring reuses the shared common-effects pack instead
  of unpacking it again each time.
- Loading boss models, textures, animations, hitboxes, effects, and AI scripts
  is significantly snappier with far less memory churn during 3D playback and
  model switching.

## 0.2.25 — 2026-12-11

### Added
- Elden Ring's real visual effects in the 3D view and Copy GIF: the sparks,
  light shafts, flashes and glows a boss's attacks and projectiles show in
  the game, read from the game's own effect files and attached to the weapon,
  body and bullets. Radagon's hammer bursts, holy bolts and delayed golden
  explosions look like they do in the fight. Turn them off with Effects in
  the 3D view's settings menu; the old toggle for effect models is now
  "Effect meshes".

### Changed
- Particles and explosion glows are drawn on the GPU, so the 3D view stays at
  60 FPS fullscreen during big attacks.

## 0.2.24 — 2026-12-11

### Changed
- The 3D view plays at 60 FPS instead of 25–30: the window was held to
  30 FPS while unfocused (with the game focused) or in power-saving mode, and
  the boss panes re-read AI scripts on every frame.

## 0.2.23 — 2026-12-11

### Changed
- Projectiles and explosions in the 3D view and Copy GIF follow the game's
  bullet data: they fly from where they are fired, fan out, run along the
  ground, explode where they land and leave delayed blasts behind, as big
  and for as long as in the game. They are drawn as glowing spheres in the
  color of their damage (holy gold, fire orange, magic blue, lightning
  yellow) with their footprint on the ground. Radagon's delayed holy blasts
  and shockwave rings now show up.

### Fixed
- Searching "Radagon" opened Radagon (Crucified) and "c2190" a generic
  enemy AI instead of the boss fight. Bosses that share a model with other enemies now open their
  own fight first, and searching an AI script number (219000) finds it.

## 0.2.22 — 2026-12-11

### Fixed
- Settings → Updates with a long changelog: the box only scrolled through the
  first versions before the page took over. The changelog now sits in the
  page, newest five versions first, with "Show N older versions" for the
  rest.

## 0.2.21 — 2026-12-11

### Added
- Distance and angle guides in the 3D view: rings are labeled in meters,
  spokes every 45° are labeled clockwise from the boss's front (0° in front,
  90° right, 180° behind), and the playing act's ranges show their distances
  and edge angles ("2–4 m", "300°"). "Distance labels" and "Angle guides" in
  the 3D view menu turn them off; Copy GIF includes them.

## 0.2.20 — 2026-12-10

### Changed
- Act ranges on the ground are drawn on the GPU and no longer slow the 3D
  view down (a 1080p view with large ranges went from about 47 ms to 9 ms
  per frame; without a GPU, from 48 ms to 20 ms).
- Attack thumbnails and Copy GIF render on the GPU too when one is
  available.
- Copy GIF shows the exported act's ranges on the ground, not whatever the
  3D view was showing.
- `veyveytool inspect <game> <enemy> --gif 3003,3005` renders the same GIF
  from the command line.

### Fixed
- Overlapping act ranges flickered with stripes, and a range reaching behind
  the camera left a dark wedge on the ground without a GPU.

## 0.2.19 — 2026-12-10

### Changed
- At this position shows each act's thumbnail again at the start of its line
  (hover to loop the attack).

## 0.2.18 — 2026-12-10

### Changed
- Bosses & AI → At this position is one compact line per act: "Act 02 30% →
  closes to 3 m (runs past 5 m) → a3005", with ▶ and a GIF button, instead
  of large cards with thumbnails, bars and a "What it picks" heading.
- The Practice button there and in the Behavior tree is now "Repeat in game", and its tooltip says
  what it does: the boss you target does that act over and over.

## 0.2.17 — 2026-12-10

### Added
- The 3D boss view draws where the playing act can be picked: the distances
  and angles from the boss's behavior tree are tinted on the ground with an
  outline. Turn it off with "Act ranges" in the 3D view menu.

### Fixed
- Elden Ring projectiles and explosions now show their hitboxes. Their data
  was never loaded, so spells, thrown weapons and blasts had no AoE sphere;
  follow-up explosions (on impact or along the path) show too.

## 0.2.16 — 2026-12-10

### Changed
- Updating from source shows its progress under the changelog: downloading
  the new version, fetching dependencies, building (with a bar and "N / M
  crates") and installing. The sidebar's Updating… tooltip says which step is
  running.
- Updates compile in a temporary folder that is deleted afterwards, success
  or not, so an update leaves only the new binary behind (and removes the
  build folder earlier versions kept).

- Updating is sturdier, especially on Windows: a broken or partial mise
  setup falls back to the system cargo; a missing Rust, linker (Visual Studio
  Build Tools) or full disk is explained before or when the build fails; a
  damaged update download is fetched again; locked files (antivirus, a closing
  window) are retried; and an old backup still in use no longer blocks the
  install.

### Fixed
- A long changelog in Settings → Updates no longer runs over the commit list;
  it scrolls in its own box.
- Dark Souls Remastered: polling a target without battle AI (some NPCs, an
  enemy while it dies) no longer shows "Target acts: … failed to read u64 at
  0xC0 (os error 299)"; such a target just has no acts, and other act errors
  are shown once instead of on every poll.

## 0.2.15 — 2026-12-10

### Changed
- Dark Souls Remastered target practice locks on faster: the virtual keyboard
  is created once instead of for every press, and with "Practice locks on
  with a virtual gamepad" the gamepad is set up in the background as soon as
  the option is on, so the first lock-on no longer waits about 4 seconds.
- Focusing the game picks the copy veyveytool is attached to when two are
  running.

### Fixed
- A key or gamepad button pressed by veyveytool is always released, even if
  something fails while it is held. On Windows, a key press the system
  blocks (a game running as administrator) is reported instead of ignored.

## 0.2.14 — 2026-12-10

### Fixed
- Windows: checking for and installing updates no longer flashes command
  prompt windows (git, mise and cargo now run without a console window).

## 0.2.13 — 2026-12-10

### Fixed
- Applying or removing global hotkeys runs in the background (the window no
  longer freezes while desktop settings are written), the buttons wait for it
  to finish, and a failed apply no longer reports the hotkeys as on.

## 0.2.12 — 2026-12-10

### Fixed
- A pasted layout share code that lists one pane twice is refused instead of
  silently dropping another pane when applied; layouts with broken split
  sizes or absurd nesting are refused too.
- Share codes that unpack to more than 1 MB now say so instead of claiming
  to be from an incompatible version, and oversized pastes are refused
  before decoding. Workspace and act-name share codes have sane size limits.

## 0.2.11 — 2026-12-10

### Added
- Drop image files onto a strategy note to attach them, or a notes bundle
  (`.json`) to import it.

### Changed
- Note images are copied into `notes-media/` in the data folder when you add
  them (by path, paste or drop), so a note keeps its pictures when the
  original file moves; the same picture is stored once. Images from earlier
  versions are still found in the config folder. Exports go to `exports/` in
  the data folder.
- A note image whose file is gone shows "Missing image" instead of nothing.

### Fixed
- Two pasted images could overwrite each other's file.

## 0.2.10 — 2026-12-10

### Changed
- Map notes, marks and goals follow their place when a map update renames
  it, and notes whose place disappeared are no longer hidden: the Location
  panel lists them under "Not on the map", where you can remove them.

## 0.2.9 — 2026-12-10

### Changed
- **Event log history is kept**: events are saved in `data.sqlite` per game
  (the newest 50,000) and are there again after detaching, restarting the
  game or veyveytool. The list scrolls through all of them instead of
  showing only the first 60, and the search box filters the whole history.
  Export writes the whole history to `event_logs/` in the data folder.

### Fixed
- Event logging no longer stops silently after about 5,000 events.

## 0.2.8 — 2026-12-10

### Changed
- `veyveytool unpack unpack` copies files in 1 MB pieces (decrypting as it
  goes) instead of loading each whole file into memory, so unpacking stays
  around 30 MB of memory however large the files are, and Ctrl+C stops even
  in the middle of a big file. `--decompress` still reads each file whole.

## 0.2.7 — 2026-12-10

### Changed
- Popped-out pane windows and where you left each canvas workspace's view
  are remembered in `session.sqlite` (next to `data.sqlite`), saved in the
  background. `detached-panes.toml` is imported once. If that file is ever
  damaged, window positions start fresh instead of stopping the app.

## 0.2.6 — 2026-12-10

### Fixed
- `veyveytool unpack extract` uses the same safe writer as `unpack`: it
  refuses an output folder inside the game folder (without creating
  anything there), can't be led outside the output folder by a symlink, and
  never leaves half-written files.
- Ctrl+C during `veyveytool unpack unpack` stops after the files being
  written, reports how many were done and leaves no partial files.

## 0.2.5 — 2026-12-10

### Changed
- Notes have **Read / Live / Source** views, like Obsidian: Read shows the
  rendered note, Live shows the editor with the rendered note below it as you
  type, Source shows just the Markdown. The switch sits in a row above the
  note, so it no longer covers the text.
- Notes no longer show "Saving…" / "Saved" (they save automatically); "Not
  saved" still appears, with the reason, if a save fails.

## 0.2.4 — 2026-12-10

### Changed
- **Canvas workspaces are now free-form**, like a whiteboard: drag a pane's
  header to put it anywhere, resize it from its right edge, bottom edge or
  corner, and drag on empty space to select several panes and move them
  together. Alt+scroll zooms and Alt+middle-drag pans from anywhere, even over
  a pane. Keyboard: Alt+arrows jump between panes, Alt+Shift+arrows nudge the
  selection, Alt+F fits everything, Alt+= / Alt+- / Alt+0 zoom, Ctrl+A,
  Delete and Esc select all, remove and deselect. Existing canvases keep their
  column order; new panes appear in the middle of the view.

## 0.2.3 — 2026-12-10

### Added
- **Controller hotkeys**: every global hotkey can also run from a controller
  button combination. In Settings → Global hotkeys, click the gamepad field
  and press the buttons: together for a chord (R1+R2), one after another for a
  sequence (R1, R1). They work while veyveytool is open, with or without Steam
  Input, and veyveytool's own virtual gamepad never sets them off.

## 0.2.2 — 2026-12-10

### Added
- Canvas workspaces pan while you hold the middle mouse button and drag. In
  the Bosses & AI 3D view the middle button still orbits the model.

## 0.2.1 — 2026-12-10

### Changed
- Workspaces, saved layouts, the pane layout of every feature and map notes
  (instances, marks, goals) moved into `data.sqlite` too. The first start
  imports `workspaces.toml`, `layout-presets.toml`, `browser-layouts.toml`,
  `pane-layouts.toml` and `map-instances.toml` once and leaves them in place.
- Rearranging panes and typing map notes no longer writes files while you
  work: changes save in the background, and closing waits for them.
- If one of these can't be loaded, the app says so and doesn't save over it.

## 0.2.0 — 2026-12-10

### Changed
- **Your data now lives in a database**: strategy notes, AI symbol names and
  act names are stored in `data.sqlite` in the data folder
  (`~/.local/share/veyveytool` on Linux, `%APPDATA%\veyveytool` on Windows).
  The first start imports `strategy-notes.json`, `symbol-labels.json` and
  `act-names.toml` once and leaves those files where they are.
- Before a future version changes the database layout, it saves a backup in
  `backups/` next to it. An older veyveytool refuses to open a database from a
  newer one instead of damaging it, and says so.
- Notes, symbol names and act names load and save in the background; the app
  and `veyveytool notes` can be used at the same time without overwriting each
  other's new notes.
- The 3D view sets up the GPU when it first draws instead of when the app opens.

## 0.1.2 — 2026-12-10

### Fixed
- The strategy notes list previews a note's first line as plain text instead
  of raw Markdown (`## Butt slam` reads "Butt slam").

## 0.1.1 — 2026-12-10

### Added
- Versions: veyveytool is now 0.1.1 (ZeroVer); Settings → Updates, Diagnostics and `veyveytool update` show the installed and the newest version.
- **Updates button** in the sidebar, like T3 Code's: Update available →
  Updating… → Restart to update (click twice; your work is saved first), or
  Update failed with the reason. Settings → Updates shows What's new with dates.
- `veyveytool update check | install` updates from the command line.
- Settings → Updates renders the new version's changelog (Markdown, like notes)
  above the commit list, and shows a greyed-out **Download latest release** until
  releases are published.
- Updating fetches dependencies first (`cargo fetch`, through git's own
  command line for the private gubtool fork), so access problems are explained
  before a long build starts.
- Clear messages when an update check fails on a private repository (SSH key
  refused, github.com not in known_hosts, no access, offline, password prompts,
  locked ssh-agent, git missing). Release binaries report that updating them
  isn't available yet, because no releases are published.
- **3D view on the GPU** (Vulkan, Metal, DX12) with the CPU renderer as fallback;
  the FPS counter shows which one draws. 1080p frames take about half the time
  on a T1200 laptop and two thirds on an RTX 2060.
- Drag pinned features and workspaces in the sidebar to reorder them (also in
  the icon rail).

### Changed
- Clicking anywhere in a pane focuses it; panes are dragged by their grip.
- Help and Diagnostics are plain lists without cards; Diagnostics shows the
  build's commit, branch and remote.
- Scrollbars show while the pointer is over a scroll area, with a brighter
  thumb; the Settings scrollbar no longer hides under the cards.

### Fixed
- A `--locked` build failure on master (missing lockfile entry).

## 0.1.0 — 2026-12-09 and earlier

### 2026-12-09

**Added**
- **Settings → Updates**: checks the GitHub repository with your own git
  credentials (works while it's private), lists the new commits, builds the
  newest one in a separate checkout and swaps the binary, keeping
  `veyveytool.old`.
- **Notes render Markdown**: Preview / Edit in workspace notes and boss
  strategy notes, with `[[links]]` shown by name. Notes save in the background
  as you type (Saving… / Saved / Not saved), and closing waits for them.
- Resident commands travel over Unix sockets / named pipes instead of
  loopback TCP; a long command no longer blocks status checks.
- Right-click a workspace in the sidebar to rename or delete it.
- The event log shows whether it is recording.
- Warp here for map bosses whose name matches one Travel warp (DS2's Prowling
  Magus, Lud and Zallen).
- READMEs for every crate.

**Changed**
- Map labels no longer sit on pins or each other; crowded names appear when
  zooming in.
- Dark Souls II subroutine state groups read `x0`, `x1`, … instead of ten-digit ids.
- Stat values are centered in their steppers; every shortcut hint reads `Ctrl+K`.
- The 3D renderer allocates far less per frame (scratch arenas).

**Fixed**
- Malformed game files are errors instead of crashes or huge allocations
  (FLVER, PARAM, DCX, BND, BHD5, Havok skeletons with unusual bone order).
- A forwarded command whose outcome is unknown is never retried.
- `[[Margit]]` links the boss instead of Margit's Shackle; typos no longer link
  unrelated items.
- Leftover folders of uninstalled Steam games no longer show as errors.

### 2026-12-06 – 2026-12-08

- UI audit and polish: act thumbnails that animate on hover, readable behavior
  trees (HP → angle → distance → acts) with pan/zoom/fit, plain-English Function
  flow, Lua highlighting and export, symbol renaming, Copy GIF, game folders for
  every Steam copy plus manual folders, separate entries for bosses sharing a
  model (Margit and Morgott), floating 3D controls with a navigation gizmo,
  selectable texture quality, background rendering, visible feedback for actions.
- Stable Rust instead of nightly.
- DS1 boss warps stand in front of the fog gates.

### 2026-12-04

- **Bosses & AI**: decompiled AI (Lua 5.0 and Dark Souls II ezstate) as move
  trees and flowcharts, act odds by distance, angle and HP, combo follow-ups,
  attack timelines from TAE events, strategy notes, and a textured 3D model
  posed by its animations with hitboxes, projectiles and a stand-in player.
- Reading straight from installed games: DSR loose files and the encrypted
  archives of DS2, DS3, Sekiro and Elden Ring (a Rust port of nuxe), FLVER,
  Havok, morpheme, TPF/DDS, PARAM and regulation readers.
- `veyveytool inspect` (`--check`, `--tree`, `--render`, `--extract`) and
  `veyveytool unpack`.
- Practice can lock on by itself through a virtual gamepad.
- The sidebar collapses to an icon rail; Ctrl+Space fullscreens a pane.

### 2026-12-01

- Maps with progress tracking and note links, custom workspaces (tiled or
  canvas), saved layouts and share codes, cross-desktop global hotkeys, the
  `veyveytool agent` CLI, and a desktop entry and icon.

### 2026-11-22 – 2026-11-30

- The desktop workspace, first in Iced, then GPUI: practice controls from the
  gubtool catalog, Dark Souls Remastered practice workflows, draggable and
  detachable panes, fuzzy search with jump history, keyboard shortcuts, and a
  UI-independent core.
