-- The recorded moment of a boss fight that a strategy note is about, see
-- `veyveytool_notes::Strat`. It is only ever read and written as a whole.
ALTER TABLE note ADD COLUMN strat TEXT CHECK (strat IS NULL OR json_valid(strat));
