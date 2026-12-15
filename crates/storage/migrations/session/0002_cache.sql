-- Compressed, size-bounded disposable cache (decrypted BHD5 headers, parsed
-- game catalogs, map indices) tracked with hit counts and LRU timestamps.
CREATE TABLE cache_blob (
    kind TEXT NOT NULL,
    key TEXT NOT NULL,
    source TEXT NOT NULL,
    compressed INTEGER NOT NULL,
    raw_bytes INTEGER NOT NULL,
    stored_bytes INTEGER NOT NULL,
    payload BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    hits INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (kind, key)
) WITHOUT ROWID;

CREATE INDEX cache_blob_lru ON cache_blob (last_used_at);
