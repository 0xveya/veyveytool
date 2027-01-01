# veyveytool-panel

What veyveytool shows over a game, for people with one monitor: windows to
switch things in, and pieces that stay there while the windows are closed.

- **`Page`, `Row`, `Button`**: what's in a window. Whoever fills it chooses
  what an action is; the panel only hands it back.
- **`Piece`, `Line`**: a few lines that stay over the game, like the hits of a
  run. One with `is_kept` is always above everything else and large enough to
  be read, wherever it's put.
- **`Panel`**: all of them, what's focused and where everything is. Takes a
  `Press` or the mouse, gives the chosen action, and draws itself into a frame
  of `veyveytool-overlay`.
- **`Arrangement`**: what was moved, scaled or folded, to be kept in a file.
  Places count from the nearest edge or the middle, so they fit a picture of
  any size, and nothing ever ends up outside.
- **`Motion`**: how the windows come in and leave again, from sliding in to not
  at all. Everything about it follows from how much of the panel is there, so it
  can turn around on its way. With `rainbow`, outlines that go through all
  colors are around everything.
- **Search**: a `Page` with a `search` has a field under its title. What's typed
  goes to `Panel::enter`, and the panel says what to look for; whoever fills the
  page keeps the text and chooses what's still in the list.
- **`Keys`**: turns what the game's window sees of the keyboard and the pad
  into `Press`es.

| | Windows | Arranging |
| --- | --- | --- |
| Up, down | Row before or after | Move |
| Left, right | Window beside it | Move |
| LB, RB, page up, page down, Tab | Heading before or after | Piece or window before or after |
| X, Y, −, + | | Smaller, larger |
| A, Enter, Space | Choose, fold at the title | Done |
| B, Esc, Backspace | Close | Done |
| A letter | Starts the search of the window | |
| Mouse | Choose, drag the title, scroll | Drag, scale with the wheel |

While something is typed into a search, letters, Space and Backspace belong to
it, Enter goes to the first row that's found and Esc ends it.

Sizes are for a game 1080 pixels high and grow with it.
