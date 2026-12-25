# veyveytool-runs

A run is a name and an ordered list of splits. Saves are paired with its splits
in the Saves tab, so the ones for a hitless attempt can be loaded in route
order. Runs are stored in `data.sqlite`; what a save is paired with is in the
save's own metadata, see [veyveytool-saves](../saves/).

Runs and splits have keys that never change, so renaming or reordering them
keeps the saves paired. `Run::edit` takes the whole list as text, one split per
line, and finds out which line is which split.

`import` reads the names and their order, and nothing else, from:

| Format | From |
|---|---|
| `.lss` | [LiveSplit](https://livesplit.org) splits. The markers of subsplits are left out |
| `.xml` | [HitCounterManager](https://github.com/topeterk/HitCounterManager), every profile in its settings |
| Any other text | One split per line |

Files are only read, never written.

`Run::code` packs a run into a text to paste somewhere, `vey1:run:…`. It has
the names, areas, games, event flags, and links to bosses, places and items.
Notes come along only if asked for, and saves, workspaces, own notes and hits
never do. Whoever adds it gets new keys.
