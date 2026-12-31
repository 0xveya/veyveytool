# veyveytool-repack

Browse, extract, convert and repack FromSoftware files without unpacking a whole
game first: `BND3`/`BND4` and split `BXF3`/`BXF4` binders, `DCX` containers
(`DFLT`, `ZSTD`, `KRAK`), `TPF` texture packs (`DDS` or `PNG`), `Lua 5.0` and
`ESD` scripts, `FMG` message tables (`JSON`), and `PARAM` tables (`CSV`/`TOML`
with `PARAMDEF` field names).

Reads `_veyvey-manifest.json` as well as Yabber (`_yabber-*.xml`) and WitchyBND
(`_witchy-*.xml`) manifests, creates a single `.bak` backup before overwriting
an existing target, writes atomically, and refuses to write into a game
directory unless explicitly allowed.

When you pack an edited PNG, the original DDS in `_veyvey-original` supplies
its format and mip count. Keep this folder beside the manifest. For a Yabber
or WitchyBND folder without a DDS, the packer chooses BC7 for modern packs
and DXT1 or DXT5 for older ones, depending on transparency.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
- [SoulsFormats](https://github.com/JKAnderson/SoulsFormats) (GPL-3.0) — binary layouts for `BND3`/`BND4`/`BXF3`/`BXF4`, `DCX`, `TPF`, `FMG`, `PARAM` and `PARAMDEF`.
- [Yabber](https://github.com/JKAnderson/Yabber) (GPL-3.0) — `_yabber-*.xml` manifest conventions supported for interoperability.
- [WitchyBND](https://github.com/ividyon/WitchyBND) (GPL-3.0) — `_witchy-*.xml` manifest conventions supported for interoperability.
