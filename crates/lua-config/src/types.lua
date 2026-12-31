---@meta
-- What `veyveytool` has in init.lua. The app writes this file.

---A function, a command like "saves next", or another key.
---@alias veyveytool.does fun()|string

---@class veyveytool
---@field keymap veyveytool.keymap
---@field hotkey veyveytool.hotkey
---@field palette veyveytool.palette
---FIELDS
veyveytool = {}

---@type veyveytool
vt = veyveytool

---Vim's keys for notes, in the words Neovim has.
---@type any
vim = {}

---@class veyveytool.keymap
veyveytool.keymap = {}

---Lets a key of the app do something else.
---@param key string Like `<C-S-e>` or `Ctrl+Shift+E`.
---@param does veyveytool.does
---@param how? { desc?: string }
function veyveytool.keymap.set(key, does, how) end

---Takes away what a key does.
---@param key string
function veyveytool.keymap.del(key) end

---@class veyveytool.hotkey
veyveytool.hotkey = {}

---A key that works while a game has the focus, instead of what it did before.
---It counts in every game that has the command, or in some `games`.
---@param key string Like `<C-0>` or `Ctrl+0`, or "" with only a `pad`.
---@param command string Like "saves next".
---@param how? { games?: string[], pad?: string }
function veyveytool.hotkey.set(key, command, how) end

---Takes a global hotkey away.
---@param key string
function veyveytool.hotkey.del(key) end

---@class veyveytool.palette
veyveytool.palette = {}

---Adds a row to Ctrl+K.
---@param title string
---@param does veyveytool.does
---@param how? { detail?: string }
function veyveytool.palette.add(title, does, how) end

---Runs a function whenever something happens.
---@overload fun(event: "attach", run: fun(event: veyveytool.event.attach))
---@overload fun(event: "detach", run: fun(event: veyveytool.event.detach))
---@overload fun(event: "split", run: fun(event: veyveytool.event.split))
---@overload fun(event: "theme", run: fun(event: veyveytool.event.theme))
function veyveytool.on(event, run) end

---Runs a command that hotkeys have, like "saves next". Only in functions.
---@param command string
function veyveytool.cmd(command) end

---Shows a line in the app.
---@param ... any
function veyveytool.notify(...) end
