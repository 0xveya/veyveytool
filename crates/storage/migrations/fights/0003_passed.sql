-- How close every swing of a boss came to the player. It is worked out from the movement
-- file and stays when that is deleted.
CREATE TABLE passed (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    thing INTEGER NOT NULL,
    starts INTEGER NOT NULL,
    ends INTEGER NOT NULL,
    animation INTEGER NOT NULL,
    attack INTEGER NOT NULL,
    -- In metres, to what could be hit and to the whole body.
    gap REAL,
    gap_to_all REAL NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

-- The version of the rules it was worked out with, NULL when it wasn't yet.
ALTER TABLE attempt ADD COLUMN passed_by INTEGER;
