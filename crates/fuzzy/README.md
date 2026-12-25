# veyveytool-fuzzy

Ranks the rows of a picker by a typed query, with
[nucleo](https://github.com/helix-editor/nucleo), the matcher
[bawa](https://github.com/sarowish/bawa)'s fuzzy finder uses. The same query
finds the same saves in both.

```rust
let mut finder = veyveytool_fuzzy::Finder::default();
finder.set_rows([("Mt. Gelmir/Godskin Noble.sl2", "Any%")]);
assert_eq!(finder.search("godnob"), [0]);
assert_eq!(finder.marks("Godskin Noble", "").0, [0..3, 8..11]);
```

- A row has a title and a detail. Every word of the query has to be in either,
  and matches in the title come first.
- A query in lowercase ignores case; one with a capital letter doesn't.
- `^start`, `end$`, `'exact` and `!without` work like in fzf.
- `distance` is for names typed by heart: it allows typos, which the matcher
  above doesn't, and tells how close a name is.
