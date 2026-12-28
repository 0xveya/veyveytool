# veyveytool-statecode

Dark Souls II's enemy AI as code that reads like the Lua of the other games.
Its scripts are ezstate state machines, read by
[`veyveytool-esd`](../esd/README.md).

- `Code::new` turns every state group into a function: a state that is reached
  from one place is written there, loops are loops, short endings are repeated,
  and only what is left gets a label with a `goto`.
- Conditions are `and`, `or` and `not`, without the `!= 0` after a yes or no.
- `params` finds out which arguments a group gets and what the memory and the
  timers are used for; functions and commands are named by
  [`veyveytool-fight`](../fight/README.md). What isn't known keeps its number.
- `Code::text` is one function, `Code::whole` the script.

The tests run made-up state machines and their code side by side, with the same
answers to every question, and compare what both do.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
