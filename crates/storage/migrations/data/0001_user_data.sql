-- User data that used to live in strategy-notes.json, symbol-labels.json and
-- act-names.toml.

CREATE TABLE note (
    id INTEGER PRIMARY KEY,
    game TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    -- Unix seconds.
    updated INTEGER NOT NULL
);

CREATE INDEX note_by_game ON note (game, updated DESC);

CREATE TABLE note_target (
    note_id INTEGER NOT NULL REFERENCES note (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('encounter', 'boss', 'attack', 'act')),
    chr INTEGER,
    encounter_key TEXT,
    animation INTEGER,
    battle_id INTEGER,
    act INTEGER,
    PRIMARY KEY (note_id, position)
);

CREATE INDEX note_target_by_chr ON note_target (chr);

CREATE TABLE note_media (
    note_id INTEGER NOT NULL REFERENCES note (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'video')),
    -- Image path (relative to the media folder, or absolute) or video source.
    location TEXT NOT NULL,
    start INTEGER NOT NULL DEFAULT 0,
    caption TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (note_id, position)
);

CREATE TABLE note_tag (
    note_id INTEGER NOT NULL REFERENCES note (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    tag TEXT NOT NULL,
    PRIMARY KEY (note_id, position)
);

CREATE TABLE symbol_label (
    game TEXT NOT NULL,
    script TEXT NOT NULL,
    -- '' when the name is not scoped to one function.
    function TEXT NOT NULL DEFAULT '',
    kind TEXT NOT NULL,
    raw TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (game, script, function, kind, raw)
);

CREATE TABLE act_name (
    game TEXT NOT NULL,
    enemy TEXT NOT NULL,
    act INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (game, enemy, act)
);

-- Files imported from earlier versions, so each is imported once. The files
-- themselves are left where they were.
CREATE TABLE legacy_import (
    source TEXT PRIMARY KEY,
    imported_at INTEGER NOT NULL,
    items INTEGER NOT NULL
);
