# veyveytool-arena

Bump arenas for short-lived containers, with a profile for each kind of work.
`scratch_*` lends an empty arena from a per-thread pool and resets it on return
(including on panic unwind). The common non-nested path swaps a single
thread-local pointer with no `RefCell` borrow or `Vec` push/pop; nested calls
of the same profile spill into an overflow stack.

| Profile | For | First chunk | Kept after a reset |
|---|---|---|---|
| `scratch_small` | small tables and files | 64 KiB from the heap | 1 MiB |
| `scratch_parser` | game file formats | 1 MiB mapped | 16 MiB |
| `scratch_streaming` | archives and decompression | 4 MiB mapped | 64 MiB of addresses, on Unix 16 MiB of memory |
| `scratch_frame` | work done every frame | 1 MiB mapped | everything |

- `ArenaVec`, `ArenaString`, `ArenaHashMap` and `ArenaHashSet` live in an arena,
  and `alloc_*` makes slices and strings.
- The latest allocation grows, shrinks and is freed in place, so one growing
  vector never copies itself within a chunk.
- Zeroed memory is cleared only where it was written before: pages fresh from
  the OS are zero already.
- Single-chunk `reset()` resets the cursor in place without touching `RefCell`
  or chunk metadata.

```rust
use veyveytool_arena::scratch_parser;

fn different(raw: &[u8]) -> usize {
    scratch_parser(|arena| {
        let mut seen = arena.set();
        seen.extend(raw);
        seen.len()
    })
}
```

## When to use an arena vs `Box`/`Vec`

Arenas are situational:

- **Use an arena** for work that ends: parsers (`scratch_parser`), decompression
  (`scratch_streaming`), buffers of one frame (`scratch_frame`) and temporary
  tables dropped together.
- **Use `Box`, `Vec` or a stack array** for what outlives the function, for
  values freed one by one in any order and for a single small buffer. Building
  one result in an arena to copy it into a `Box` is slower than the `Box`.

## Speed

`cargo run --release -p veyveytool-arena --example bench` on a Ryzen CPU, in µs
(fastest run, with a reset after each; verified under Miri):

| Workload | arena | `bumpalo` | global |
|---|---|---|---|
| 20,000 small mixed-alignment values | 57.9 | 59.0 | — |
| 64 zeroed 16 KiB blocks, pages in use | 12.0 | 12.4 | — |
| 64 zeroed 16 KiB blocks, new arena | 410 | 12.4 | — |
| 200 growing vectors | 9.6 | 12.6 | 11.1 |
| 20,000 pushes to one vector | 16.3 | 22.2 | 17.0 |
| map of 4,000 entries | 62.2 | 62.4 | 63.2 |
| 1,000 borrowed arenas (new ones for `bumpalo`) | 2.2 | 16.2 | — |
| 1,000 single `Box`es that are kept | 13.9 | — | 7.1 |

A new arena pays for each page the first time it's touched, which is why the
pools keep theirs. `bumpalo` gets the same memory back from the global allocator.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Uses
[`allocator-api2`](https://crates.io/crates/allocator-api2),
[`memmap2`](https://crates.io/crates/memmap2),
[`hashbrown`](https://crates.io/crates/hashbrown) and
[`rustc-hash`](https://crates.io/crates/rustc-hash) (MIT/Apache-2.0).
