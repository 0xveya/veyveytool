-- Recorded boss fights. What happened is never changed afterwards; results and
-- statistics are worked out from it. `at` counts the game's 10 MHz clock from
-- when the attempt began. Where everyone was is in a file per attempt.

CREATE TABLE category (
    id INTEGER PRIMARY KEY,
    -- The same on every machine.
    key TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    fails_on TEXT NOT NULL CHECK (fails_on IN ('death', 'hit'))
) STRICT;

INSERT INTO category (id, key, name, fails_on) VALUES (1, 'normal', 'Normal', 'death');

CREATE TABLE attempt (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    game TEXT NOT NULL,
    boss TEXT NOT NULL,
    -- Counts the attempts at this boss, and stays when others are deleted.
    number INTEGER NOT NULL,
    boss_name TEXT NOT NULL,
    category INTEGER NOT NULL REFERENCES category (id),
    mode TEXT NOT NULL CHECK (mode IN ('attempt', 'practice')),
    began_at INTEGER NOT NULL,
    game_version TEXT NOT NULL,
    -- 0 while it is recorded, or when recording it was cut short.
    complete INTEGER NOT NULL DEFAULT 0,
    UNIQUE (game, boss, number)
) STRICT;
CREATE INDEX attempt_boss ON attempt (game, boss, category, began_at);

CREATE TABLE mark (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    thing INTEGER,
    value INTEGER,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE thing (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    number INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('player', 'boss', 'other', 'projectile')),
    model INTEGER NOT NULL,
    param INTEGER NOT NULL,
    owner INTEGER,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE animation (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    thing INTEGER NOT NULL,
    animation INTEGER NOT NULL,
    starts REAL NOT NULL,
    length REAL NOT NULL,
    -- Whether it plays over another animation that goes on.
    over INTEGER NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE contact (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    attacker INTEGER,
    victim INTEGER NOT NULL,
    attack INTEGER NOT NULL,
    -- Whether the attack is one of the player's instead of the enemies'.
    player_table INTEGER NOT NULL,
    landed INTEGER NOT NULL,
    damage INTEGER NOT NULL,
    stamina_damage INTEGER NOT NULL,
    stagger INTEGER NOT NULL,
    hp_before INTEGER,
    -- Where in its code the game worked this out, relative to the exe.
    caller INTEGER NOT NULL,
    -- Two switches of that code whose meaning isn't known.
    switches INTEGER NOT NULL,
    -- The game's own record, compressed with zlib.
    record BLOB NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

CREATE TABLE act (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    thing INTEGER NOT NULL,
    act INTEGER NOT NULL,
    distance REAL NOT NULL,
    angle REAL NOT NULL,
    -- What the AI remembered, compressed with zlib.
    memory BLOB NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

-- `value` is what changed, numbered as in `record::Value`.
CREATE TABLE changed (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    thing INTEGER NOT NULL,
    value INTEGER NOT NULL,
    detail INTEGER NOT NULL,
    now INTEGER NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

-- The list needs the health of bosses in every fight, which is 1 or 2 of 100
-- rows. HP is 1 and the most HP 2.
CREATE INDEX changed_health ON changed (attempt, seq, at, thing, value, now)
WHERE value IN (1, 2) AND thing <> 0;

CREATE TABLE missed (
    attempt INTEGER NOT NULL REFERENCES attempt (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    hits INTEGER NOT NULL,
    frames INTEGER NOT NULL,
    PRIMARY KEY (attempt, seq)
) STRICT, WITHOUT ROWID;

-- What recording remembers between starts, such as the last mode.
CREATE TABLE setting (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT, WITHOUT ROWID;

-- Movement files of deleted attempts that are still to be removed.
CREATE TABLE unwanted_file (name TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
