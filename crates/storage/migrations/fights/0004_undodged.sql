-- How close it would have come if the player hadn't dodged. What was worked out without it is
-- worked out again.
DELETE FROM passed;
UPDATE attempt SET passed_by = NULL;
ALTER TABLE passed ADD COLUMN gap_undodged REAL NOT NULL DEFAULT 0;
