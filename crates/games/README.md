# Game crates

Live-process support for the FromSoftware games, one crate per game.

| Crate | Path | What it holds |
|---|---|---|
| `veyveytool-games` | `.` | The facade the app uses: command catalog and lifecycle table per game (`lifecycle`, `attach`) and the camera table (`camera::for_game`). |
| `veyveytool-memory` | [`memory`](memory/README.md) | Attaching, reading and writing game memory, signature scanning, PE parsing, assembled-code templates (`asm`), shared camera layout. |
| `veyveytool-game` | [`game`](game/README.md) | What every game crate shares: typed commands and their registry, pointer caches, attach options (`config`). |
| `veyveytool-game-macros` | [`macros`](macros/README.md) | Compile-time code generation: `addresses!` (offset and signature tables from TSV), `asm_folder!` (assembles a folder of `.s` files), code caves and module base pointers. |
| `veyveytool-ds1`, `-ds2`, `-ds3`, `-er`, `-bb` | [`ds1`](ds1/README.md), [`ds2`](ds2/README.md), [`ds3`](ds3/README.md), [`er`](er/README.md), [`bb`](bb/README.md) | One game each. Bloodborne is incomplete. |

Addresses and signatures live in `.tsv` files next to the code that uses them;
`addresses!` turns them into typed constants when the crate compiles, so a bad
row is a compile error. Assembly lives in `.s` files under each crate's
`resources`; `asm_folder!` assembles them with `gcc` at compile time.

## Runtime model

Who owns what, and when it is refreshed:

| State | Owner | Lifetime |
|---|---|---|
| Attached process | `memory::attached` | Until detach; every change bumps `attached::generation()`. |
| Scanned sites, camera managers | `PerAttachment<T>` statics in each crate | One attachment; dropped on the next access after the generation changes. |
| Resolved pointers (`ResolvedPtr`, `ResolvedChrPtr`) | `PointerCache` (one slot per key, three cache lines) | Until `lifecycle(game).reset` or a load screen; nulls are never cached. |
| Player and target objects | `ObjRef` statics (`PLAYER`, `TARGET`) | Re-resolved by `update` each poll. |
| Memory pages | `frame::scope` | One poll tick, at most 2 ms; any write or remote call drops them. |

A poll is `frame::scope(|| { update(); is_player_loaded(); read every control;
read the target })`. Game code reads fields one by one and stays simple; on Linux the
frame batches reads into one or two syscalls (17 per tick down to 1 on Dark
Souls III, about 25 µs to 10 µs per tick). Windows loads pages on demand.
The cache has a bounded lifetime. Any write drops
the pages, and pages older than 2 ms are fetched again, so code that waits on
memory in a loop still sees it change.

Remote structs are `#[repr(C)]` and derive `bytemuck` traits; flags in them
are `u8`, never `bool`.

## Testing

```sh
cargo test --locked -p veyveytool-memory --features testing -p veyveytool-game -p veyveytool-er -p veyveytool-ds3 -p veyveytool-games
```

`memory::testing::FakeGame` runs game code against in-memory pages; see the
effect-chain tests in `er/src/chr_ins.rs`.
