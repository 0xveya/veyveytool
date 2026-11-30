# veyveytool

A GPUI desktop workspace for offline Souls practice. The UI-independent APIs live in
[veyveytool-core](crates/core/README.md), including game actions, catalogs, search,
workspace state, and persisted settings. A fork can replace the UI while reusing that crate.

Build with mise and GCC. Cargo fetches the pinned
[gubtool-fork](https://github.com/0xveya/gubtool-fork) revision over SSH using your
existing GitHub SSH authentication.

```nu
mise run run -- open --game elden-ring --feature travel
```

The Practice header shows the selected game and whether Gubtool is attached.
Use the game picker and **Scan** to find a running process. Open **Home** to
pin or reorder features, or use **Pin feature** on a feature page. The first
nine sidebar pins have **Ctrl+1** through **Ctrl+9** shortcuts. Hold **Ctrl**
or **Alt** to see available bindings.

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
panes. Drag the six-dot grip or header label to move a pane beside, above,
or below another pane. The pane follows the pointer, and an outlined slot
previews its destination. Release to place it. Control groups and target monitors use the same layout
controls. Arrangements are saved per game and section and restored when the app
reopens. **Reset layout** restores the section default.

The target health, poise tracker, and activity panels have a pop-out icon.
Every pane can also be detached by dragging its header outside the window.
Press **Escape** to cancel a drag. Detached panes keep their original game and
feature context while you use other sections. Close a detached window or use
its dock icon to return it to the workspace.

Pane arrangements and detached windows are restored on restart. Window
placement depends on the compositor; sizes are saved. Closing the main window
closes the detached windows too.

**Ctrl+,** opens Settings, including from a focused input. Settings has appearance controls and a shortcut reference.
Use **Ctrl+F6** and **Ctrl+Shift+F6** to focus the next or previous Practice pane. Hold **Ctrl** to see the pane shortcut hint. Arrow and page keys scroll the focused pane when an input is not consuming them.

## Global hotkeys

Build with `mise run build`. Point your desktop shortcut manager at the absolute
path to the built `veyveytool` binary and pass the command arguments. These
commands run once and exit without opening a window. To use copied command
templates as written, install the binary on your PATH with
`mise exec -- cargo install --path . --locked`.

```nu
veyveytool command list --game elden-ring
veyveytool command run --game elden-ring no-death toggle
veyveytool command run --game dark-souls-2 --pid 1234 no-death on
```

Use `--pid` if more than one matching instance is running. Replace `VALUE` in
copied templates with the value shown by the command catalog. Quote arguments
that contain spaces. Use `veyveytool keybind list` for shortcuts inside the GUI.

## Gubtool tools

Practice supports Dark Souls Remastered, Dark Souls II, Dark Souls III, Bloodborne via shadPS4, and
Elden Ring. The native workspace includes the gameplay sections, attach
options where supported, and process diagnostics. Open **Gubtool terminal
tools** in the palette or run `veyveytool tui` for the upstream terminal
interface with its memory editor and other terminal tools.

Saves is an inactive placeholder.

Use **Esc** in Settings to return to the previous page. **Ctrl+O** and **Ctrl+I** move backward and forward through visited pages and Practice features; **Ctrl+Shift+K** fuzzy-searches this session's jump history.

Practice tabs have fixed **Alt+Shift+1–9** shortcuts in their displayed order: Player, Target, Travel, Items, Events, Utility, Attach options, Diagnostics, Help. Hold **Alt+Shift** to show them on the tabs. Sidebar pin shortcuts remain **Ctrl+1–9**.

Jumps briefly flash the destination border. Navigation history remembers the last focused field, so jumping from a Health input to Travel and back restores that input and its draft. **Ctrl+K** also finds individual controls (including HP) and Settings sections; selecting a Settings section scrolls to it.

Dark Souls Remastered uses `--game dark-souls-1` (`dsr` is also accepted).
Its native workspace includes player stats, locked-target health and poise, items
with validated quantities, upgrades and infusions, boss and area travel, menus,
event shortcuts, noclip and debug drawing. Utility includes two saved-position
slots, which last until the next attachment and can restore across maps.
Noclip uses normal movement, Space to rise and Left Ctrl to descend. DS1 has
no event logger or upstream TUI screen. Prepare to Die Edition is not supported.
