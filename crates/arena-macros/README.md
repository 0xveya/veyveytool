# veyveytool-arena-macros

The `#[scratch]` proc-macro attribute for [`veyveytool-arena`](../arena/README.md) (use it through that crate).

On a function, `#[scratch]` wraps the body in a pooled `veyveytool_arena::scratch*` call and rewrites `let` bindings marked `#[scratch]`:

| Written | Becomes |
|---|---|
| `Vec::new()`, `Vec::<T>::new()` | `AVec::<T, _>::new_in(arena)` |
| `Vec::with_capacity(n)` | `AVec::with_capacity_in(n, arena)` |
| `vec![x; n]` | `veyveytool_arena::filled(arena, x, n)` |
| `vec![a, b, ...]` | arena-backed `AVec` pushed inline |
| `iter.collect()`, `iter.collect::<Vec<T>>()` | `iter.collect_in(arena)` as `ArenaVec<'_, T>` |
| `String::new()`, `String::with_capacity(n)` | `ArenaString::new_in(arena)` / `with_capacity_in` |
| `HashMap::new()`, `HashMap::with_capacity(n)` | `arena.map()` / `arena.map_with_capacity(n)` |
| `HashSet::new()`, `HashSet::with_capacity(n)` | `arena.set()` / `arena.set_with_capacity(n)` |
| `Vec<T>`, `String`, `HashMap<K, V>`, `HashSet<T>` type annotations | arena equivalents |

Attribute options:
- `#[scratch]` — default (`parser`) pool
- `#[scratch(small)]` / `#[scratch(parser)]` / `#[scratch(streaming)]` / `#[scratch(frame)]` — pick a pool preset
- `#[scratch(arena = a)]` or `#[scratch(frame, arena = a)]` — bind the `&Arena` to `a` inside the body so helper calls can share it

Unmarked bindings and nested closures/items are left untouched; `return`, `?`, `impl Trait`, and borrowed reference return types all work. Async functions are rejected with a compile error.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Built on [`syn`](https://crates.io/crates/syn), [`quote`](https://crates.io/crates/quote), and [`proc-macro2`](https://crates.io/crates/proc-macro2) (MIT/Apache-2.0).
