# veyveytool-practice-tools

Finds what other practice tools for the Souls games saved on this computer and
reads their hotkeys, what they switch on from the start and which values they keep over the game. It names the
veyveytool command or attach option for each, and lists what has none. Their
loadouts, sets of graces and positions come as they are, for the app's presets to read. It
only ever reads.

| Tool | Game | Where |
| --- | --- | --- |
| TarnishedTool | Elden Ring | `%APPDATA%\TarnishedTool\settings.txt` |
| SilkySouls, SilkySouls2, SilkySouls3 | Dark Souls Remastered, II, III | `%APPDATA%\SilkySouls…\settings.txt` or `.json` |
| ERTool, DS3Tool | Elden Ring, Dark Souls III | `ertool_hotkeys.txt` and `ds3tool_hotkeys.txt` in `%APPDATA%` or beside the tool |
| johndisandonato's practice tools | Elden Ring, Dark Souls III | `jdsd_er_practice_tool.toml` and `jdsd_dsiii_practice_tool.toml` beside the tool |
| DS2S META, DSR-Gadget | Dark Souls II, Remastered | `user.config` in `%LOCALAPPDATA%` |

Presets are beside the settings in `%APPDATA%`: `CustomLoadouts.json` and
`GracePresets.json` of TarnishedTool, `CustomLoadouts.csv` of SilkySouls2 and
SilkySouls3, `CustomWarps.json` of all three, and `builds.txt`,
`grace_profiles.txt` and `saved_positions.txt` of ERTool.

`find` looks in the folders it's given, so the same works for Windows and for
every Proton and Wine prefix. `read` takes a file or folder someone chose.

To add a tool, add it to `Tool`, a table of its actions to `actions.rs` and, if
none of the readers fits, one for its files. The app's tests check that every
command in the tables exists.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). The files'
formats and the names in them are from the tools' own sources; no code was
taken from them:

- [TarnishedTool](https://github.com/borgCode/TarnishedTool),
  [SilkySouls](https://github.com/borgCode/SilkySouls),
  [SilkySouls2](https://github.com/borgCode/SilkySouls2) and
  [SilkySouls3](https://github.com/borgCode/SilkySouls3) (MIT)
- [EldenRingTool](https://github.com/kh0nsu/EldenRingTool) and
  [DS3Tool](https://github.com/LankSSBM/DS3Tool) (no licence)
- [eldenring-practice-tool](https://github.com/veeenu/eldenring-practice-tool)
  and [darksoulsiii-practice-tool](https://github.com/veeenu/darksoulsiii-practice-tool)
  (AGPL-3.0)
- [DS2S-META](https://github.com/pseudostripy/DS2S-META) (MIT) and
  [DSR-Gadget](https://github.com/JKAnderson/DSR-Gadget) (GPL-3.0)
