# veyveytool-labels

Portable names for AI symbols. A label is keyed by game, script, optional
function, kind (memory slot, timer, flag, function, state group, state, local,
global, goal, attack) and the raw name, so it doesn't depend on install paths
or on how a view prints the symbol.

- `Book`: the label store, with versioned JSON for saving and for the notes
  bundle export, and `merge` for imports (conflicting names are reported, not
  overwritten).
- Token-safe substitution: renaming `f5900` or a Lua local only replaces whole
  identifiers, never inside strings, comments or longer names, and
  function-local names apply only inside that function (`render_lua` with its scope).

The inspector uses it for "Rename…" on any AI symbol in the flowcharts and
code views; names travel with exported notes.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). ESD
state-machine naming conventions (`x0`/`x1`, `f*`) follow
[ESDLang](https://github.com/thefifthmatt/ESDLang).
