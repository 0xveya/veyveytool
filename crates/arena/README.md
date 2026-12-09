# veyveytool-arena

Scratch arenas for short-lived containers, on stable Rust.

- `Arena`: a bump allocator over anonymous page-backed mappings (`mmap` /
  `VirtualAlloc` through `memmap2`) in chunks of 1 MiB or more. Only raw
  pointers into a mapping are formed while allocations are live; `reset`
  rewinds and keeps the pages for the next job.
- It implements `allocator_api2::alloc::Allocator`, so `ArenaVec<'a, T>`
  (`Vec<T, &Arena>`) works without nightly, and the borrow checker keeps arena
  containers from outliving a reset.
- `scratch(|arena| …)` lends the current thread a pooled arena for one call and
  resets it afterwards; nested calls get their own.
- `#[scratch]` (from `veyveytool-arena-macros`) does that for a whole function
  and moves its `#[scratch]`-marked `let` bindings onto the arena.

```rust
#[veyveytool_arena::scratch]
fn total(n: u64) -> u64 {
    #[scratch]
    let squares: Vec<u64> = (0..n).map(|i| i * i).collect();
    squares.iter().sum()
}
```

Use it for per-frame or per-job temporaries; keep results that outlive the call
in ordinary owned containers. The 3D renderer uses it for skinning and
projection buffers (`render_bench` in `veyveytool-viewport` measures it).
