-- Disposable per-machine state: detached pane windows, canvas cameras. Kept
-- apart from data.sqlite so its churn never touches user data or backups.
CREATE TABLE session_item (
    key TEXT PRIMARY KEY NOT NULL,
    data TEXT NOT NULL CHECK (json_valid(data)),
    updated INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE session_import (
    source TEXT PRIMARY KEY NOT NULL,
    imported_at INTEGER NOT NULL
) WITHOUT ROWID;
