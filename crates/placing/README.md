# veyveytool-placing

Where the controls of a page are after somebody moved them. The app says which
groups there are by default and what is in them; `Placing` keeps only what is
different, so a page that nobody touched has nothing to save.

- A control is known by an id, which this crate doesn't look into. Those of
  other pages can be on a page as well.
- A group that was changed has a list of what's in it. A control that a later
  version adds isn't in the list, and shows up after the one it follows by
  default.
- Groups of one's own have keys that no given group has. Deleting one puts its
  controls back where they were.
- Headings and spaces are items like controls.

```rust
use veyveytool_placing::{Given, Placing};

let given = [
    Given { pane: "switches", key: "Survive", ids: &["no-death", "no-hit"] },
    Given { pane: "switches", key: "Infinite", ids: &["stamina"] },
];
let mut placing = Placing::default();
let own = placing.add_group("switches", "Mine");
let groups = placing.groups(&given, |_| true);
placing.put(&groups, "no-hit", &own, 0);

let groups = placing.groups(&given, |_| true);
assert_eq!(groups[0].controls().collect::<Vec<_>>(), ["no-death"]);
assert_eq!(groups[2].controls().collect::<Vec<_>>(), ["no-hit"]);
```
