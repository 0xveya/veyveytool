# veyveytool-panel

The panel veyveytool shows over a game, for people with one monitor.

- **`Page`, `Row`, `Button`**: what's on it. Whoever fills it chooses what an
  action is; the panel only hands it back.
- **`Panel`**: which page is shown and what's focused. Takes a `Press`, gives
  the chosen action, and draws itself into a frame of `veyveytool-overlay`.
- **`Keys`**: turns what the game's window sees of the keyboard and the pad
  into `Press`es, held arrows repeat. Left and right go from heading to
  heading.
- **`draw::line`**: the small line that stays while the panel is closed.

Sizes are for a game 1080 pixels high and grow with it.
