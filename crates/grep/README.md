# veyveytool-grep

Finds lines in many texts at once, like `grep` does in files:

- `find` goes through the texts in order and gives each line with a match, where
  it is, and what matched in it.
- The query is a regular expression, or plain text if it isn't a valid one.
- Case only matters if the query has a capital letter.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits). It uses the
[regex](https://github.com/rust-lang/regex) crate.
