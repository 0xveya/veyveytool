# veyveytool-folders

The user's folders for settings, data, state and caches, as everything in
veyveytool looks them up. With `VEYVEYTOOL_HOME` they are all in that folder
instead, so a second veyveytool never touches the settings and data of the
first. `veyveytool dev` sets it.

| | Linux | Windows | In a home |
|---|---|---|---|
| `config_dir` | `~/.config` | `%APPDATA%` | `config` |
| `data_dir` | `~/.local/share` | `%APPDATA%` | `data` |
| `data_local_dir` | `~/.local/share` | `%LOCALAPPDATA%` | `data` |
| `state_dir` | `~/.local/state` | `%APPDATA%` | `state` |
| `cache_dir` | `~/.cache` | `%LOCALAPPDATA%` | `cache` |

On Windows a home has the folders `roaming` and `local` instead, as programs
expect settings and data in the same one there.

Clippy refuses `dirs::config_dir` and the like elsewhere (`clippy.toml`). Code
that means the folders of other programs says so with `#[allow]`.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
