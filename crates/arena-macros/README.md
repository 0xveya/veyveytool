# veyveytool-arena-macros

The `#[scratch]` attribute for `veyveytool-arena` (use it through that crate).
On a function it runs the body inside `veyveytool_arena::scratch` and rewrites
the `let` statements marked `#[scratch]`:

| Written | Becomes |
|---|---|
| `Vec::new()`, `Vec::<T>::new()` | `AVec::<T, _>::new_in(arena)` |
| `Vec::with_capacity(n)` | `AVec::with_capacity_in(n, arena)` |
| `vec![x; n]` | `veyveytool_arena::filled(arena, x, n)` |
| `iter.collect()`, `iter.collect::<Vec<T>>()` | `iter.collect_in(arena)` as `ArenaVec<'_, T>` |
| a `Vec<T>` annotation | `ArenaVec<'_, T>` |

Unmarked bindings are untouched. `return`, `?` and `impl Trait` returns keep
working; the generated arena name is hygienic. Async functions and other
initializers are rejected with an error that names what is supported.
