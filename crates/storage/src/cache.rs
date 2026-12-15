//! Compressed, size-bounded cache stored in `session.sqlite`.
//!
//! Blobs are compressed with fast `zlib-rs` deflate (falling back to raw if
//! compression does not save space), tracked with hit counts and LRU
//! timestamps, and automatically evicted oldest-first whenever total stored
//! bytes exceed the configured budget (default 24 MiB).
use super::*;
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use std::io::{Read, Write};

/// Default total storage budget across all cached blobs (24 MiB).
pub const DEFAULT_CACHE_BUDGET_BYTES: i64 = 24 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheKindStats {
    pub kind: String,
    pub entries: u64,
    pub raw_bytes: u64,
    pub stored_bytes: u64,
    pub hits: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub entries: u64,
    pub raw_bytes: u64,
    pub stored_bytes: u64,
    pub hits: u64,
    pub budget_bytes: u64,
    pub by_kind: Vec<CacheKindStats>,
}

fn cache_budget() -> i64 {
    std::env::var("VEYVEYTOOL_CACHE_MAX_MIB")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .map(|mib| (mib.clamp(1, 512)) << 20)
        .unwrap_or(DEFAULT_CACHE_BUDGET_BYTES)
}

fn compress_payload(raw: &[u8]) -> (bool, Vec<u8>) {
    if raw.len() < 128 {
        return (false, raw.to_vec());
    }
    let mut enc = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    if enc.write_all(raw).is_ok()
        && let Ok(compressed) = enc.finish()
        && compressed.len() + 32 < raw.len()
    {
        return (true, compressed);
    }
    (false, raw.to_vec())
}

fn decompress_payload(compressed: bool, payload: &[u8], raw_bytes: usize) -> Result<Vec<u8>> {
    if !compressed {
        return Ok(payload.to_vec());
    }
    let mut out = Vec::with_capacity(raw_bytes);
    let mut dec = DeflateDecoder::new(payload);
    dec.read_to_end(&mut out)
        .context("Decompress cached blob")?;
    Ok(out)
}

impl Session {
    /// Look up a cached blob by `(kind, key)`, updating its LRU timestamp and
    /// hit counter on hit.
    pub fn cache_get(&self, kind: &str, key: &str) -> Result<Option<Vec<u8>>> {
        let pool = self.pool.clone();
        let kind = kind.to_owned();
        let key = key.to_owned();
        let row: Option<(i64, i64, Vec<u8>)> = self.runtime.run(async move {
            let found: Option<(i64, i64, Vec<u8>)> = sqlx::query_as(
                "SELECT compressed, raw_bytes, payload FROM cache_blob WHERE kind = ? AND key = ?",
            )
            .bind(&kind)
            .bind(&key)
            .fetch_optional(&pool)
            .await?;
            if found.is_some() {
                let _ = sqlx::query(
                    "UPDATE cache_blob SET last_used_at = ?, hits = hits + 1 WHERE kind = ? AND key = ?",
                )
                .bind(now())
                .bind(&kind)
                .bind(&key)
                .execute(&pool)
                .await;
            }
            Ok(found)
        })?;
        match row {
            Some((compressed, raw_bytes, payload)) => Ok(Some(decompress_payload(
                compressed != 0,
                &payload,
                raw_bytes.max(0) as usize,
            )?)),
            None => Ok(None),
        }
    }

    /// Compress and store a cache blob, enforcing the storage budget via LRU
    /// eviction. Returns the stored byte count.
    pub fn cache_put(&self, kind: &str, key: &str, source: &str, raw: &[u8]) -> Result<usize> {
        let budget = cache_budget();
        let (compressed, payload) = compress_payload(raw);
        let stored_bytes = payload.len() as i64;
        // Skip caching single blobs larger than the entire cache budget.
        if stored_bytes > budget {
            return Ok(0);
        }
        let raw_bytes = raw.len() as i64;
        let pool = self.pool.clone();
        let kind = kind.to_owned();
        let key = key.to_owned();
        let source = source.to_owned();
        let stored_len = payload.len();
        self.runtime.run(async move {
            let ts = now();
            let mut tx = pool.begin().await?;
            // Drop any previous cache entries for the exact same `(kind, source)`
            // with a different key (e.g. after a game patch changed mtime/size).
            sqlx::query("DELETE FROM cache_blob WHERE kind = ? AND source = ? AND key != ?")
                .bind(&kind)
                .bind(&source)
                .bind(&key)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO cache_blob (kind, key, source, compressed, raw_bytes, stored_bytes, payload, created_at, last_used_at, hits)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 1)
                 ON CONFLICT (kind, key) DO UPDATE SET
                   source = excluded.source,
                   compressed = excluded.compressed,
                   raw_bytes = excluded.raw_bytes,
                   stored_bytes = excluded.stored_bytes,
                   payload = excluded.payload,
                   last_used_at = excluded.last_used_at",
            )
            .bind(&kind)
            .bind(&key)
            .bind(&source)
            .bind(i64::from(compressed))
            .bind(raw_bytes)
            .bind(stored_bytes)
            .bind(&payload)
            .bind(ts)
            .bind(ts)
            .execute(&mut *tx)
            .await?;

            // Evict least-recently-used rows until total stored bytes <= budget.
            let mut total: i64 =
                sqlx::query_scalar("SELECT COALESCE(SUM(stored_bytes), 0) FROM cache_blob")
                    .fetch_one(&mut *tx)
                    .await?;
            if total > budget {
                let victims: Vec<(String, String, i64)> = sqlx::query_as(
                    "SELECT kind, key, stored_bytes FROM cache_blob
                     WHERE NOT (kind = ? AND key = ?)
                     ORDER BY last_used_at ASC",
                )
                .bind(&kind)
                .bind(&key)
                .fetch_all(&mut *tx)
                .await?;
                for (vk, vkey, vsz) in victims {
                    if total <= budget {
                        break;
                    }
                    sqlx::query("DELETE FROM cache_blob WHERE kind = ? AND key = ?")
                        .bind(&vk)
                        .bind(&vkey)
                        .execute(&mut *tx)
                        .await?;
                    total -= vsz;
                }
            }
            tx.commit().await?;
            Ok(())
        })?;
        Ok(stored_len)
    }

    /// Inspect current cache storage usage and hit stats.
    pub fn cache_stats(&self) -> Result<CacheStats> {
        let pool = self.pool.clone();
        let budget = cache_budget() as u64;
        self.runtime.run(async move {
            let rows: Vec<(String, i64, i64, i64, i64)> = sqlx::query_as(
                "SELECT kind, COUNT(*), COALESCE(SUM(raw_bytes), 0), COALESCE(SUM(stored_bytes), 0), COALESCE(SUM(hits), 0)
                 FROM cache_blob GROUP BY kind ORDER BY kind",
            )
            .fetch_all(&pool)
            .await?;
            let mut stats = CacheStats {
                budget_bytes: budget,
                ..Default::default()
            };
            for (kind, entries, raw_bytes, stored_bytes, hits) in rows {
                let ks = CacheKindStats {
                    kind,
                    entries: entries.max(0) as u64,
                    raw_bytes: raw_bytes.max(0) as u64,
                    stored_bytes: stored_bytes.max(0) as u64,
                    hits: hits.max(0) as u64,
                };
                stats.entries += ks.entries;
                stats.raw_bytes += ks.raw_bytes;
                stats.stored_bytes += ks.stored_bytes;
                stats.hits += ks.hits;
                stats.by_kind.push(ks);
            }
            Ok(stats)
        })
    }

    /// Remove cached blobs whose `source` file/directory no longer exists on disk.
    pub fn cache_prune_missing(&self) -> Result<usize> {
        let pool = self.pool.clone();
        self.runtime.run(async move {
            let rows: Vec<(String, String, String)> =
                sqlx::query_as("SELECT kind, key, source FROM cache_blob")
                    .fetch_all(&pool)
                    .await?;
            let mut removed = 0usize;
            for (kind, key, source) in rows {
                if !source.is_empty() && !Path::new(&source).exists() {
                    sqlx::query("DELETE FROM cache_blob WHERE kind = ? AND key = ?")
                        .bind(&kind)
                        .bind(&key)
                        .execute(&pool)
                        .await?;
                    removed += 1;
                }
            }
            Ok(removed)
        })
    }

    /// Clear all cached blobs (optionally filtered by `kind`).
    pub fn cache_clear(&self, kind: Option<&str>) -> Result<()> {
        let pool = self.pool.clone();
        let kind = kind.map(str::to_owned);
        self.runtime.run(async move {
            if let Some(k) = kind {
                sqlx::query("DELETE FROM cache_blob WHERE kind = ?")
                    .bind(k)
                    .execute(&pool)
                    .await?;
            } else {
                sqlx::query("DELETE FROM cache_blob").execute(&pool).await?;
            }
            Ok(())
        })
    }
}
