# veyveytool-lua

Lua 5.4 for files of settings that people pass on. A file has `string`,
`table`, `math`, `utf8` and `os.date time clock difftime`. It can't open
others, start programs or load modules, and what takes longer than half a
second or 64 MB is ended with an error.

```rust
use veyveytool_lua::{Runtime, describe};

let lua = Runtime::new().unwrap();
let file = lua.load("init.lua", "return 6 * 7").unwrap();
assert_eq!(lua.call::<i32>(&file, ()).unwrap(), 42);

let endless = lua.load("init.lua", "while true do end").unwrap();
let error = lua.call::<()>(&endless, ()).unwrap_err();
assert_eq!(describe(&error, ""), "init.lua:1: It took too long");
```
