-- Readable names for game IDs (characters, maps, objects, parts, event
-- flags), seeded from the bundled Smithbox tables. `source` keeps seeded rows
-- apart from names a user adds, so a re-seed never touches the latter.
CREATE TABLE name_alias (
    game TEXT NOT NULL,
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    name TEXT NOT NULL,
    source TEXT NOT NULL,
    PRIMARY KEY (game, kind, id)
) WITHOUT ROWID;

-- Version of each source's seeded rows.
CREATE TABLE name_alias_source (
    source TEXT PRIMARY KEY NOT NULL,
    version INTEGER NOT NULL
) WITHOUT ROWID;
