# veyveytool-arena

Fast, customizable bump arenas for short-lived containers and format parsers on stable Rust.

## Highlights

- **Inline hot-path bumping:** `Arena` caches the active chunk's `(cursor, base, end, high_water)` in `Cell` fields, so bumping, in-place `deallocate`, `grow`, and `shrink` never borrow a `RefCell` or chase chunk metadata. Alignment uses power-of-two bitmasks (no integer division).
- **OS-zeroed page fast path:** `allocate_zeroed` / `grow_zeroed` / `alloc_slice_zeroed` track per-chunk `high_water` and skip `memset` on untouched anonymous `mmap` pages.
- **Per-situation customization (`ArenaConfig`):**
  - `Backing`: `Mmap` (anonymous page-backed via `memmap2`), `Heap` (global aligned blocks), or `Auto { mmap_threshold }`.
  - `Growth`: `Fixed(bytes)` or `Geometric { initial, max }`.
  - `ResetPolicy`: `KeepAll`, `KeepUpTo(bytes)`, or `ReleasePagesAbove(bytes)` (calls `madvise(MADV_DONTNEED)` on Unix to return physical pages while keeping mappings warm).
  - Ready-made presets: `ArenaConfig::small()`, `ArenaConfig::parser()`, `ArenaConfig::streaming()`, `ArenaConfig::frame()`.
- **Containers & typed helpers:** `ArenaVec<'a, T>`, `ArenaBox<'a, T>`, `ArenaString<'a>`, `ArenaHashMap<'a, K, V>` and `ArenaHashSet<'a, T>` (backed by `hashbrown` with `FxBuildHasher`), plus `alloc_copy`, `alloc_slice_copy`, `alloc_slice_fill`, `alloc_slice_zeroed`, `alloc_slice_uninit` (no memset, for buffers the caller fills), `alloc_str`, `mark`/`rewind`, and `stats()`.
- **Panic-safe thread-local scratch pools:** `scratch`, `scratch_small`, `scratch_parser`, `scratch_streaming`, `scratch_frame`, and `scratch_with(config, f)` use an RAII drop guard so arenas are always reset and returned on unwind.
- **`#[scratch]` attribute** (re-exported from [`veyveytool-arena-macros`](../arena-macros/README.md)): rewrites marked `let` bindings onto a pooled scratch arena.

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

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). Built on [`allocator-api2`](https://crates.io/crates/allocator-api2), [`memmap2`](https://crates.io/crates/memmap2), [`hashbrown`](https://crates.io/crates/hashbrown), and [`rustc-hash`](https://crates.io/crates/rustc-hash) (MIT/Apache-2.0).
