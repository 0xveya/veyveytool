# veyveytool-hits

Counts hits per split of a run from [veyveytool-runs](../runs/), and keeps what
a runner compares with: the attempts, the best one, the shortest time of every
split and the farthest one reached without a hit.

A `Board` holds one `Tally` per run. Everything that is counted goes through
`Board::apply` as a `Step`, whether it was a key, a button or the game, and can
be undone. Tallies name splits by their keys, so a run can be edited in the
middle of an attempt.

`Watcher` turns what the attached game reports into steps: hits, event flags
that end a split, new games and the time played. It's told what it sees and
never touches a game itself.
