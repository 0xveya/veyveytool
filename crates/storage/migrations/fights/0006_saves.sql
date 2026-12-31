-- Who fought, to find out from which save. NULL when that wasn't noted yet.
ALTER TABLE attempt ADD COLUMN player_name TEXT;
-- The character's play time when it began, in milliseconds.
ALTER TABLE attempt ADD COLUMN play_time INTEGER;

CREATE TABLE save (
    id INTEGER PRIMARY KEY,
    -- What the save organizer calls it, wherever it's moved to.
    key TEXT NOT NULL UNIQUE,
    -- Where it was when a fight was last found to be from it.
    name TEXT NOT NULL
) STRICT;

-- NULL until it's known.
ALTER TABLE attempt ADD COLUMN save INTEGER REFERENCES save (id);
CREATE INDEX attempt_save ON attempt (save);
