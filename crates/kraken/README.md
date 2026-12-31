# veyveytool-kraken

Unpacks Oodle Kraken data. Sekiro and Elden Ring pack nearly all of their files
with it, so how fast a map or a boss opens depends on it.

```rust
let mut kraken = veyveytool_kraken::Kraken::default();
// A block that is one byte over and over.
let mut out = [0; 5];
kraken.unpack(&[0x8C, 0x06, 0x07, 0xFF, 0xFF, 9], &mut out)?;
assert_eq!(out, [9; 5]);
# Ok::<(), veyveytool_kraken::Damaged>(())
```

- `Kraken::unpack` fills a slice of the size the data has unpacked.
- `Block::split` and `Kraken::block` do the same block by block, so that those
  that don't look back at others can be unpacked at the same time.
- `patch` changes packed data and keeps the blocks that stay the same, `store`
  writes it without packing. There's no packer.
- Damaged data is an error. There's no unsafe code, and it never panics.
- Kraken, and the simple packing (LZB16) that tiny files have instead. No
  Mermaid, Selkie or Leviathan, which these games don't use.

The format is known from [ooz](https://github.com/powzix/ooz) and
[oozextract](https://github.com/lvlvllvlvllvlvl/oozextract).
