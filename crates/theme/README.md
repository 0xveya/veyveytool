# veyveytool-theme

Color themes. A theme is a small TOML file:

```toml
name = "My theme"
base = "Nord"

[colors]
background = "#fdf6e3"
accent = "#d33682"
```

```rust
use veyveytool_theme::{Color, Theme};

let theme = Theme::parse("name = 'Mine'\ncolors = { background = '#fdf6e3' }").unwrap();
assert!(theme.is_light());
// Text is dark then, and so is what matters less.
let palette = theme.palette();
assert!(palette.muted.contrast(palette.background) > 4.5);
```

- `base` is one of the given themes, for the colors that aren't in the file.
- Without one, or on another background, they come from the others: panels, lines and menus
  are the background with some of the text's color, and signal colors get
  darker on a light background.
- A color that was chosen stays as it is. `hard_to_read` says which ones don't
  stand out enough, by WCAG's contrast.
- `given` has the themes that are there from the start.
