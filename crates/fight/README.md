# veyveytool-fight

The fight as a player sees it, from a decompiled battle script:

- `Fight::odds`: act odds for a `Situation` (distance, angle, boss HP, AI
  memory, assumed flags), by running `Activate` over its control-flow graph
  with probabilities; random rolls narrow per branch, so chained roll checks
  are exact.
- `bands`, `plan`, `after_plan`, `follow_up`: odds by distance, what each act
  does (approach, attacks, combo odds), what runs after an act and which act
  follows when AI memory changes.
- `flowchart`: any function rewritten in plain English for the flowchart.

Example: `fight <script.lua>`.
