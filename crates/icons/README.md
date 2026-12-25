# veyveytool-icons

Which icon something in the app has, and nothing about how it's found or drawn.

- `Thing` is what an icon belongs to: a kind and an id that stays the same when
  it's renamed, like `workspace:7`. The crate doesn't know the kinds.
- `Icon` is a built-in icon by its name, or a picture: an emote of 7TV by its
  id, or a file of one's own by its content.
- `Icons` keeps one per thing, in the order they were chosen.

It's in every build, also in those that can't show emotes. Those keep what was
chosen, and so does an older version with a kind of icon it doesn't know.

Something new gets icons with a `Thing` for it, a call where it's drawn and a
menu entry to change it, and `remove` where it's deleted.

Part of [veyveytool](../../README.md).
