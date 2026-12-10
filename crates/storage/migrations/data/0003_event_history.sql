-- Event flag history recorded while event logging runs, per game. The app
-- keeps the newest rows (see EVENT_HISTORY_LIMIT) and prunes older ones.
CREATE TABLE event_record (
    id INTEGER PRIMARY KEY,
    game TEXT NOT NULL,
    flag INTEGER NOT NULL,
    state INTEGER NOT NULL CHECK (state IN (0, 1)),
    at INTEGER NOT NULL
);
CREATE INDEX event_record_by_game ON event_record (game, id);
