# veyveytool-map-macros

Procedural macro crate that compiles the offline schematic map TSV tables
under `data/maps/tables/<game>/` into static borrowed Rust slices at build
time.

Depended on by `veyveytool-core` (`crates/core/src/maps/library/tables.rs`).

- `schematic!("<game>")`: reads `source.tsv`, `layers.tsv`, `geometry.tsv`,
  `places.tsv` and `routes.tsv` from `data/maps/tables/<game>/`, validates
  column headers, field counts, booleans and JSON-encoded point/requirement
  arrays, and expands to a `Tables` literal referencing the caller's
  `SourceRow`, `LayerRow`, `GeometryRow`, `PlaceRow` and `RouteRow` structs.
- Dependency tracking: emits `const _: &str = include_str!(...)` for each TSV
  so `rustc` rebuilds when a map table changes on stable Rust.

## Testing

Exercised through `veyveytool-core`'s map tests:

```sh
mise run test:core -- --test maps
```

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Built on
[`syn`](https://crates.io/crates/syn), [`quote`](https://crates.io/crates/quote),
[`proc-macro2`](https://crates.io/crates/proc-macro2) and
[`serde_json`](https://crates.io/crates/serde_json).
