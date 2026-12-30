# veyveytool-fight

The fight as a player sees it, from a decompiled battle script:

- `chart::Chart::from_lua` (or `Fight::chart`): pages in source order. Each
  branch keeps its original tests and both targets. Call `Weights::apply` on
  each block along a path and `odds` at the pick. Use `Weights::condition` after
  applying a block to see the random roll for that path. Unresolved weights stay
  unknown. `tie_signals` takes the inspector’s animation effects. For one move,
  `signals_for` uses the order of its animation events. The opener
  and phase indices point to candidate gates, not inferred game state.
  `Chart::inline_acts` links acts written inside Activate to their entry blocks.
- `Fight::odds`: act odds for a `Situation` (distance, angle, boss HP, AI
  memory, the size of the boss, how long ago things were, assumed flags), by
  running `Activate` over its control-flow graph with probabilities; random
  rolls narrow per branch, so chained roll checks are exact.
- `bands`, `plan`, `after_plan`, `follow_up`: odds by distance, what each act
  does (approach, attacks, combo odds), what runs after an act and which act
  follows when AI memory changes.
- `tree`: the whole fight as a move tree (states, HP phases, sides,
  distance ranges, acts with weights, what follows each act), built by
  sweeping HP, angle and distance and merging situations that pick the same
  acts. Openers are skipped through the memory they set; phases kept as
  special effects become states; HP and distance cut-offs are bisected to
  the script's exact values. `zones(act)` lists where an act can be picked
  (distance and angle spans with their odds) for the ground overlay.
- `combo`: Interrupt follow-ups when an act's watched effect appears (the
  tree lists them per state, by distance, chained).
- `timers`: the script's timers that an act sets, and for how long.
- `flowchart`: any function rewritten in plain English for the Script view.

Reads Common_Battle_Activate tables, older scripts that roll and call
their act functions directly (Dark Souls' Gwyn) and the oldest, which pick
acts inline (`if fate <= Act01Per + Act02Per then <attacks>`, Sif). Examples:
`fight <script.lua>`, `tree <luabnd> [file filter]`.

The `check_chart` example expands every grouped branch and verifies the original
statements and both edges before emitting JSON lines. Pass Lua chunks or binders.
Set `ALL_LUA=1` to include support scripts, `SAMPLES=32` for deterministic
`Fight::odds` comparisons and `STARTED` to an animation-effects JSON file.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Move-tree
and act-odds verification drew inspiration from ElaDiDu's Radagon boss chart
and builds on `veyveytool-luadec` and `veyveytool-esd`.
