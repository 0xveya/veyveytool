# fontdb, with the fonts from fontconfig

Stands in for the [`fontdb`](https://github.com/RazrFalcon/fontdb) that GPUI's
text and SVG libraries use, through `[patch.crates-io]` in the workspace. That's
why the package is called `fontdb` too.

fontdb opens and parses every installed font before the app's window opens. With
a few thousand fonts that took almost five seconds after a restart. On Linux
this one asks fontconfig instead, which keeps the same facts in a cache.
Everything else is fontdb's own, and so is all of it on Windows.

## Credits

Written with AI as part of [veyveytool](../../README.md#credits).
