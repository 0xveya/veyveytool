# veyveytool-arena

Bump arenas for short-lived containers, with a profile for each kind of work.
`scratch_*` lends an empty arena from a per-thread pool and resets it on return
(including on panic unwind). The common non-nested path swaps a single
thread-local pointer with no `RefCell` borrow or `Vec` push/pop; nested calls
of the same profile spill into an overflow stack.

| Profile | For | First chunk | Kept after a reset |
|---|---|---|---|
| `scratch_small` | small tables and files | 64 KiB from the heap | 1 MiB |
| `scratch_parser`, `scratch` | game file formats | 1 MiB mapped | 16 MiB |
| `scratch_streaming` | archives and decompression | 4 MiB mapped | 64 MiB of addresses, 16 MiB of memory |
| `scratch_frame` | work done every frame | 1 MiB mapped | everything |

`ArenaConfig` makes others: chunk source (`Backing`), growth (`Growth`) and what
a reset keeps (`ResetPolicy`).

- `ArenaVec`, `ArenaString`, `ArenaBox`, `ArenaHashMap` and `ArenaHashSet` live
  in an arena, and `alloc_*` makes single values and slices.
- The latest allocation grows, shrinks and is freed in place, so one growing
  vector never copies itself within a chunk.
- Zeroed memory is cleared only where it was written before: pages fresh from
  the OS are zero already.
- Single-chunk `reset()` resets the cursor in place without touching `RefCell`
  or chunk metadata.
- The `#[scratch]` attribute from
  [`veyveytool-arena-macros`](../arena-macros/README.md) moves marked `let`
  bindings into a pooled arena:

```rust
#[veyveytool_arena::scratch(parser, arena = a)]
fn parse_indices(raw: &[u8]) -> usize {
    #[scratch]
    let mut seen = HashSet::with_capacity(64);
    let copy = a.alloc_slice_copy(raw);
    for &b in copy {
        seen.insert(b);
    }
    seen.len()
}
```

## When to use an arena vs `Box`/`Vec`

Arenas are situational:

- **Use an arena** for short-lived, phase-scoped work: parsers (`scratch_parser`),
  streaming decompression (`scratch_streaming`), per-frame scratch buffers
  (`scratch_frame`), and bulk temporary graphs/tables/boxes dropped together.
- **Use plain `Box` / `Vec` / stack arrays** for long-lived or escaping values
  that outlive the function, values freed individually out of LIFO order, or
  pointer-dense structures where `Box<T>` (8 bytes) beats `ArenaBox<'a, T>`
  (16 bytes, carrying `&Arena`). Allocating in a scratch arena only to copy a
  single result into a heap `Box` or `Vec` is slower than allocating it directly.

## Speed

`cargo run --release -p veyveytool-arena --example bench` on a Ryzen CPU, in µs
(fastest run, with a reset after each; verified under Miri):

| Workload | arena | `bumpalo` | global |
|---|---|---|---|
| 20,000 small mixed-alignment values | 57.8 | 59.0 | — |
| 20,000 typed `u64` (`alloc_copy` vs `alloc`) | 14.8 | 50.7 | — |
| 64 zeroed 16 KiB blocks (reused) | 10.7 | 12.5 | — |
| 64 zeroed 16 KiB blocks (fresh mmap) | 2.7 | 12.8 | — |
| 200 growing vectors | 9.5 | 12.4 | 11.0 |
| 20,000 pushes to one vector | 16.1 | 19.3 | 16.7 |
| map of 4,000 entries | 62.0 | 62.1 | 62.6 |
| 2,000 short-lived boxes (`ArenaBox` vs `Box`) | 6.3 | 6.4 | 41.3 |
| 1,000 borrowed arenas (new ones for `bumpalo`) | 2.2 | 16.5 | — |
| 1,000 single escaping `Box` (situational: `Box` wins) | 13.9 | — | 7.1 |

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses
[`allocator-api2`](https://crates.io/crates/allocator-api2),
[`memmap2`](https://crates.io/crates/memmap2),
[`hashbrown`](https://crates.io/crates/hashbrown) and
[`rustc-hash`](https://crates.io/crates/rustc-hash) (MIT/Apache-2.0).
