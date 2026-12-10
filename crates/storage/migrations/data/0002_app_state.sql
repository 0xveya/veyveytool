-- App-shaped state the app serializes itself as JSON: pane layouts,
-- workspaces, layout presets and map instances. One row per item, so a save
-- touches only the items that changed. `collection` names are owned by the
-- Rust `Collection` enum; `position` keeps list order.
CREATE TABLE item (
    collection TEXT NOT NULL,
    key TEXT NOT NULL,
    position INTEGER NOT NULL DEFAULT 0,
    data TEXT NOT NULL CHECK (json_valid(data)),
    PRIMARY KEY (collection, key)
) WITHOUT ROWID;
