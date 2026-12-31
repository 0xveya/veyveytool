# veyveytool-looks

How the controls of a page are drawn and laid out. A `Look` says it for every
kind of control: switches can be tiles, toggles on either side, checkboxes or
buttons that stay pressed, numbers can have a slider, and so on. Nothing here
draws; the app does that with its own widgets.

```rust
use veyveytool_looks::{Looks, Switch};

let mut looks = Looks::default();
assert_eq!(looks.of("elden-ring/Player").switch, Switch::Tile);
// Everywhere, and another one on a single page.
looks.choose(None, Some("Switches"));
looks.choose(Some("elden-ring/Events"), Some("Checkboxes"));
assert_eq!(looks.of("elden-ring/Player").switch, Switch::Right);
assert_eq!(looks.of("elden-ring/Events").switch, Switch::Checkbox);
```

- `GIVEN` has the looks that are there from the start. They can't be changed:
  editing one makes a copy and uses it instead.
- `Looks` is what's kept in a file: which look is used where, and one's own.
  What a file lacks is as in `Cards`, and sizes that would break a page are
  brought back into `Look::WIDTHS` and the like.
