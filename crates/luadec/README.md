# veyveytool-luadec

A Lua 5.0 decompiler for FromSoftware AI scripts (Dark Souls / Remastered,
Dark Souls III, Elden Ring), written for this project with DSLuaDecompiler
(MIT) as a reference.

Each function becomes a control-flow `Graph` of blocks with reconstructed
statements (per-block symbolic execution; stripped scripts get `arg0…` and
register names), structured into pseudo-Lua with post-dominator analysis and
a goto fallback. Calls that queue attacks (`AddSubGoal(GOAL_…, life, 3000…)`,
attack helpers and parameter tables) are collected as `Attack`s.

Examples: `luadec <script.lua>`, `luabnd <luabnd>`.
