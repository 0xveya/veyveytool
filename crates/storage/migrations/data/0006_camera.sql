-- Update one path, pose, quick slot or configuration at a time.
CREATE TABLE camera (
    game TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('path', 'pose', 'slot', 'config')),
    name TEXT NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    PRIMARY KEY (game, kind, name)
) WITHOUT ROWID;
