# <img src="assets/app-icon-256.png" alt="" width="48" align="top"> veyveytool

> [!CAUTION]
> This project is fully vibe coded. AI agents wrote the code, the tests and this README.

**veyveytool** is a practice tool and save organizer for Souls games, for Windows and Linux.

![Malenia's AI as a flowchart, one of her attacks in 3D with its hitboxes and timing, workspaces for a boss, a run and Stormveil Castle, a save for every split of a run, a hit in Elden Ring that is counted in the game, in the OBS overlay and in the app, and the panel over the game](assets/demo.webp)

## Features

- No death, noclip, game speed, warps, stats, items and weapons.
- Repeat a boss's attack, and set its health.
- See which attacks a boss can pick from where you stand, with its AI, animations and hitboxes.
- Record boss fights in Elden Ring, and see how every attempt went, what hits you,
  how to avoid it and when to hit back.
- Save organizer that shares its library with [bawa](https://github.com/sarowish/bawa).
- Hit counter that counts hits, splits and attempts by itself, with an overlay for OBS.
- A panel in the game for practice options, saves and hits, so one monitor is enough.
- Start your games with your own options, attached and without the logos.
- Import from other save organizers, hit counters and practice tools.
- 2D maps, and a 3D view of the game's levels.
- Free camera with saved spots and paths.
- Notes, with Vim's keys and Lua mappings if you like, and layouts you can build yourself.
- Themes, light and dark, with every color yours to change.
- Controls as cards, switches, checkboxes or buttons, or in a look you make yourself.
- Pages you arrange yourself, control by control, with those of other pages too.
- 7TV emotes as icons for saves, folders, profiles, workspaces and runs.
- Global hotkeys for keyboard and controller.

| Game | Practice | Saves | Hit counter | Bosses | 3D map | Free camera |
| --- | :---: | :---: | :---: | :---: | :---: | :---: |
| Dark Souls Remastered | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ |
| Dark Souls II: SotFS | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ |
| Dark Souls III | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ |
| Elden Ring | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ | ✔️ |
| Sekiro | ❌ | ✔️ | by hand | ❌ | ❌ | ❌ |
| Bloodborne (shadPS4) | not done | ❌ | by hand | ❌ | ❌ | ❌ |

Tested in Dark Souls Remastered 1.03.1, Dark Souls II: SotFS 1.03, Dark Souls III 1.15.2 and Elden Ring 1.17.2.
Older versions are supported too, but are mostly untested.

> [!WARNING]
> Only use it offline. It changes the running game, which can get you banned.

## Installation

### Windows

Download and run [the setup](https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-windows-x86_64.exe).
It isn't signed, so if Windows blocks it, click `More info`, then `Run anyway`.

### Linux

```sh
curl -fLO https://github.com/0xveya/veyveytool/releases/latest/download/veyveytool-setup-linux-x86_64
chmod +x veyveytool-setup-linux-x86_64
./veyveytool-setup-linux-x86_64
```

### Arch Linux

```sh
mkdir -p veyveytool && cd veyveytool
curl -fLO https://github.com/0xveya/veyveytool/releases/latest/download/PKGBUILD
makepkg -si
```

### Prebuilt binaries

The [releases page](https://github.com/0xveya/veyveytool/releases) also has the app as a single file that needs no setup.

### From source

See [BUILDING.md](BUILDING.md).

## Usage

Start your game, then veyveytool, or let veyveytool [start it](#start-games).
Press `Ctrl+K` to search everything.
Start with `@` for games, `#` for bosses, checkpoints and items, or `>` for
commands. In a list with several games, `@ds3` or `@elden` shows only that one.

| Key | Action |
| --- | --- |
| `Ctrl+K` | Search commands, games and settings |
| `Ctrl+P` | Switch workspace |
| `Ctrl+F` or `/` | Search the page |
| `Ctrl+1` to `Ctrl+9` | Open a page of Practice |
| `Ctrl+B` | Hide the sidebar |
| `Ctrl+Space` | Maximize a pane |
| `Ctrl+Shift+O` | Move a pane to its own window, or back |
| `Ctrl+O` / `Ctrl+I` | Go back / forward |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Change the size of everything |
| `Ctrl+,` | Open settings |

To update, open `Settings`, then `Updates`. On Arch, run the install commands again.

### Start games

`Start` at the top starts the game and attaches when it's ready. Home has your
installed games as tiles, and Ctrl+K starts them as well. Steam should be
running, for your saves and your controller.

The arrow next to `Start` has the options, which are remembered for each game:
skip the logos, open a workspace, and on Linux MangoHud, GameMode, gamescope, HDR
and the Proton version. Your launch options in Steam aren't changed, and only
used if you switch them on there. Elden Ring starts offline without Easy
Anti-Cheat; with it, veyveytool never attaches.

`veyveytool launch er` does the same from the command line, with `--stop` and
`--restart`, and `veyveytool launch --list` shows what's installed.

### Play with mods

1. Click the arrow next to `Start` and open the list next to `Mods`.
2. Pick a mod. Those next to the game, in your Downloads and in a `Mods` folder
   in your home folder are already in the list; for any other, `Choose folder…`
   or drop it onto the window.
3. Press `Start`.

![On the left the list of mods under Start, on the right the picked one: three mods in their order, a note that some change the same files, and the switch for the own save file](assets/mods.webp)

**Which folder?** The one you got when you unpacked the download, or the `.zip`
itself. veyveytool looks for the mod inside: folders like `parts`, `chr` or `msg`,
a `regulation.bin`, a `mod` folder, a folder made for ModEngine 2 or me3, or just
a DLL. If there's no mod in it, it says so. `.rar` and `.7z` files have to be
unpacked first. Nothing is copied into the game's folder.

**Several mods.** Put their folders into one folder and pick that. Each mod gets a
switch, and you can drag them into another order: if two mods change the same
file, the upper one wins, and the list tells which files that are.

**Your save.** A game with mods gets its own save file, so your normal save stays as
it is. It starts as a copy of your normal save, which means your characters are
there, and from then on both go their own ways. With `Own save file` off, the game
uses your normal save. The new file lies next to the old one and starts with `vt-`.

**Without mods again.** Pick `None` in the list. The mod stays in the list, and so
does its save.

| Game | Changed files | DLL mods |
| --- | --- | --- |
| Elden Ring | yes | yes |
| Dark Souls III | yes | yes |
| Dark Souls Remastered | yes | yes |
| Dark Souls II: Scholar of the First Sin | no | yes |

Good to know:

- Elden Ring with mods starts without Easy Anti-Cheat, which keeps it offline.
- The Dark Souls games have nothing that keeps them offline, and mods online can get
  you banned. Put Steam in offline mode first (`Steam` → `Go Offline…`); veyveytool
  warns if it isn't.
- Seamless Co-op is started with its own launcher, and veyveytool doesn't attach to
  it.
- A mod made for another version of the game can crash it. veyveytool warns if its
  `regulation.bin` is from another version.
- Custom sounds for Elden Ring (an `sd` folder) aren't loaded yet; the rest of such a
  mod is.
- Sekiro, Armored Core VI and Nightreign should work like Elden Ring, but weren't
  tested.

`veyveytool launch er --mods ~/Downloads/MyMod` starts with a mod from the command
line, `--vanilla` without one, and `veyveytool launch --list-mods` shows what's
there.

### Unpack game files

Open **Unpack** and pick a game at the top, or `Open folder…` for a mod and
`Open file…` for a single archive. Type a name or a pattern such as `chr/*.dcx`
to find files, and unfold an archive to see what's inside. The main button
unpacks what you found or ticked into the output folder: textures as PNG or DDS,
scripts as readable Lua, texts as JSON and params as CSV or TOML.

Edit what you like, press **Repack**, and you get the game's file back, with
everything you didn't touch exactly as it was.

Without a search the main button unpacks the whole game: it writes what's
missing in the output folder or differs, and extra files stay in place. The
game's own folder is never touched.

The standalone [veyveytool-unpack](crates/unpacker/README.md) download runs
the same commands as `veyveytool unpack` without the desktop app.

### Replace textures

Open **Unpack**, pick a texture and choose `Edit as PNG`. Save the picture in your
editor and it's in the game at the next start. A PNG, JPG, TGA or DDS you already
have can be dropped onto the page: it's matched by its name, so `Title (1).png` and
`Title_edited.png` find `Title`. If several textures have that name, or none, pick the
one you mean. Any size works.

**My textures**, in the ⋮ menu and the launch window, lists what you replaced, to
switch off, edit, remove or export as a mod folder. They load on top of the mods you
picked and follow the same rules as [mods](#play-with-mods). The game's folder stays
untouched. Dark Souls II can't load them yet, only export them.

`veyveytool textures replace dsr Title_edited.png` does the same from the command
line.

### The panel in the game

Press `Right Shift` in the game to open and close it. There's nothing to set up;
Settings → Game panel changes the key. With the mouse, the keyboard or a gamepad
you switch practice options, load saves and count hits. Type in Saves to search
them. Drag a window by its title; `Arrange` in the Overlay window moves what
stays over the game.

If the panel looks blurry, check the resolution in the game's graphics settings:
when it's lower than your monitor's, the whole picture is scaled up and the panel
with it.

### Which cheats are on

The game can show a small code in its bottom right corner that says which cheats
are on. It's off until you switch on `Code of what is on` in Settings → Game
panel, or for one game in the Overlay window of the panel (`Right Shift`). The
code stays there when you close the app. While the app is attached, it also says
which viewers, like the poise viewer, are in view, in the background or
minimized.

![Dark Souls Remastered with the code V1-ADhBe8wC7vzc in the bottom right corner](assets/status-code.webp)

To read a code, for example from someone else's screenshot, paste it into
`Ctrl+K` or run `veyveytool decode`:

```console
$ veyveytool decode V1-ADhBe8wC7vzc
Dark Souls Remastered
AI viewer  viewed
Infinite Stamina  on
No Death  on
Count hits  on
```

You can type it from the picture: it doesn't matter if you mix up I, l and 1 or
O and 0, and a code with another typo is refused. It only tells what was on at
that moment, and it doesn't prove that a screenshot is real.
[How the code is made](crates/status-code/README.md)

To see the names in the game, press `Right Shift` and switch on `List of what is
on` in the Overlay window. `Arrange` there moves it.

### Command line

```
Usage: veyveytool [OPTIONS]
       veyveytool <COMMAND>

Commands:
  decode    Read the code of what is on from a screenshot of a game
  open      Open the app
  launch    Start, stop, restart, or list installed games
  command   Run a practice command, for example from a desktop hotkey
  agent     Control a game from a script, with JSON output
  hotkeys   Use the global hotkeys without opening the app
  keybind   Change the shortcuts inside the app
  textures  Replace textures in a separate mod folder
  unpack    List and unpack a game's archives
  inspect   Show the AI, attacks and animations of an enemy
  saves     Organize save files, in the same library as bawa
  import    Import from other tools on this computer
  config    Settings in Lua, from init.lua in the configuration folder
  update    Check for updates and install them
  licenses  Print the licenses of everything veyveytool uses
  notes     List, export and import notes
  help      Print this message or the help of the given subcommand(s)
```

### Notes as Markdown

![Stormveil Castle note with attack and map links, three cards and a route checklist](assets/notes-cards.webp)

In Read and Live, put links such as `[[attack:3000]] [[video:1@1:23]]` on
their own line for cards. In a sentence, click a link to open it. Pictures
come from the app’s notes media folder. Drag attacks, places, saves or files
into the editor to insert a link at the caret. Dropped pictures are copied
into the media folder. Videos play from their original location. Click a
`- [ ]` or `- [x]` checkbox in Read or Live to update the Markdown.

A `.md` holds the notes in one file. A `.veynote` is a zip with the same
Markdown and its pictures. Unzip it to open the folder in Obsidian.
Video links keep their starting time. Local videos stay on your computer.

![Import notes preview showing one new, one changed, one same and two conflicting notes, with Keep mine, Take theirs and Keep both choices over a run imported from Markdown headings](assets/notes-md.webp)

```sh
veyveytool notes export all.veynote
veyveytool notes export --game er --boss c2130 margit.md
veyveytool notes export --run "Any%" route.md
veyveytool notes export --template blank.md
veyveytool notes import route.md --dry-run
veyveytool notes import route.md --apply --choose both
veyveytool notes undo
```

You can also select `--note ID`, `--workspace ID`, `--maps` or a whole
`--game`. Save annotations travel as workspace notes. A plain Markdown
file becomes a workspace note, one per file in a folder. To write a run
from scratch, use `#` for the run, `##` for groups and `###` for splits,
then import it with `--run --game er`. Without groups, use `##` for splits.
In exported files, keep the comments that identify notes and splits.

Import previews changes by default, including for old JSON bundles.
With `--apply`, `--choose mine` adds only new notes, `theirs` replaces
matching ones and `both` adds copies. Undo stops if you edited an
imported note since.

## Data

Notes, layouts and settings are in these folders:

| Platform | Settings | Notes and layouts |
| --- | --- | --- |
| Linux | `~/.config/veyveytool` | `~/.local/share/veyveytool` |
| Windows | `%APPDATA%\veyveytool` | `%APPDATA%\veyveytool` |

### Settings in Lua

Settings are TOML files, which the app writes. An `init.lua` in the same folder
is read after them and wins:

```lua
local vt = veyveytool

vt.appearance.theme = "Nord"
vt.hits.apart_ms = 2000        -- `apart-ms` in hits.toml
vt.hits_look.colors.hit = "#ff5555"
table.insert(vt.sidebar.hidden, "map")

vt.themes["Blood Moon"] = { base = "Rose", colors = { accent = "#c0392b" } }
vt.workspaces.Malenia = {
    game = "elden-ring",
    panes = { { "player/stats", "notes" }, { "target/target-health" } },
    widths = { 60, 40 },
}
vt.home.workspaces["elden-ring"] = "Malenia"

vim.keymap.set("i", "jk", "<Esc>") -- in notes, as in Neovim

vt.keymap.set("<C-S-e>", "saves next") -- what a hotkey can do
vt.keymap.set("<C-S-t>", function()
    vt.appearance.theme = vt.appearance.theme == "Nord" and "Blood Moon" or "Nord"
end, { desc = "Other theme" })
vt.hotkey.set("<C-A-F9>", "saves next") -- also while a game has the focus
vt.palette.add("Start over", "hits reset")
vt.on("split", function(e) vt.notify(e.split .. ": " .. e.hits) end)
```

Every file is there by its name, with `_` for `-`. The app never writes what's
set here into the TOML files, and reads `init.lua` again when it's saved. What
a function sets counts until then. Functions wait for `attach`, `detach`,
`split` and `theme`, and `veyveytool command list` has the commands. Themes and
workspaces stand in for yours with the same name, which stay as they are.

Settings → General makes a file with every setting in it, and types for
lua-language-server next to it. Copy there and `veyveytool config export` write
the settings you changed as an `init.lua`, with your themes and workspaces.
`veyveytool config` also has `types` and `check`.

## Limits

- Bloodborne isn't done and hasn't been tested yet.
- The original Dark Souls and Sekiro have no practice tools.
- Boss fights can only be recorded in Elden Ring 1.17.2.
- On Linux, global hotkeys work on niri, Hyprland, GNOME and KDE Plasma.
- The Windows setup isn't signed.

## Planned

1. A better UI.
2. The rest of the main features.
3. Bloodborne, finished and tested.
4. Sekiro, Demon's Souls on RPCS3 and Nightreign.

## Methodology

This is 100% AI slop and I know it. But somehow it works, so I'll take it.

The rules the agents work by are in [AGENTS.md](AGENTS.md).

## Contributing

I don't care if you just slop it in as well, but please use a decent model.

- **Pull requests:** have your agent test its code in a real loop: `mise run lint`, `mise run test`, start the app, and try it in the game. If you don't plan to do that, don't bother and let me add it.
- **Ideas:** if you don't want to burn the tokens yourself, open a [feature request](https://github.com/0xveya/veyveytool/issues/new?template=feature.yml), or a pull request with a vague idea in a comment, and I'll add it.
- **Bugs:** click the error at the bottom of the window to copy its diagnostics, and paste them into a [bug report](https://github.com/0xveya/veyveytool/issues/new?template=bug.yml).

[BUILDING.md](BUILDING.md) has how to build it.

## Credits

Most of this exists because other people worked out these games first, above all
[TarnishedTool](https://github.com/borgCode/TarnishedTool), [SilkySouls](https://github.com/borgCode/SilkySouls),
[gubtool](https://github.com/scolopendraa/gubtool), [SoulsFormats](https://github.com/JKAnderson/SoulsFormats),
[Nuxe](https://github.com/JKAnderson/Nuxe) and [DSAnimStudio](https://github.com/Meowmaritus/DSAnimStudio).
[CREDITS.md](CREDITS.md) has everyone, and the licenses.

## License

[GPL-3.0-or-later](LICENSE). The games and their files belong to FromSoftware, and none of them are included.
