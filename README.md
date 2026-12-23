# veyveytool

A GPUI desktop workspace for offline Souls practice. The UI-independent APIs live in reusable crates, so a fork can replace the UI.

> **AI-written codebase:** veyveytool was written with AI agents directed by the author. See **[Methodology](#methodology)** (TODO — author write-up on how it was built and steered) and **[Credits](#credits)** at the bottom for every upstream project, reverse-engineering reference, and source of inspiration the agents were pointed to.

## Table of contents

- [Methodology](#methodology)
- [Crates](#crates)
- [Quick start](#quick-start)
- [Map](#map)
- [Camera and in-game overlay](#camera-and-in-game-overlay)
- [Workspaces and layouts](#workspaces-and-layouts)
- [Act names](#act-names)
- [Bosses & AI](#bosses--ai)
- [Unpacking archives](#unpacking-archives)
- [Build features](#build-features)
- [Global hotkeys](#global-hotkeys)
- [Startup spawn](#startup-spawn)
- [Practice tools](#practice-tools)
- [Dark Souls Remastered](#dark-souls-remastered)
- [Updates](#updates)
- [License](#license)
- [Credits](#credits)

## Methodology

> **TODO:** Author write-up on how veyveytool was built with AI, how the codebase was directed and verified against live games, and where agents were pointed for reference and inspiration. Until this section is filled in, see [Credits](#credits) for the full list of upstream projects and references.

## Crates

- [veyveytool-core](crates/core/): game actions, catalogs, search, workspace
  state, act names, layout presets, camera worker, agent CLI and persisted settings.
- [veyveytool-games](crates/games/): live game support, one crate per
  game (Dark Souls Remastered, Dark Souls II, Dark Souls III, Elden Ring,
  incomplete Bloodborne) behind one facade, plus shared memory access,
  commands and compile-time address tables.
- [veyveytool-camera](crates/camera/): game-independent free camera,
  world and player-relative keyframe paths, spline playback and overlay marker
  geometry (right-handed, Y-up, `-Z` forward).
- [veyveytool-overlay](crates/overlay/): dependency-free draw-list and
  input protocol shared between the app and its in-game overlay DLL.
- [veyveytool-overlay-dll](crates/overlay-dll/): Windows-only DX11/DX12
  hudhook + Dear ImGui overlay DLL loaded into games to draw primitives and
  sample/block in-game input.
- [veyveytool-overlay-host](crates/overlay-host/): loads and connects
  to `veyveytool-overlay-dll` (Linux/Proton and Windows)
  and optionally builds/embeds it (`bundle-dll`).
- [veyveytool-map-macros](crates/map-macros/): proc-macro compiling
  the offline schematic map TSVs (`data/maps/tables/`) into static typed rows.
- [veyveytool-workspaces](crates/workspaces/): the pane layout tree, user-built
  workspaces over any pane type, free-form canvas frames, and compact `vey1:`
  share codes.
- [veyveytool-hotkeys](crates/hotkeys/): desktop detection and global hotkey
  registration for niri, Hyprland, KDE Plasma, GNOME and Windows.
- [veyveytool-saves](crates/saves/): the save organizer on bawa's library, its
  settings, and imports from other organizers.
- [veyveytool-runs](crates/runs/): runs and their splits, and importing them from
  LiveSplit and HitCounterManager.
- [veyveytool-fuzzy](crates/fuzzy/): fuzzy search for the pickers, the same as
  bawa's.
- [veyveytool-formats](crates/formats/): byte reader, DCX (`zlib-rs` deflate, pure-Rust Oodle Kraken
  and Zstandard), zero-copy lazy `BinderView`, BND3/BND4 and split BHF3/BDT binders.
- [veyveytool-unpacker](crates/unpacker/): a cross-platform Rust port of
  [nuxe](https://github.com/0xveya/Nuxe) for BHD5/BDT archives (AVX-512 IFMA and BMI2/ADX Montgomery RSA headers with atomic cache,
  8-way AES-NI payloads, lock-free `pread`, BinderKeys dictionaries, selective unpacking).
- [veyveytool-luadec](crates/luadec/): a Lua 5.0 decompiler for DS1/DSR, DS3 and
  Elden Ring AI scripts, with AVX-512/AVX2 SIMD decoding, control-flow graphs and header-only constant scanning.
- [veyveytool-tae](crates/tae/): TAE animation events (hitboxes, i-frames,
  cancel windows) for DS1 through Elden Ring.
- [veyveytool-inspector](crates/inspector/): installed-game discovery, 3D map
  scene loading and the boss/enemy catalog (parallel startup, SQLite-cached archive
  indexes, cached common effects, AI scripts, acts, attacks and animations per model).
- [veyveytool-notes](crates/notes/): strategy notes with `[[attack:3000]]`
  references, images, videos and shareable bundles.
- [veyveytool-fight](crates/fight/): act odds by distance, angle and HP, act
  plans, follow-ups and plain-English flowcharts from decompiled AI.
- [veyveytool-havok](crates/havok/): Havok skeletons and animations (tagfiles
  with reusable compendiums, packfiles, spline decompression, root motion).
- [veyveytool-flver](crates/flver/): FLVER2 models with skin weights, UVs, dummy polys
  and mask groups.
- [veyveytool-textures](crates/textures/): TPF packs, DDS decoding and
  Elden Ring MATBIN albedo lookup.
- [veyveytool-thumbnails](crates/thumbnails/): posed attack stills
  rendered off-thread for flowchart and act-list thumbnails, with an LRU and
  an on-disk PNG cache.
- [veyveytool-viewport](crates/viewport/): the CPU renderer behind the 3D
  model pane (skinning, textures, hitboxes, stand-in player, Blender camera).
- [veyveytool-params](crates/params/): PARAM tables and encrypted regulations
  with NPC behaviors, attack hitboxes, bullets and display masks.
- [veyveytool-morpheme](crates/morpheme/): Dark Souls II morpheme rigs and
  SIMD-decoded animation clips, played like Havok animations.
- [veyveytool-esd](crates/esd/): ezstate (ESD) state machines, Dark Souls II's
  enemy AI, as state flowcharts.
- [veyveytool-labels](crates/labels/): portable names for AI symbols
  (renaming in the flowcharts and code views) with token-safe substitution.
- [veyveytool-names](crates/names/): readable names for character,
  map, object, part and event flag IDs (from Smithbox), stored in the database.
- [veyveytool-ipc](crates/ipc/): same-user IPC over Unix-domain
  sockets and named pipes, with framing, size limits and deadlines.
- [veyveytool-update](crates/update/): update checks against a git
  remote (private repositories included), Source and Binary update modes,
  self-tests, diagnostics and binary swap with a backup.
- [veyveytool-gpu](crates/gpu/): GPU mesh and effect passes for the 3D
  model view and instanced 3D map renderer (`wgpu`), with CPU fallbacks.
- [veyveytool-fxr](crates/fxr/): Elden Ring FXR effect files (zero-copy parsing, O(1) schema lookup, SIMD keyframed properties).
- [veyveytool-sfx](crates/sfx/): plays an effect at any moment as
  textured particle sprites on scratch arenas.
- [veyveytool-storage](crates/storage/): user data in `data.sqlite`
  (bundled SQLite through SQLx): notes, symbol and act names, pins, name
  aliases, camera data, event history, workspaces, layouts and map notes, plus
  `session.sqlite` for window state and compressed LRU caches.
- [veyveytool-controller](crates/controller/): controller hotkeys
  (chords such as R1+R2 and sequences such as R1 twice) and live gamepad
  polling (`PadReader`) for the camera tool.
- [veyveytool-arena](crates/arena/) and
  [veyveytool-arena-macros](crates/arena-macros/): customizable, inline-cursor bump arenas
  (`ArenaConfig` presets, mmap/heap backing, zeroed-page fast path, `ArenaVec`/`ArenaString`/`ArenaHashMap`/`ArenaHashSet`,
  panic-safe thread-local pools) and the `#[scratch]` attribute.

## Quick start

Build with mise and GCC. The [game backends](crates/games) build from this checkout.

```nu
mise run run -- open --game elden-ring --feature travel
```

Add `--mock` (or set `VEYVEYTOOL_MOCK=1`) to explore the attached UI without a
running game: controls show simulated live values and changes apply to local
state only. No game memory is touched.

Dev builds optimize dependencies (`[profile.dev.package."*"]`), because GPUI
layout and painting are too slow unoptimized for smooth dragging. The first
build after a clean takes longer; incremental builds of this crate stay fast.

The Practice header shows the selected game and whether the game is attached.
Use the game picker and **Attach** to find and attach to a running process (the picker is locked while attached; Detach first to switch games). Open **Home** to
pin or reorder features, or use the pin button in a feature's toolbar. The first
nine sidebar pins have **Ctrl+1** through **Ctrl+9** shortcuts. Hold **Ctrl**
or **Alt** to see available bindings.

The status line at the bottom confirms each action ("Warp requested: The First
Step"); errors stay red until something newer replaces them, and bulk changes
such as **Unlock all** ask for a second click.

**Ctrl+K** searches features, games, commands, bosses, checkpoints, items, and
controls. Use **>** for commands and hotkey templates, **@** for games, and
**#** for the current game's library. Arrow keys or the mouse select a result,
Enter opens it, and Escape closes the palette. Opening a library result takes
you to its details before you choose a game action.

Press **/** from the workspace or **Ctrl+F** to focus the current feature's
search. On pages without local search, these shortcuts open the palette.
Use the visible Practice tabs or **Ctrl+PgUp/PgDn** to switch sections.
Use **Ctrl+Tab** to switch tabs within a feature and **F6** to switch between
the list and details in Travel and Items. Drag the divider to resize those
panes. Drag a pane header to move it beside, above, or below another pane. A small
chip follows the pointer while the other panes animate into the proposed
layout around an outlined slot. Release to place it. Control groups and target monitors use the same layout
controls. Arrangements are saved per game and section and restored when the app
reopens. The reset button in the toolbar restores the section default. Panes
cannot be resized below a readable minimum.

Values show the live game value as the field placeholder. Type a new value and
press **Enter** (the **Set** button appears once you type); stats also have
**−**/**+** steppers that apply immediately. One-shot actions such as Die or
Rest are buttons at the top of the actions pane. Hover a row to reveal the
terminal button that copies its CLI command.

Hover a pane header to reveal its pop-out button, or press **Ctrl+Shift+O** to
pop out the focused pane (and to dock it again from its own window). Every pane
can also be detached by dragging its header outside the window.
Press **Escape** to cancel a drag. Detached panes keep their original game and
feature context while you use other sections. Close a detached window or use
its dock icon to return it to the workspace.

Pane arrangements and detached windows are restored on restart. Window
placement depends on the compositor; sizes are saved. Closing the main window
closes the detached windows too.

**Ctrl+,** opens Settings, including from a focused input. Settings has appearance controls and a shortcut reference.
Use **Ctrl+F6** and **Ctrl+Shift+F6** to focus the next or previous Practice pane. Hold **Ctrl** to see the pane shortcut hint. Arrow and page keys scroll the focused pane when an input is not consuming them.

## Map

Practice → **Map** shows every bonfire (lamp, grace), boss, NPC, item, door
and route of the selected game on one schematic. Drag or two-finger scroll to
pan; pinch, Ctrl+scroll or the floating buttons zoom around the pointer.
**Search** filters pins as you type, and the search button opens a fuzzy
picker that jumps to a place. The toolbar filters categories (or shows only
one), areas, and marks (**All / Open / Done / Goals**), and toggles routes and
the walked **Trail**.

Click a pin for its location panel: what the game reports (kills, lit
bonfires, unlocked graces), a manual **Killed / Collected / Lit** mark, a
**Goal** switch, notes, connected places and the notes that mention it.
**Warp here** uses the travel warp for linked places (and for bosses whose name
matches exactly one Travel boss warp) and brings the game window forward; bosses
Travel can't reach show it disabled. While attached, progress fills in by itself (DSR and DS2 bosses, DS2
bonfires, Bloodborne bosses, Elden Ring bosses and graces), and a **You**
marker shows roughly where you are; the person button centers on it. Positions
are estimated from known places in the same native map because the schematic
maps are hand drawn.

Marks, goals and notes belong to a **map instance**. The instance menu creates
one per run and edits its run, category, tags and games, so a multi-game run
keeps separate marks per game. These scopes are the first version of a
tagging system; stable run IDs will slot in once runs exist. The canvas and location panel are ordinary panes: add them to custom
workspaces or pop them out.

In any note (workspace notes or a place's notes) write `[[Name]]` to link a
place, boss or item; `[[DS2: Majula]]` picks a game. Links turn into chips:
click one to open the map at that place, or Practice → Items for an item. The
**+** button in a notes pane inserts a link from a fuzzy picker.

The Map tab also has a **2D / 3D** switch. The **3D map** loads native level
geometry, objects, enemy spawns and color-coded, edge-hoverable MSB trigger
volumes straight from installed copies of Dark Souls Remastered, Dark Souls II
SotFS, Dark Souls III and Elden Ring. It supports **Wireframe**, **MatCap**,
**Depth** and **Textured** shading modes, a fuzzy map picker (**M** /
**Ctrl+P**), ceiling and floor height slicing (**C** / **B** with `[` / `]`),
floating pin labels, Blender-style navigation (including sticky `Shift+Middle`
panning, `Home` / `F` framing and **P** to look down at your character while
attached), and warping from the 3D view. Press **?**, **F1** or **H** for the
in-viewport controls reference.

## Camera and in-game overlay

The **Camera** tab (Practice → **Camera**, `Alt+Shift+C`) provides a free
camera, shot library and keyframe path editor driven on a dedicated worker
thread. It works in Elden Ring, Dark Souls Remastered, Dark Souls II: Scholar of
the First Sin and Dark Souls III:

| Game | Hide HUD | Freeze / step | Game speed | Time of day | Stealth | Hide model | In-game markers |
|---|---|---|---|---|---|---|---|
| Elden Ring | ✓ | ✓ | ✓ | ✓ | ✓ | — | ✓ |
| Dark Souls Remastered | ✓ | ✓¹ | ✓ | ✓² | ✓ | ✓ | ✓ |
| Dark Souls II: SotFS | ✓ | ✓¹ | ✓ | ✓² | ✓ | ✓ | ✓ |
| Dark Souls III | ✓ | ✓¹ | ✓ | ✓² | ✓ | ✓³ | ✓ |

¹ Freeze sets the game speed to zero (the Dark Souls games have no engine
pause); the free camera keeps moving while the world stands still.
² **Simulated lighting:** these games have no world clock or sun to move.
Dark Souls Remastered grades the picture for the chosen hour with the game's
own color filter; Dark Souls II and III tint the screen through the overlay.
The game's time is untouched.
³ Dark Souls III 1.13 and newer.

**Stealth** makes enemies unable to see or hear you (Hidden and Silent);
**Hide model** fades your character out of the shot. They're separate
switches, so a shot can use either or both.

**Player to camera** moves your character to where the camera is, and
**Player back** returns it to where it stood (Dark Souls Remastered, Dark
Souls III and Elden Ring). **Noclip** makes your character follow the free
camera through walls, with no death (and no gravity where the game has a
switch for it) until you turn it off; on Torrent, Torrent comes along.

- **Controls:** toggle free camera, freeze or step frames, toggle the HUD,
  stealth and the player model, adjust game speed, override sun lighting and
  set the in-game clock, and adjust vertical FoV.
- **Quick slots and saved spots:** three quick camera slots plus named camera
  spots saved per game in `data.sqlite`.
- **Keyframe paths:** create world-space or player-relative paths, add/insert/
  replace/reorder/retime keyframes (capturing pose, FoV, time of day and game
  speed), tune per-node spline tension and easing, toggle looping and
  constant-speed (arc-length) playback, scrub or play back the timeline, and
  export/import paths as `.json` files or `vvcam1:…` share codes.
- **Bindings:** native editor for keyboard/mouse and controller camera
  bindings, persisted in `data.sqlite`.

When built with the default `overlay` feature, veyveytool embeds a small
Windows DX11/DX12 overlay DLL (`veyveytool-overlay-dll`) and loads it into the
game (`veyveytool-overlay-host`). The Elden Ring
camera uses it to draw keyframes, camera frustums, node labels, the spline path
and the playhead directly inside the game world, and to sample and block
in-game keyboard and mouse input while the free camera holds them. Outside
Camera, `veyveytool agent overlay <game> test` loads the overlay and draws a
screen- and world-space test pattern.

## Workspaces and layouts

The **Layouts** button in a feature's toolbar saves the current pane
arrangement under a name, applies a saved one, resets to the default, and
copies or pastes a layout share code.

**Workspaces** are your own views built from any panes, from any feature and
game, plus a free-form **Notes** pane (Markdown, with Read / Live / Source views; it saves as
you type and the app waits for pending saves before it closes). Right-click a
workspace in the sidebar to **Rename** or **Delete** it. Create one with **+** in the sidebar,
add panes from **Add pane** or the search button next to it (a fuzzy picker:
type `@ds3` or `@elden` to filter by game), and drag headers to arrange them
like any other pane. Give a workspace a run name (for example
`Any% Glitchless`) and a game: the sidebar shows workspaces for the current
game, grouped by run. Change the icon from the header (a built-in icon, a
pasted image, or an image file). The copy button puts a share code on the
clipboard, short enough for a Discord message; paste one with the clipboard
button in the sidebar. **Ctrl+P** opens a fuzzy workspace picker, and Ctrl+K
finds workspaces too.

The header button next to the name sets the workspace's run, category, tags
and games (several games make a multi-game run). The **Tiled / Canvas** menu
switches a workspace to a free canvas, like a whiteboard: panes sit anywhere,
and the view pans and zooms over them. Far out, panes turn into an overview of
cards (double-click one to jump to it).

| On a canvas | |
|---|---|
| Pan | hold the middle mouse button and drag (Alt+middle works over any pane, even the 3D view), scroll over empty space, Shift+scroll |
| Zoom | Alt+scroll anywhere, Ctrl+scroll or pinch; Alt+= / Alt+- / Alt+0 (100%) |
| Fit everything | Alt+F |
| Move panes | drag a pane's header; drag on empty space to select several (Shift adds), then drag any of them |
| Resize | drag a pane's right edge, bottom edge or corner |
| Jump between panes | Alt+arrow keys |
| Nudge the selection | Alt+Shift+arrow keys |
| Select all / remove / deselect | Ctrl+A / Delete / Esc |

Positions and sizes are saved with the workspace; canvases from earlier
versions keep their column order.

**Ctrl+B** (or the button next to the app name) collapses the whole sidebar
to an icon rail with tooltips, and back; the choice is remembered.
**Ctrl+Space** shows the pane under the pointer alone, filling the
workspace (the button in each pane header does the same); press it again to
restore the layout. The 3D view keeps a pixel budget, so a fullscreen model
draws as fast as a small one.

Sidebar groups (Pinned, Workspaces) collapse from their header and can be
moved up or down; hover a pinned feature or workspace to reorder it.

Workspaces, saved layouts, the layout of every feature and map notes are kept
in `data.sqlite` in the data folder, next to strategy notes. Versions before
0.2.1 kept them in TOML files in the config folder; the first start imports
those once and leaves them in place.

## Act names

Target activity shows the target's last act. Use **Name** to give it a name;
names are saved per game and enemy for every game (Dark Souls Remastered also
lists all of a target's acts, as before). **Copy share code** and **Paste from
clipboard** swap act names with friends; pasted names never overwrite yours.

## Bosses & AI

**Bosses & AI** (Practice) reads an installed game directly, without unpacking
it: Dark Souls Remastered from its loose files, Dark Souls II SotFS, Dark Souls
III and Elden Ring through single-file reads from their encrypted archives.
Every Steam copy is found on Linux, Windows and macOS, and Settings → **Game
folders** adds others (Lutris, standalone) and picks which copy each game uses.

- **Bosses and enemies**: every character model, bosses first, with readable
  names (from Smithbox) and battle script ids. Pin bosses or enemies to keep
  them at the top of the list across restarts. The toolbar search filters by
  name or `c2240`.
- **At this position** (default AI view): what the boss does where you stand. Set your
  distance and side (in front, right, behind, left; also Shift-drag in the 3D
  view) and its HP, and see one line per act with its odds and what happens
  ("Act 04 30% → closes to 3.5 m (runs past 5.5 m) → a3003 → a3005", with
  combo odds), which act follows when an act sets AI memory (openers,
  phases), what it does after each act, and the act table by distance
  ("0–1.5 m: Act 08 30% · …"). **▶** plays an act's attack chain in the
  timeline and 3D view; in Dark Souls, **Repeat in game** makes the boss
  you target do that act over and over. Queries the overview cannot know
  (special effects, interrupts) are listed as assumptions you can toggle.
- **Behavior tree**: the whole fight as a move tree, like a hand-made boss chart:
  Neutral, then its state (special-effect phases such as Radagon's), its HP
  phase, where you are around it and how far, then the acts it picks with
  their weights. **▶** plays an act's attacks in the timeline and 3D view;
  clicking an act shows its attacks, cooldown and the acts that follow it
  (highlighted in green in the tree), including combo follow-ups the
  Interrupt function picks when an attack sets its watched effect ("under
  3 m: 3001 70% · 3003 30%", chained and playable). Openers are shown first
  and the tree is built for the memory they leave; HP and distance cut-offs
  are exact (Radagon's 70% / 40%), and assumed timers can be toggled.
  Checked against ElaDiDu's hand-made Radagon chart. Every act shows a
  thumbnail of its attack (taken mid hit window), the selected act gets a
  large preview whose ▶ plays it, and hovering any thumbnail loops the attack.
  Drag to pan, Ctrl+scroll to zoom at the pointer, and the ◎ button, **F** or a
  double-click fits the graph; the tree opens at 100%.
  While an act plays, the 3D view tints the ground where the boss can pick
  it (distance and side) and labels its distances and edge angles ("2–4 m",
  "300°"); rings are labeled in meters and spokes every 45° clockwise from
  the boss's front. "Act ranges", "Distance labels" and "Angle guides" in
  the 3D view menu turn each off.
- **Function flow**: any function (Activate, Act01…, Interrupt) as boxes with
  yes/no branches in plain English ("you are 8 m or farther?", "Act 7 ·
  relative weight 80"), with the same pan, zoom and fit. **Code** groups the
  technical views: **Lua flowchart** (nodes collapse to three lines; click to
  expand), **Pseudo-Lua** and **Raw Lua** (virtualized whole-script view) show
  the decompiled code
  (DS1, DS3 and Elden Ring AI is Lua 5.0). Sub-goals in other scripts (DS3's
  `Gunda_battle.lua`) are followed. Attack lines are orange; click one to
  open its timeline. Dark Souls II AI is ezstate, not Lua: each state group
  shows as a state flowchart; shared subroutine groups read `x0`, `x1`, … (the
esdtool convention). Right-click any AI symbol (memory slots, timers,
functions, state groups) and choose **Rename…**; names are saved and travel
with exported notes.
- **Acts**: each `ActNN` with the attacks it queues. **Name** uses the same act
  names as Target activity, **Practice** makes the DSR target repeat the act
  (with nothing targeted it focuses the game and locks on by itself: Q, or a
  virtual gamepad's right stick with the "Practice locks on with a virtual
  gamepad" preference, which also works where the compositor ignores virtual
  keyboards), **Note** starts a note on it. In Target activity each DSR act shows
  its attacks and an AI button that opens it here.
- **3D model**: the enemy's textured model posed by the selected animation
  at the timeline's playhead, with root motion, so lunges really travel (and
  an act's attack chain keeps travelling from attack to attack). **Follow enemy**
  (on by default) keeps the camera on the body while attacks carry it
  around, leaps included. **Hitboxes** shows attack hit spheres and capsules
  while they are active, like DSAnimStudio (TAE attack events →
  BehaviorParam → AtkParam_Npc on the model's dummy polys; DSR GameParam,
  DS3 `Data0.bdt` and Elden Ring `regulation.bin` are read directly), plus
  projectiles in amber (BulletParam, from their spawn dummy along its
  direction while they fly) and common behaviors in violet. In Elden Ring,
  real visual effects read from FXR files (sparks, light shafts, flashes and
  glows attached to weapons, bodies and bullets) play on the GPU (`Effects` in
  the 3D view menu; mesh-based effects toggle under `Effect meshes`). A stand-in player shows where you
  stand; distance rings and the enemy's front cone help judge spacing.
  Navigation follows Blender: middle- (or left-) drag orbits, Shift+drag
  pans, Ctrl+drag zooms, the wheel zooms (Ctrl/Shift+wheel pan), numpad (or
  digit row) 1/3/7 front/right/top with Ctrl for the opposite side, 5
  toggles orthographic, 0 looks from the stand-in player, 4/6/8/2 orbit,
  Home or `.` frames the model, and Shift+right-click (or Shift+left-drag)
  moves the player like Blender's 3D cursor. Bones, textures, rings and
  model mask groups (`#NN#` materials: weapons, alternate forms, cloaks)
  toggle in the toolbar. Dark Souls II models play their morpheme
  animations; their timeline shows the attack window (event 2200, lines up
  with each swing but is not confirmed) and turn rate, without hitboxes
  (its params differ). Models whose textures belong to a map object (DS3's
  Ancient Wyvern) find them in the maps' split texture archives.
- **Attack timeline**: the animation's events on lanes (hitbox, projectile,
  invincibility, hyper armor, parry, cancel windows, movement) with frame
  numbers, playback and frame stepping.
- **Strategy notes**: notes on a boss, act or attack. Link with
  `[[attack:3000]]`, `[[attack:c2240:3000]]`, `[[act:224000:1]]`,
  `[[boss:c2240]]`, `[[image:1]]` and `[[video:1@1:23]]`; links are clickable and
  count as attachments. Add images by path, by pasting a picture or a file
  path, or by dropping image files onto the note; each is copied into
  `notes-media/` in the data folder (named by its content, so the same picture
  is kept once), so notes keep working when the original moves. A missing
  image shows as missing instead of a blank. Videos take a URL or file, with a
  start time; local files open in mpv when available. Notes are Markdown with Obsidian-style views: **Read** (rendered,
  links show by name), **Live** (the editor with the rendered note below) and
  **Source**. They save in the background as you type; "Not saved" appears
  with the reason if a save fails. The copy button exports a
  JSON bundle with images embedded to `exports/` in the data folder and
  copies its path; the paste button imports a bundle path or JSON from the
  clipboard, and dropping a bundle `.json` onto a note imports it too. Notes,
  symbol names and act names live in `data.sqlite` in the data folder
  (`~/.local/share/veyveytool` on Linux, `%APPDATA%\veyveytool` on Windows).
  Images earlier versions saved in the config folder's `notes-media/` are
  still found there.

Jump straight to an enemy with
`veyveytool open --game dark-souls-1 --feature inspector --enemy capra`
(`--enemy c2240@3000` also plays animation 3000).

```nu
veyveytool inspect dsr                      # bosses, model ids, battle ids
veyveytool inspect er margit                # acts and the attacks they queue
veyveytool inspect dsr c2240 --source       # pseudo-Lua for every function
veyveytool inspect dsr c2240 --animation 3004   # event frames of one attack
veyveytool inspect ds3 gundyr --json
veyveytool inspect er --check               # load every boss: AI, fight, model, textures, hitboxes
veyveytool inspect er radagon --tree        # the fight tree the Behavior tree shows
veyveytool inspect er c2120 --render 3038   # contact sheet: 8 moments with hitboxes, follow camera
veyveytool inspect ds1 c2240 --gif 3003,3005 # Copy GIF from the CLI: hitboxes and the act's ranges
veyveytool inspect ds2 --extract /ezstate/ai333000.esd   # copy a file out of the archives
veyveytool notes export --game dsr notes.json
veyveytool notes import notes.json
```

## Unpacking archives

`veyveytool unpack` is a cross-platform Rust port of nuxe. It reads DS1 PTDE,
DS2/SotFS, DS3, Sekiro and Elden Ring archives with BinderKeys' keys and
filename dictionaries (bundled; `--keys DIR` uses a BinderKeys checkout). DS2
prefers the `.pem` files it ships. Outputs keep their real paths; unknown
entries go to `_unknown/`.

```nu
veyveytool unpack inspect "<game dir>"                    # archives, coverage
veyveytool unpack list "<game dir>" -f "/chr/c2130*"      # names, hashes, sizes
veyveytool unpack extract "<game dir>" /chr/c2130.anibnd.dcx -o out --decompress
veyveytool unpack unpack "<game dir>" -o out -f "/script/*"   # selective
veyveytool unpack unpack "<game dir>" -o out --archive Data1 --jobs 8
```

Extraction is parallel, writes through temporary files, never writes outside
the output folder or into the game, and refuses to overwrite without
`--replace`. DS3's `Data0` has no public key and is reported as skipped.

## Build features

Everything new is behind Cargo features (all on by default):

| Feature | What it adds |
|---|---|
| `inspector` | Bosses & AI, `veyveytool inspect`, `veyveytool notes` |
| `unpacker` | `veyveytool unpack` and archived games in the inspector (without it only DSR's loose files) |
| `viewer3d` | the 3D model pane: models, textures, animations, hitboxes |
| `oodle` | pure-Rust Oodle Kraken and Zstandard for Sekiro/Elden Ring files and regulation |
| `overlay` | builds and embeds `veyveytool-overlay-dll` for in-game drawing (`veyveytool agent overlay` and camera markers); without a Windows Rust target the build still succeeds with a warning and without the DLL |
| `bundled-keys` | BinderKeys keys and dictionaries in the binary (~1 MB) |

`cargo build --no-default-features --features inspector` builds a DSR-only
inspector without archive support; `mise run check:features` checks every
combination.

## Global hotkeys

Settings → **Global hotkeys** detects your desktop. **Add hotkey** opens a
fuzzy picker of commands and starts recording: press the shortcut you want.
Click a shortcut later to record a new one (Backspace clears it, Esc cancels).
Each row also has game chips. A hotkey defaults to every game that has its command (No Death or
Quitout exist everywhere) and runs in whichever of them is running; games
without the command are skipped, and nothing happens if none apply.
**Apply** registers the bindings:

- niri: a validated `include` prepended to `config.kdl` (your binds win).
- Hyprland: `~/.config/hypr/veyveytool.conf`, sourced from `hyprland.conf`.
- GNOME: custom keyboard shortcuts through `gsettings`.
- Windows: no files are written. Hotkeys are active while veyveytool is open,
  through a low-level keyboard hook that also works over borderless and
  exclusive fullscreen games and swallows the keys so the game does not see
  them. **Pause** turns them off. `veyveytool hotkeys listen` runs them without
  the window (put it in Startup for always-on hotkeys).
- KDE Plasma: launchers, then System Settings opens so you can confirm them.

Changed config files keep a one-time backup in the veyveytool config folder,
and **Remove** undoes the change. **Open shortcut settings** opens your
desktop's own shortcut settings, and the copy button copies plain command
lines for anything else. With **Flash on use**, the workspace highlights the
control a hotkey just ran.

### Controller hotkeys

Each hotkey row also has a controller field (the gamepad icon). Click it and
press buttons on your controller: together for a chord (R1+R2), one after
another for a sequence (R1, R1 or Select, R1+R2). Recording ends once every
button has been let go for a moment; Backspace clears it and Esc cancels. Two
hotkeys can't share a gesture.

Controller hotkeys work while veyveytool is open, on Linux and Windows, with
or without Steam Input: when Steam's virtual pad mirrors your controller, a
gesture still runs once. veyveytool's own virtual gamepad (used by
`veyveytool agent pad` and lock-on) never triggers them. When one binding is
the start of another (R1 and R1, R1), the shorter one waits a moment to see
whether the longer one follows. Building on Linux needs libudev (part of
systemd).

### Command line

Build with `mise run build`. Point your desktop shortcut manager at the absolute
path to the built `veyveytool` binary and pass the command arguments. These
commands run once and exit without opening a window. To use copied command
templates as written, install the binary on your PATH with
`mise exec -- cargo install --path . --locked`.

```nu
veyveytool command list --game elden-ring
veyveytool command run --game elden-ring no-death toggle
veyveytool command run --game dark-souls-2 --pid 1234 no-death on
veyveytool command run --game dark-souls-3,elden-ring quitout
```

A comma-separated `--game` list runs the command in whichever listed game is
running and does nothing when none is.

Use `--pid` if more than one matching instance is running. Replace `VALUE` in
copied templates with the value shown by the command catalog. Quote arguments
that contain spaces. Use `veyveytool keybind list` for shortcuts inside the GUI.

### Agents and scripts

`veyveytool agent` controls a game for scripts and AI agents. Every step prints
one JSON object and never prompts; a failure prints `{"ok":false,...}` and
exits with status 1. Steps go through an open veyveytool window attached to
the game, or attach a headless worker themselves.

```nu
veyveytool agent status
veyveytool agent places ds1 --kind boss --query gargoyle
veyveytool agent warp ds1 "Taurus Demon"     # waits until the player has loaded
veyveytool agent progress ds2                # kills, lit bonfires
veyveytool agent key ds2 w 2 shift+w 1 e     # hold keys on a virtual keyboard
veyveytool agent pad rs ls-up 2 a            # virtual gamepad (Linux; reaches Proton games directly)
veyveytool agent flag ds1 3 off              # DS1 event flag: clear Bell Gargoyles' kill to respawn them
veyveytool agent item ds1 "Homeward Bone" 5  # DS1 item spawn by catalog name or id
veyveytool agent overlay er test             # load in-game overlay and draw test pattern (also: status, clear, input, block, eject)
veyveytool agent camera er on                # drive the camera tool: er|ds1|ds2|ds3 (move, turn, fov, node, play, save, export, import, ...)
"focus ds1\nwarp ds1 Firelink Shrine\nstate ds1" | veyveytool agent batch
veyveytool agent serve ds1                   # stay attached for fast calls
```

It works alongside computer-use tools: `focus` brings the game window forward
so their mouse clicks land in it, and `key` sends keys through a virtual
keyboard (uinput on Linux, scancode input on Windows) because games under
Proton ignore synthetic desktop key events. `agent --help` lists every step.
For DS1, `state` also reports the player's facing `angle` (radians, 0 faces -Z).

On Windows the app is a GUI program, so double-clicking it never opens a
console; run commands from a terminal and their output still appears there.

## Startup spawn

A startup spawn gives a new character an item once, when the character first
loads. Choose the item in Practice → Items and switch on **Spawn this weapon
on new game**. The switch is saved and stays on across restarts of
veyveytool and the game, until you turn it off. Turning it off keeps the item,
so switching back on is one click. Every game has the switch in Settings →
**Startup spawn** and in Practice → Utility. Hover a row for its CLI command:

```nu
veyveytool command run --game dsr startup-spawn off
veyveytool command run --game dsr startup-spawn on      # the last chosen item
veyveytool command run --game dsr startup-spawn 350000  # Zweihander: choose an item and turn it on
veyveytool command run --game dsr,ds2,ds3,er startup-spawn off
```

This command only edits `~/.config/veyveytool/startup-spawn.toml`, so it works
without the game or the window, and an open window picks up the change within a
second. The game worker reads the file again on every new game. Only Dark
Souls Remastered tells veyveytool when a new game starts (an in-game time under
five seconds at load), so the spawn only fires there for now. Other games
show the switch disabled and can always be turned off. Older builds saved the
DSR weapon as `auto_weapon` in `darksouls1-practice.toml`, with no switch; it
is moved to the new file once, switched on as before.

## Saves

The Saves tab is a save organizer that works on
[bawa](https://github.com/sarowish/bawa)'s own library through its core crate, so
it replaces bawa or runs next to it: games, profiles, folders, order and the
active save are the same in both, and changes show up right away. The keys are
bawa's too, including the ones in your `config.toml`; **F1** lists them.

- **Import** copies the game's save in, **Load** puts one back, and the lock
  keeps the game from saving over it. Drag saves and folders to sort them. The
  save a load replaced is kept, and **More** → **Undo the last load** brings it back.
- **Details** say what a save is about: boss, weapon, area, NG+, level, or
  anything you name yourself. Importing while attached fills in what the game
  tells (see the table). What you set yourself is never overwritten.
- **Tags** are free words, **notes** are Markdown with the same `[[links]]` as
  everywhere else, and **links** bind a save or folder to map places, items,
  workspaces, loadouts and grace presets. A place on the map lists its saves.
- **Runs** are lists of splits. Pair saves with them and step through a hitless
  route with the arrows. Splits can be typed, or imported from LiveSplit
  (`.lss`), HitCounterManager (`.xml`) or a text file. While a run is open,
  imports go to the split you selected, or to the next boss that's alive.
- Mark several saves (Space) to edit all of them at once.
- All of this is in bawa's metadata, so it stays with a save that's moved or
  renamed in bawa.

| Detected | DSR | DS2 | DS3 | Elden Ring |
|---|---|---|---|---|
| Place, area | ✓ | ✓ | ✓ | ✓ |
| Boss you're near or locked on to | ✓ | ✓ | ✓ | ✓ |
| Killed bosses | ✓ | ✓ | | ✓ |
| Level | ✓ | | | ✓ |
| Weapon | ✓ | | | |

The **filter** takes words of the name and any of these. All of them have to
match:

| Filter | Shows |
|---|---|
| `#hitless` | Saves with that tag |
| `boss:sif`, `weapon:club`, `ng:0`, `level:<40` | Saves with that detail |
| `run:any%`, `split:sif` | Saves in a run or for a split |
| `killed:quelaag`, `alive:sif` | By the bosses killed when it was imported |
| `has:note` | Saves with a note, a tag, a link… |
| `-weapon:club` | What doesn't match |
| `boss:sif,quelaag` | Either of them |

**s** finds a save in the profile by a few letters of its name, **S** in every
profile, **w** and **W** open the profiles and games, as in bawa.

#### Coming from another organizer

Saves of the SoulsSpeedruns (formerly SpeedSouls) Save Organizer and the Sekiro
Save Organizer are found by themselves, also in Wine and Proton, with the game,
profile and folders they were in. **Import all** brings everything over in one
click. If a folder was moved, **Choose folder…** takes its new place, and
**Import from a folder…** any other organizer's. Originals are never changed,
and importing again only adds what's new.

A library of bawa 0.1 has to be upgraded first, which the tab asks about: bawa
0.1 can't read it afterwards, newer versions can.

#### Settings

Settings → **Saves** and **Saves keys** change bawa's own `config.toml`, so both
apps behave the same; bawa follows at its next start. Edits made by hand show up
in the app, and comments are kept. What's under **Only in veyveytool** doesn't
touch bawa.

#### Hotkeys and terminal

`load`, `next`, `previous`, `random`, `import` and `read-only` can be bound to a
key or controller in Settings → **Global hotkeys**, and everything works from a
terminal:

```nu
veyveytool saves list
veyveytool saves import "before Quelaag" --game dsr
veyveytool saves load "before Quelaag"
veyveytool saves organizers                       # what other organizers have
veyveytool saves migrate                          # copy it over
veyveytool saves migrate ~/old-saves --game ds3
veyveytool command run --game dsr,ds3,er saves next
```

## Practice tools

Practice supports Dark Souls Remastered, Dark Souls II, Dark Souls III, and Elden Ring.
Bloodborne support via shadPS4 is incomplete. The native workspace includes the gameplay sections, attach
options where supported, and process diagnostics.

In Elden Ring, the **Presets** pane under Items keeps named loadouts (items
with their upgrade, Ash of War and affinity, spawned together) and the one
under Travel keeps grace presets (unlocked together). Both read and write
TarnishedTool's JSON, so its exported `CustomLoadouts.json` and grace preset
files import as they are. Utility's **Flasks** row upgrades flasks with a
Sacred Tear, adds a charge with Golden Seeds (both confirmed in the game, as
at a Site of Grace) and opens the game's Allot menu.

## App icon

The app ships a temporary icon. Change it in Settings → Appearance → **Change
icon** (paste an image or choose a PNG, JPG, WebP, GIF or SVG file). Run
`mise run install:desktop` once to install the desktop entry and icon for
launchers; later PNG or SVG icon changes update the launcher icon too.

[Map data](data/maps/README.md) contains the offline schematic tables and their source
snapshots. The 3D view loads native placements from the installed game.

Use **Esc** in Settings to return to the previous page. **Ctrl+O** and **Ctrl+I** move backward and forward through visited pages and Practice features; **Ctrl+Shift+K** fuzzy-searches this session's jump history.

Practice tabs have fixed **Alt+Shift+1–9** / **Alt+Shift+0** shortcuts in their displayed order (Player, Target, Travel, Map, Bosses & AI, Items, Events, Utility, Attach options, Diagnostics, Help), and **Alt+Shift+C** for the **Camera** tab. Hold **Alt+Shift** to show them on the tabs. Sidebar pin shortcuts remain **Ctrl+1–9**.

Jumps briefly flash the destination border. Navigation history remembers the last focused field, so jumping from a Health input to Travel and back restores that input and its draft. **Ctrl+K** also finds individual controls (including HP) and Settings sections; selecting a Settings section scrolls to it.

## Dark Souls Remastered

Use `--game dark-souls-1` (`dsr` is also accepted), or open the player page with:

```nu
veyveytool open --game dsr --feature player
```

Keep the game offline, select it in Practice, and use **Attach**. Native
integration was tested with Steam DSR 1.03.1 under Proton. Older supported layouts
were not runtime-tested; Disable Events is available only on the verified 1.03.1
layout. Prepare to Die Edition is not supported. The backend's
[feature inventory and limits](crates/games/ds1/FEATURE_PARITY.md)
also describes boss approach and phase constraints; a warp does not complete an
encounter's prerequisites.

Its native workspace includes player stats, locked-target health and poise, items
with validated quantities, upgrades and infusions, boss and area travel, menus,
event shortcuts, noclip and debug drawing. Utility includes two saved-position
slots, which last until the next attachment and can restore across maps.
Noclip uses normal movement, Space to rise and Left Ctrl to descend.

Every game has event logging (Events → Event log) with duplicate display,
flag filtering, exclusion, clear and export. The history is kept per game in
`data.sqlite` (the newest 50,000 events), so it survives detaching and
restarts; the list scrolls through all of it and the search box filters it.

Utility's openable menus include **Level Up**, **Attunement**, **Weapon Upgrade**,
**Armor Upgrade**, **Bonfire Menu**, bottomless box and feed, with a separate merchant
selector. Item spawning has nine categories, quantity/upgrade/infusion validation,
and serial category spawning with progress and cancellation. Weapons spawn one
each; other category items use their catalog stack sizes.

Saved-position slots optionally capture HP and stamina. Restore includes those
values only if **Include HP and stamina in position slots** was enabled both when
saving and when restoring.
Utility's **Skin color** recolors your character's body: a color from the picker,
or a new random one for every loading screen, limited to chosen hues, to vivid
colors or to a list of your own. The game builds the skin while loading, so a new
color shows after the next loading screen, death or quitout; **Reload area** loads
the area again where you stand. The game saves the color with the
character, so stay offline with it. veyveytool notes each character's own color
before the first change (`darksouls1-skin-originals.toml`). Turn off random
colors to keep the color on screen. **Original** stops random changes and
restores the saved color on the next load. If the character was already
recolored, only the color from before your first change here can be restored.

Heal over time restores 3.3% of maximum HP every 64 ms, rounded down. New-game
options can grant a selected weapon (see [Startup spawn](#startup-spawn)) and
set NG to 7 once the new character is ready. Selected character flags are reapplied after loading; All No Damage waits
until the game is ready, travel turns noclip off, and Disable Events clears on
unload.

DS1 global shortcuts use the resident workspace when it is open. Select the game,
attach to its process, and copy an action from the command palette. All 23
SilkySouls hotkey actions have templates. Settings also provides editable DS1
combinations with confirm/cancel, duplicate replacement and persistence. **Apply
to Niri** explicitly adds one managed include and keeps the original configuration
as a backup; **Remove Niri include** removes only that include. Existing compositor
bindings take precedence. Reapply after editing combinations. Export writes
`~/.config/veyveytool/darksouls1-niri-export.kdl` without changing active bindings.
Other desktop shortcut managers can use the copyable `command run` templates.

```nu
veyveytool command run --game dsr save-position
veyveytool command run --game dsr restore-position
veyveytool command run --game dsr animation-speed-toggle
veyveytool command run --game dsr animation-speed-increase
veyveytool command run --game dsr target-speed-decrease
veyveytool command run --game dsr warp-selected
veyveytool command run --game dsr heal-over-time-toggle
veyveytool command run --game dsr target-hp-percent 25
veyveytool command run --game dsr skin-color ff00ff
veyveytool command run --game dsr skin-color original
veyveytool command run --game dsr skin-color-randomize
veyveytool command run --game dsr skin-color-random-toggle
veyveytool command run --game dsr skin-color-reload
```

The resident worker serializes shortcut actions with UI polling. Position slots,
desired speed, healing, target options, and the currently selected travel point
share that worker's session. Animation speed steps are 0.25, bounded to 0–10 for
the player and 0–5 for targets. Utility controls whether global command hotkeys
are enabled; manual UI controls remain available. Without a resident, stateless
registered commands can attach once and exit. Stateful actions require an attached
workspace. `--pid` selects among multiple attached workspaces.

Managed Niri bindings use `command shortcut`, which dispatches only while the
Steam DSR window is foreground and requires the attached resident. Turning off
global hotkeys blocks dispatch immediately; manual UI controls continue working.
The Niri floating preference takes effect with **Apply to Niri**, moving this
workspace and its popouts above a windowed, tiled game. It does not put windows
above a fullscreen game or other floating windows. Reapplying with the preference
off returns this application's windows to the tiled layout. DS1 main-window size
and maximization, plus detached pane sizes/layouts, persist; Wayland owns absolute
placement. On Niri, the resistance popout uses a native layer-shell overlay at
the top-right of the display and includes health, poise, recovery and status
meters. Dock it using its header button to return it to the workspace.
In Target activity, left-click an Act to repeat it or right-click to give it a
name. Names persist per enemy battle goal and Act number; save an empty name to
restore the default label. Naming an Act does not change its game identifier.

A dead endpoint or lost response never triggers independent attachment or an
automatic mutation retry. An error reports the endpoint to recover, or asks you
to inspect the game when a command's outcome is unknown. Endpoints are
Unix-domain sockets (named pipes on Windows) that only your user can open, plus a
per-workspace token in a private descriptor; both are removed when the workspace
closes.

## Updates

What changed is in [`CHANGELOG.md`](CHANGELOG.md).

Settings → **Updates** shows the version and commit this build came from.
Updates come from one of three places (saved in `update.toml`, also set with
`veyveytool update config --mode release|source|binary`):

- **Releases** (the default for downloaded binaries): downloads the newest
  [release](https://github.com/0xveya/veyveytool/releases) for your system,
  checks it against the release's `SHA256SUMS` and replaces the binary. While
  the repository is private this needs a GitHub login that can read it, from
  `gh auth login` or git's stored credentials.
- **Source** (the default for builds from a checkout): lists the commits and
  changelog since this build, using your own git credentials, and builds the
  newest one in a temporary folder, or in a configured **Repo folder** that
  keeps `target/` for faster builds. A build made from unpushed work reports
  itself as diverged instead of offering a downgrade.
- **Binary**: takes a local binary, a folder containing `veyveytool`, or an
  HTTP(S) URL.

The replaced binary stays as `veyveytool.old`, **Restart** opens the new
version, and a failed update leaves the installed binary untouched.

Turn on **Auto-update and restart** to check at startup and hourly and install
updates in the background. **Test update** (`veyveytool update test`) probes
permissions, access to the chosen source and swapping files in temporary
folders without installing, and **Copy diagnostics** copies a
credential-sanitized troubleshooting report. From the CLI:
`veyveytool update check | install | test | config`.

## License

veyveytool is free software under the GNU General Public License, version 3 or
(at your option) any later version; see [`LICENSE`](LICENSE). Its game crates are
rebuilt from the GPL-3.0 gubtool fork, and several readers port GPL-3.0 code (see Credits).
Bundled third-party data keeps its own compatible license: BinderKeys' keys and
filename lists (Apache-2.0, `crates/unpacker/data/binder-keys`). Enemy names
come from the gubtool fork (Elden Ring, Dark Souls II) or tables written for
this project (Dark Souls, Dark Souls III bosses); Paramdex's unlicensed row
names were removed. Rust dependencies are MIT, Apache-2.0, BSD, ISC, Zlib,
Unicode, MPL-2.0 or dual-licensed with one of them.

**Not yet cleared:** the map packs in `data/maps` (Map tab) were captured from
[DS Map](https://dsmap.link/), which publishes no license, with localized
names from Fandom wikis (CC BY-SA 3.0, not GPL-compatible). They are research
data, not covered by this project's license, and need replacing with native
game data (the DS1/DS2 MSB placements already extracted are) before the
binary is redistributed.

## Credits

Code ported or adapted (GPL-3.0 unless noted):

| Project | Used for |
|---|---|
| [gubtool](https://github.com/scolopendraa/gubtool) via [gubtool-fork](https://github.com/0xveya/gubtool-fork) | Game crates in `crates/games` (rebuilt in-repo), practice commands, travel catalogs, Dark Souls II and Elden Ring enemy names (`crates/core`, `crates/inspector/data`) |
| [TarnishedTool](https://github.com/borgCode/TarnishedTool) (MIT, Shilkey/borgCode) | Elden Ring practice controls in `crates/games/er`: signatures, offsets and hook logic (debug draws, target and boss hooks, rune/drop/shop patches); UI reference for panels such as the poise tracker |
| [SilkySouls](https://github.com/borgCode/SilkySouls) (MIT, Shilkey/borgCode) | DSR practice tools in `crates/games/ds1`: act repetition hooks, the 23 global hotkey actions |
| [DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget) | DSR memory layout references (`crates/games/ds1`) |
| [DSSkinColorRandomizer](https://github.com/goofball564/DSSkinColorRandomizer) (no license declared, goofball564), from AndrovT's Color Picker | DSR skin colors: the data offset, hue ranges and AndrovT's color model, reduced to one matrix (`crates/games/ds1/src/skin.rs`, `crates/core/src/ds1_skin.rs`) |
| [fromsoftware-rs](https://github.com/vswarte/fromsoftware-rs) (no license declared) | Class layout reconstructions referenced by the game crates |
| [Nuxe](https://github.com/JKAnderson/Nuxe) and the [nuxe fork](https://github.com/0xveya/Nuxe) | `crates/unpacker` is a Rust port |
| [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) | BND/DCX, FLVER2, TPF, PARAM, MATBIN layouts and regulation keys |
| [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) | Havok tagfile/packfile readers and spline decompression (`crates/havok`), morpheme NMB/NSA readers (`crates/morpheme`), the ESD layout (`crates/esd`) |
| [@cccode/fxr](https://github.com/EvenTorset/fxr) (Unlicense, EvenTorset) | The FXR layout, action schema and property semantics (`crates/fxr`) |
| [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio) | TAE event meanings, skinning and dummy poly rules, the hitbox pipeline and param offsets |
| [SoulSplitter](https://github.com/FrankvdStam/SoulSplitter) | DSR boss death flags (cross-checked) |

References and data:

| Project | Used for |
|---|---|
| [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0) | Archive keys and filename dictionaries (bundled), originally from UXM |
| [DSLuaDecompiler](https://github.com/ElaDiDu/DSLuaDecompiler) (MIT) | Reference for the Lua 5.0 decompiler (no code copied) |
| [bawa](https://github.com/sarowish/bawa) (MIT) | `bawa-core`, the save library behind the Saves tab, and its keys |
| [SoulsSpeedruns Save Organizer](https://github.com/Kahmul/SoulsSpeedruns-Save-Organizer), [Sekiro Save Organizer](https://github.com/Asiern/Sekiro-Save-Organizer) | Where they keep their saves and settings, for importing (no code copied) |
| [LiveSplit](https://github.com/LiveSplit/LiveSplit), [HitCounterManager](https://github.com/topeterk/HitCounterManager) | Their split files, for importing (no code copied) |
| [nucleo](https://github.com/helix-editor/nucleo) (MPL-2.0) | Fuzzy matching in the pickers |
| [DS Map](https://dsmap.link/), Fandom wikis, [noclip.website](https://noclip.website/) | Map schematics, place names and coordinate spot checks (see License) |
| [MapGenie](https://mapgenie.io/), [Fextralife](https://darksouls.wiki.fextralife.com/Maps) | Referenced only; no markers or images bundled |
| [Smithbox](https://github.com/vawser/Smithbox) | Independent spot checks of map data; character, map, object, part and event flag names (`crates/names`, GPL-3.0) |
| [texture2ddecoder](https://crates.io/crates/texture2ddecoder), [oozextract](https://crates.io/crates/oozextract), [ruzstd](https://crates.io/crates/ruzstd), [zlib-rs](https://crates.io/crates/zlib-rs) | BC6H/BC7 textures, Oodle Kraken, Zstandard, SIMD deflate (MIT/Apache-2.0) |
| [allocator-api2](https://crates.io/crates/allocator-api2), [hashbrown](https://crates.io/crates/hashbrown), [memchr](https://crates.io/crates/memchr), [rayon](https://crates.io/crates/rayon), [glam](https://crates.io/crates/glam) | Stable custom allocators, arena maps, SIMD byte scanning, data parallelism, SIMD math (MIT/Apache-2.0) |
| [ESDLang](https://github.com/thefifthmatt/ESDLang) | ESD bytecode opcode reference (`crates/esd`) |
| [hudhook](https://github.com/veeenu/hudhook), [Dear ImGui](https://github.com/ocornut/imgui) / [imgui-rs](https://github.com/imgui-rs/imgui-rs) | In-game DX11/DX12 swap-chain hooks and background draw list (`crates/overlay-dll`, MIT) |

FromSoftware owns the games and their data; veyveytool reads installed copies
and ships no game files.
