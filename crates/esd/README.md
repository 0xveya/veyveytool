# veyveytool-esd

FromSoftware ezstate (`.esd`) state machines, used for Dark Souls II enemy AI (`/ezstate/ai333000.esd`) instead of Lua.

- `parse`: reads 64-bit `fsSL` and 32-bit `fSSL` state groups, entry/while/exit commands, and nested conditions, using reference-counted memoization in a scratch arena so shared condition DAGs aren't re-parsed while unshared conditions aren't cloned.
- `decompile`: turns condition and argument bytecode into readable expressions (`f7001() >= 5.5 && f1(0) < 60`) via a flat arena expression AST, static constant/register tables, and SIMD UTF-16LE string decoding.
- `functions`: converts every state group into a [`veyveytool-luadec`](../luadec/README.md) control-flow flowchart using backtracking scratch stacks (no combinatorial prefix cloning) and direct bytecode integer extraction for animation ids.

Example: `esd_dump <file.esd>` (`ALL=1` for every state).

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) via [SoulsAssetPipeline](https://github.com/Meowmaritus/SoulsAssetPipeline) (GPL-3.0) — ESD binary layout.
- [ESDLang](https://github.com/thefifthmatt/ESDLang) — ESD bytecode opcode semantics and `x0`/`x1` subroutine naming convention.
