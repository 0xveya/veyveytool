-- Pinned enemies/bosses in the Bosses & AI grouped entity list.
CREATE TABLE pinned_entity (
    game TEXT NOT NULL,
    entity_key TEXT NOT NULL,
    pinned_at INTEGER NOT NULL,
    PRIMARY KEY (game, entity_key)
) WITHOUT ROWID;
