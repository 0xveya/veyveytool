# veyveytool-game-macros

Compile-time code generation for the game crates. A bad table row or a broken
assembly file is a compile error, not a runtime surprise.

- **`addresses!("file.tsv")`**: turns an offset or signature table into typed
  constants. Columns are symbol, name, origin, offset and mode (`Absolute` or
  `Relative:N`, where `N` is the number of bytes from the displacement to the
  end of the instruction); signatures use IDA syntax.
- **`table!`**: static rows from a TSV resource (items, bosses, graces, shops,
  menus).
- **`asm_folder!("dir")`**: assembles every `.s` file in a folder with `gcc` at
  compile time and embeds the bytes. `OFFSET name` operands become relocations
  that the game crate patches with real addresses before writing the code.
- **`#[code_cave]`, `#[base_address]`**: slot layouts inside a game's code cave
  (one base for x86 and x64 where needed) and module base pointers.
- **`#[derive(GameObject)]`**: pointer-backed game structs with typed field
  accessors.

## Credits

Written with AI as part of [veyveytool](../../../README.md#credits), rebuilt from
the [gubtool](https://github.com/scolopendraa/gubtool) fork's macros.
