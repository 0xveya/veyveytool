# Game crates

Live-process support for the FromSoftware games, one crate per game.

| Crate | Path | What it holds |
|---|---|---|
| `veyveytool-games` | `.` | The facade the app uses: command catalog per game and the camera table (`camera::for_game`). |
| `veyveytool-memory` | [`memory`](memory/README.md) | Attaching, reading and writing game memory, signature scanning, PE parsing, assembled-code templates (`asm`), shared camera layout. |
| `veyveytool-game` | [`game`](game/README.md) | What every game crate shares: typed commands and their registry, pointer caches, attach options (`config`). |
| `veyveytool-game-macros` | [`macros`](macros/README.md) | Compile-time code generation: `addresses!` (offset and signature tables from TSV), `asm_folder!` (assembles a folder of `.s` files), code caves and game objects. |
| `veyveytool-ds1`, `-ds2`, `-ds3`, `-er`, `-bb` | [`ds1`](ds1/README.md), [`ds2`](ds2/README.md), [`ds3`](ds3/README.md), [`er`](er/README.md), [`bb`](bb/README.md) | One game each. Bloodborne is incomplete. |

Addresses and signatures live in `.tsv` files next to the code that uses them;
`addresses!` turns them into typed constants when the crate compiles, so a bad
row is a compile error. Assembly lives in `.s` files under each crate's
`resources`; `asm_folder!` assembles them with `gcc` at compile time.
