# veyveytool-unpacker

A cross-platform Rust port of nuxe (itself a fork of JKAnderson's Nuxe,
GPL-3.0): reads the encrypted BHD5/BDT archives of DS1 PTDE, DS2/SotFS, DS3,
Sekiro and Elden Ring without unpacking the game.

- RSA-decrypted headers, AES-128 payload ranges, 32/64-bit path hashes.
- `GameFiles`: single-file reads by game path (`/chr/c2240.anibnd.dcx`) for
  the inspector, `Archive` for raw entries, `unpack` for whole or filtered
  extraction (parallel, refuses to write into the game folder).
- `cli`: `veyveytool unpack inspect|list|extract|unpack`.
- Keys and filename dictionaries come from BinderKeys (Apache-2.0), bundled
  with feature `bundled-keys` (see `data/binder-keys`), or a checkout via
  `--keys`.

Example: `nuxe <game dir> ...`.
