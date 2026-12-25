# veyveytool-fights

Recorded boss fights, without any game or window code: what happened in them,
where everyone was, and what can be learned from them. Boss stats and
`veyveytool agent fight` show what it works out.

- **Recording (`recorder`, `record`, `movement`)**: turns what a game shows
  frame by frame into the events of an attempt, and into a file with everyone's
  position that only grows, so whatever was written before a crash stays
  readable.
- **Results (`attempt`)**: when an attempt begins and ends, and how it went.
  They are worked out from what was noted, so another rule gives another result
  for the same attempt, however old it is.
- **The boss (`uses`, `attacks`, `openings`, `health`)**: every use of an act,
  which part of an attack hit, missed or was avoided, how long the opening after
  it is, and how much health all bosses of a fight had left.
- **The player (`player`, `punishes`, `rules`)**: what the player did at any
  moment, what they landed after each attack, and which rules of a category they
  broke.
- **Numbers (`lengths`, `share`)**: how long something usually lasts when some
  of it was cut short, and how sure a share of a few uses is.

[`veyveytool-er`](../games/er/README.md) reads the game,
[`veyveytool-core`](../core/README.md) records, and
[`veyveytool-storage`](../storage/README.md) keeps the attempts.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
