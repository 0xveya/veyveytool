# veyveytool-unpacker

A cross-platform Rust port of [Nuxe](https://github.com/JKAnderson/Nuxe) for reading FromSoftware BHD5/BDT archives (DS1 PTDE, DS2/SotFS, DS3, Sekiro, Elden Ring) directly without unpacking the game.

## Architecture & performance

- **RSA header decryption (`crypto`):** zero-allocation stack fixed-width CIOS Montgomery modular exponentiation (`u64 × u64 -> u128`, specialized 1024-bit and 2048-bit paths, symmetric Montgomery squaring, 5-bit sliding window, runtime-dispatched x86_64 `AVX-512 IFMA` 8-way radix-52 and `BMI2`/`ADX`, parallelized across blocks with `rayon`). Decrypted BHD5 headers are atomically cached under the user cache directory keyed by canonical path, size, mtime, and key fingerprint (`VEYVEYTOOL_NO_BHD_CACHE=1` disables caching).
- **AES-128 payload decryption:** 8-way pipelined AES-NI / ARMv8 `decrypt_blocks` with single key expansion per entry.
- **Lock-free archive reads:** `Archive` keeps an open BDT handle and reads via positional `pread` (`read_exact_at` / `seek_read`), avoiding per-file `open`/`fstat`/`close` syscalls across worker threads.
- **BHD5 & dictionaries:** zero-allocation `bhd5::hash`, single-pass `normalize`, inline `SmallVec<[(i64, i64); 2]>` AES ranges, `zlib-rs` dictionary decompression into scratch streaming arenas, `FxHashMap` hash index, and zero-allocation UTF-8 `glob_match`.
- **Safe selective extraction (`unpack`, feature `cli`):** parallel workers with reusable read/decompress buffers, symlink-escape rejection, atomic temp-file writes, and `Ctrl+C` cancellation (`veyveytool unpack inspect|list|extract|unpack`).

Build the standalone CLI with `mise run build:unpack` or
`cargo build -p veyveytool-unpacker --bin veyveytool-unpack`.
Run `veyveytool-unpack unpack <game-dir> -o <output-dir>`.

`veyveytool-unpack status <game-dir> -o <output-dir> --json` compares raw files by size and content. `diff` is an alias. `update` replaces different files (including modified originals) and restores missing ones. Both accept `--filter`, `--archive`, `--indexed` and `-j`. Extras are never removed. Unknown names use `_unknown/<archive>/<hash>.bin`. Stop with Ctrl+C and run `update` again to continue.

## Opening and repacking internal files

`veyveytool-unpack` (and `veyveytool unpack`) also opens and repacks containers without unpacking a whole game first:

```bash
veyveytool-unpack open FILE|DIR... -o OUT [--textures dds|png] [--scripts raw|lua] [--text raw|json] [--params raw|csv|toml] [--only KIND]
veyveytool-unpack pack DIR|FILE... [-o OUT] [--no-backup] [--allow-game-dir]
```

Drop files or unpacked folders onto the executable directly (`veyveytool-unpack <PATH>...`) to open a file beside itself or repack a `_veyvey-manifest.json` / `_yabber-*.xml` / `_witchy-*.xml` folder back into the original file (creating a single `.bak` backup).

## Unpacking benchmarks

The CLI was faster in every comparison with Nuxe. By median wall time,
Nuxe took 2.7–4.1 times as long cold and 2.4–3.6 times as long warm.
Elden Ring had the widest spread for the native programs. Times below are medians of three runs
with the minimum and maximum in parentheses. Memory is the largest peak
RSS across all six runs for that row.

| Archive | Program | Cold seconds | Warm seconds | Peak MiB |
| --- | --- | ---: | ---: | ---: |
| SotFS LqChrEbl | veyveytool-unpack | 0.182 (0.182–0.219) | 0.109 (0.108–0.109) | 22.5 |
| SotFS LqChrEbl | Nuxe | 0.495 (0.444–0.522) | 0.347 (0.346–0.348) | 66.0 |
| SotFS LqChrEbl | UXM | 1.487 (1.370–5.991) | 0.868 (0.861–0.908) | 108.3 |
| DS3 Data1 | veyveytool-unpack | 0.396 (0.396–0.401) | 0.263 (0.253–0.265) | 22.7 |
| DS3 Data1 | Nuxe | 1.104 (1.103–1.139) | 0.956 (0.879–0.957) | 123.3 |
| DS3 Data1 | UXM | 8.094 (8.006–9.173) | 7.348 (7.320–7.418) | 162.8 |
| Elden Ring Data3 | veyveytool-unpack | 1.391 (1.327–3.307) | 0.573 (0.567–1.121) | 23.0 |
| Elden Ring Data3 | Nuxe | 5.757 (3.701–7.580) | 1.381 (1.347–1.388) | 97.2 |
| Elden Ring Data3 | UXM | 9.846 (9.790–11.028) | 9.152 (9.133–9.323) | 183.8 |

The CLI and Nuxe produced identical relative paths, lengths and SHA-256
hashes on every run. Each wrote the following amounts.

| Archive | Files | Bytes |
| --- | ---: | ---: |
| SotFS LqChrEbl | 194 | 519,299,217 |
| DS3 Data1 | 2,377 | 974,557,322 |
| Elden Ring Data3 | 1,672 | 2,857,866,608 |

UXM matched SotFS. It wrote 974,561,667 bytes for DS3. All 460 differing
files matched after removing 1–15 trailing zero bytes per file.
For Elden Ring the file content hashes and byte counts matched, but UXM
put 16 files under `_unknown` that both other programs named.

<details>
<summary>Reproducing the comparison</summary>

Each run extracted one complete archive to a fresh directory on the same
Kingston SNV2S2000G SSD (Btrfs, Linux x86-64, Ryzen 5 3600, 12 threads).
The archives fit in memory for the warm runs. Whole installations can
take longer and exceed the page cache. Dark Souls Remastered on PC
ships loose files.

Build revision `157a66717d02` with Rust 1.101.0 and `mise run build:unpack` (dist profile, default
eight workers). The native Linux .NET 10 console used SDK 10.0.405,
[Nuxe 1.2.1](https://github.com/JKAnderson/Nuxe/tree/16d94fcd379f45721047a0c2b7b743e84b4fa08b)
with BinderKeys 9a3e84d and JKAnderson.Coremats 0.0.0-2026.8.1.1.34.26.
The console calls Nuxe's original extraction operation without WPF.
From a scratch directory with the Nuxe checkout and its submodule:

```bash
dotnet new console -f net10.0 -o bench
dotnet add bench package JKAnderson.Coremats --version 0.0.0-2026.8.1.1.34.26
cp Nuxe/Nuxe/Operations/{Operation,UnpackOperation}.cs Nuxe/Nuxe/Util/*.cs bench/
sed -i '/using Nuxe\./d;/using System.Media/d;/public static void DisplayError/,/^    }/d' bench/Common.cs
cat > bench/Program.cs <<'CS'
using Nuxe;
var res = "Nuxe/dist/res";
var config = GameConfig.LoadGameConfigs(res).Single(c => c.BinderKeysName == args[0]);
config.Binders = config.Binders.Where(b => b.HeaderPath == args[1]).ToList();
if (config.Binders.Count != 1) throw new Exception();
new UnpackOperation(res, args[2], config, args[3], null, false, false)
    .Run(new Silent(), default);
class Silent : IProgress<OperationProgress> { public void Report(OperationProgress p) {} }
CS
dotnet build bench -c Release
```

Set `GAME` to the directory containing the executable. Use a fresh, empty
`OUT` outside the game for each invocation. The `CONFIG` and `HEADER` pairs
are `DarkSouls2Scholar_PC LqChrEbl.bhd` (Steam build 9527516),
`DarkSouls3_PC Data1.bhd` (10167187) and `EldenRing_PC Data3.bhd` (25827938).

```bash
VEYVEYTOOL_NO_BHD_CACHE=1 veyveytool-unpack unpack "$GAME/$HEADER" -o "$OUT"
dotnet bench/bin/Release/net10.0/bench.dll "$CONFIG" "$HEADER" "$GAME" "$OUT"
```

For each archive run three cold/warm pairs per program, reversing the
Rust and Nuxe order on the second pass. Before each cold run, request eviction
with `posix_fadvise(..., POSIX_FADV_DONTNEED)` on the BHD and BDT only.
Before each warm run, read both files sequentially. Check resident bytes
with `fincore -bno RES`. All cold runs had zero resident input bytes.
Time from process launch to exit with Python's
`perf_counter` and collect peak RSS with `wait4`. This includes startup,
header processing and writes to the filesystem cache. It excludes flushing
to durable storage, validation and cleanup. After each run, compare sorted
(relative path, length, SHA-256) manifests and remove the output. Bytes
are logical file lengths.

[UXM Selective Unpack 2.4.2](https://github.com/Nordgaren/UXM-Selective-Unpack/releases/tag/2.4.2)
ran separately under Wine 11.23 with Wine Mono 11.3.0. Its Windows runtime
startup is included, so this measures that Linux setup. Peak RSS excludes
other Wine processes. The release writes beside its input. Before each run,
copy the BHD and BDT with `cp --reflink=always` into a fresh scratch
directory and apply the same cache preparation there. Exclude both inputs
from the output manifest.
For Elden Ring, place the installed game’s `oo2core_6_win64.dll` beside
the UXM executable so UXM can identify unknown entries.

Set `GAME_WIN` to the Windows path of the original game directory for
reading the Scholar key. The .NET Framework console harness loads the release executable from
its own directory and calls the original single-archive method through
reflection. Use the same game and archive as above. Pass the scratch
directory as a Windows path, never the live install.

```bash
wine Bench.exe DarkSouls2 Scholar "$GAME_WIN" LqChrEbl "$SCRATCH_WIN"
wine Bench.exe DarkSouls3 DarkSouls3 "$GAME_WIN" Data1 "$SCRATCH_WIN"
wine Bench.exe EldenRing EldenRing "$GAME_WIN" Data3 "$SCRATCH_WIN"
```

Compile this as `Bench.exe` with the .NET SDK's Roslyn compiler and the
Wine Mono 4.7.2 reference assemblies (`mscorlib`, `System`, `System.Core`):

```cs
using System;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;

class Bench : IProgress<(double, string)> {
    public void Report((double, string) value) {}
    static void Main(string[] args) {
        var exe = Assembly.LoadFrom("UXM Selective Unpack.exe");
        System.Runtime.CompilerServices.RuntimeHelpers.RunModuleConstructor(
            exe.ManifestModule.ModuleHandle);
        var method = exe.GetType("UXM.ArchiveUnpacker").GetMethod(
            "UnpackArchive", BindingFlags.Static | BindingFlags.NonPublic);
        var p = method.GetParameters();
        var game = Enum.Parse(p[5].ParameterType, args[0]);
        var dict = Activator.CreateInstance(p[6].ParameterType,
            File.ReadAllText(@"res\" + args[1] + "Dictionary.txt"), game);
        var key = args[1] == "Scholar"
            ? File.ReadAllText(Path.Combine(args[2], "LqChrKeyCode.pem"))
            : ((Dictionary<string,string>)exe.GetType("UXM.ArchiveKeys")
                .GetField(args[1] + "Keys").GetValue(null))[args[3]];
        var task = (Task<string>)method.Invoke(null, new object[] {
            args[4], args[3], key, 0, 1, game, dict, new Bench(), CancellationToken.None
        });
        var error = task.GetAwaiter().GetResult();
        if (error != null) throw new Exception(error);
    }
}
```

</details>

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [Nuxe](https://github.com/JKAnderson/Nuxe) (GPL-3.0) — original C# archive reader and unpacker ported to Rust.
- [BinderKeys](https://github.com/JKAnderson/BinderKeys) (Apache-2.0, bundled under `data/binder-keys` with feature `bundled-keys`) — RSA keys and filename dictionaries, originally from UXM.
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — BHD5 format details and Elden Ring AES range quirks.
