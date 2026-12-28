# veyveytool-statefight

The fight against a Dark Souls II boss, as the same `Tree` that
[`veyveytool-fight`](../fight/README.md) makes from the other games' scripts:
which attacks it picks, and how often, by its HP, where you stand around it and
how far away.

Dark Souls II's AI is an ezstate state machine, read by
[`veyveytool-esd`](../esd/README.md). Its states ask for distances and random
rolls, and attacks are commands with the number of the attack. `tree` plays the
machine through for every situation it tells apart. `Moves` ties those numbers
to the enemy's animations.

`chart(&esd, &moves)` reads each state group as a page of script decisions.
Block ranges identify the ESD state. Unrecognized queries keep the original
expression. The `check_esd_chart` example checks command guards, transition
order and target states for each ESD file passed to it.

Example: `states <ai.esd> <ids> [distance]`, where `ids` is a file with the
enemy's animation ids, one a line.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
