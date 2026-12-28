-- Where the player was when a swing began, in radians from where the boss faced. What was worked
-- out without it is worked out again.
DELETE FROM passed;
UPDATE attempt SET passed_by = NULL;
ALTER TABLE passed ADD COLUMN angle REAL NOT NULL DEFAULT 0;
