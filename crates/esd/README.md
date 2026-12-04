# veyveytool-esd

FromSoftware ezstate (`.esd`) state machines. Dark Souls II keeps its enemy AI
in them (`/ezstate/ai333000.esd`) instead of Lua.

- `parse`: state groups, states (entry, while and exit commands) and
  conditions (nested, with pass commands) of the 64-bit `fsSL` and 32-bit
  `fSSL` layouts.
- `decompile`: condition and argument bytecode as expressions
  (`f7001() >= 5.5 && f1(0) < 60`).
- `functions`: every state group as a flowchart graph for the inspector:
  states as boxes, conditions as yes/no checks to the next state, bank-6
  commands as calls to other state groups.

Function and command ids are not named. The layout follows SoulsFormats'
`ESD` reader (via SoulsAssetPipeline), the opcodes ESDLang's descriptions.
Example: `esd_dump <file.esd>` (`ALL=1` for every state).
