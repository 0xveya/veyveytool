//! Where game files come from: a loose install or (feature `archives`) the
//! unpacker's single-file reads from BDT archives, so nothing is unpacked.
use crate::Title;
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub trait Source: Send + Sync {
    /// Raw bytes of a game path such as `/chr/c2240.anibnd.dcx`.
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    /// Read many game paths in parallel (sorted by archive offset when backed by BDT archives).
    fn read_batch(&self, paths: &[&str]) -> Vec<Result<Vec<u8>>> {
        use rayon::prelude::*;
        paths.par_iter().map(|p| self.read(p)).collect()
    }
    /// Known paths under a prefix, sorted.
    fn list(&self, prefix: &str) -> Vec<String>;
    fn exists(&self, path: &str) -> bool;
}

pub fn normalize(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_ascii() {
        let needs_slash = !trimmed.starts_with('/') && !trimmed.starts_with('\\');
        let mut out = String::with_capacity(trimmed.len() + usize::from(needs_slash));
        if needs_slash {
            out.push('/');
        }
        for b in trimmed.bytes() {
            out.push(match b {
                b'\\' => '/',
                b'A'..=b'Z' => (b + 32) as char,
                _ => b as char,
            });
        }
        return out;
    }
    let mut path = trimmed.to_lowercase().replace('\\', "/");
    if !path.starts_with('/') {
        path.insert(0, '/');
    }
    path
}

/// Append a path component normalized to lowercase (with `\` -> `/`) to `prefix`.
#[inline]
fn push_normalized_component(prefix: &str, name: &str) -> String {
    let mut out = String::with_capacity(prefix.len() + name.len() + 1);
    out.push_str(prefix);
    if !out.ends_with('/') {
        out.push('/');
    }
    if name.is_ascii() {
        for b in name.bytes() {
            out.push(match b {
                b'\\' => '/',
                b'A'..=b'Z' => (b + 32) as char,
                _ => b as char,
            });
        }
    } else {
        for ch in name.chars() {
            if ch == '\\' {
                out.push('/');
            } else {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

/// Files on disk (DSR ships everything loose).
pub struct Loose {
    /// Sorted by normalized lowercase `/`-prefixed relative path.
    files: Vec<(String, PathBuf)>,
}

impl Loose {
    pub fn open(dir: &Path) -> Self {
        use rayon::prelude::*;

        let root_canon = dir.canonicalize().ok();
        let mut root_files = Vec::new();
        let mut subdirs: Vec<(PathBuf, String, Option<PathBuf>)> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(name_str) = entry.file_name().into_string() else {
                    continue;
                };
                let key = push_normalized_component("/", &name_str);
                let ft = entry.file_type().ok();
                if ft.is_some_and(|t| t.is_file()) {
                    root_files.push((key, path));
                } else if path.is_dir() {
                    let target = if ft.is_some_and(|t| t.is_symlink()) {
                        path.canonicalize().ok()
                    } else {
                        None
                    };
                    if target.is_some() && target == root_canon {
                        continue;
                    }
                    subdirs.push((path, key, target));
                } else {
                    root_files.push((key, path));
                }
            }
        }

        // Walk top-level subdirectories in parallel across cores, tracking
        // incremental normalized prefixes to avoid repeated `strip_prefix`.
        let mut files: Vec<(String, PathBuf)> = subdirs
            .into_par_iter()
            .flat_map(|(sub_path, sub_prefix, sub_target)| {
                let mut local = Vec::new();
                let mut linked = HashSet::new();
                if let Some(rc) = &root_canon {
                    linked.insert(rc.clone());
                }
                if let Some(t) = sub_target {
                    linked.insert(t);
                }
                let mut stack = vec![(sub_path, sub_prefix)];
                while let Some((current, prefix)) = stack.pop() {
                    let Ok(entries) = std::fs::read_dir(&current) else {
                        continue;
                    };
                    for entry in entries.flatten() {
                        let path = entry.path();
                        let Ok(name_str) = entry.file_name().into_string() else {
                            continue;
                        };
                        let key = push_normalized_component(&prefix, &name_str);
                        let ft = entry.file_type().ok();
                        // Directory entries already identify most files. Links still need a lookup.
                        if ft.is_some_and(|t| t.is_file()) {
                            local.push((key, path));
                        } else if path.is_dir() {
                            let follow = !ft.is_some_and(|t| t.is_symlink())
                                || path.canonicalize().is_ok_and(|t| linked.insert(t));
                            if follow {
                                stack.push((path, key));
                            }
                        } else {
                            local.push((key, path));
                        }
                    }
                }
                local
            })
            .collect();
        files.extend(root_files);
        files.par_sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        files.dedup_by(|a, b| a.0 == b.0);
        Self { files }
    }
}

impl Source for Loose {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let key = normalize(path);
        let idx = self
            .files
            .binary_search_by(|(k, _)| k.as_str().cmp(key.as_str()))
            .ok()
            .with_context(|| format!("{path} not found"))?;
        let real = &self.files[idx].1;
        std::fs::read(real).with_context(|| format!("read {}", real.display()))
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        let prefix = normalize(prefix);
        let start = self
            .files
            .partition_point(|(k, _)| k.as_str() < prefix.as_str());
        self.files[start..]
            .iter()
            .take_while(|(k, _)| k.starts_with(&prefix))
            .map(|(k, _)| k.clone())
            .collect()
    }
    fn exists(&self, path: &str) -> bool {
        let key = normalize(path);
        self.files
            .binary_search_by(|(k, _)| k.as_str().cmp(key.as_str()))
            .is_ok()
    }
}

#[cfg(feature = "archives")]
impl Source for veyveytool_unpacker::GameFiles {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        veyveytool_unpacker::GameFiles::read(self, path)
    }
    fn read_batch(&self, paths: &[&str]) -> Vec<Result<Vec<u8>>> {
        veyveytool_unpacker::GameFiles::read_batch(self, paths)
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        veyveytool_unpacker::GameFiles::list(self, prefix)
    }
    fn exists(&self, path: &str) -> bool {
        veyveytool_unpacker::GameFiles::exists(self, path)
    }
}

/// Ensure the process-wide `session.sqlite` compressed cache backend is wired
/// into the unpacker (idempotent; no-op if already installed or unavailable).
#[cfg(all(feature = "archives", feature = "sqlite-cache"))]
pub fn ensure_sqlite_cache() {
    struct SessionCache;
    impl veyveytool_unpacker::CacheBackend for SessionCache {
        fn get(&self, kind: &str, key: &str) -> Option<Vec<u8>> {
            veyveytool_storage::session()
                .ok()?
                .cache_get(kind, key)
                .ok()?
        }
        fn put(&self, kind: &str, key: &str, source: &str, raw: &[u8]) {
            if let Ok(session) = veyveytool_storage::session() {
                let _ = session.cache_put(kind, key, source, raw);
            }
        }
    }
    if veyveytool_unpacker::cache_backend().is_none() {
        veyveytool_unpacker::install_cache_backend(std::sync::Arc::new(SessionCache));
    }
}

/// Open the right source for `title` in `dir`.
pub fn open(title: Title, dir: &Path) -> Result<Box<dyn Source>> {
    #[cfg(all(feature = "archives", feature = "sqlite-cache"))]
    ensure_sqlite_cache();
    match title {
        Title::DarkSoulsRemastered => Ok(Box::new(Loose::open(dir))),
        #[cfg(feature = "archives")]
        _ => {
            use veyveytool_unpacker::GameKind;
            let kind = match title {
                Title::DarkSoulsPtde => GameKind::DarkSoulsPtde,
                Title::DarkSouls2Scholar => GameKind::DarkSouls2Scholar,
                Title::DarkSouls3 => GameKind::DarkSouls3,
                Title::Sekiro => GameKind::Sekiro,
                _ => GameKind::EldenRing,
            };
            let keys = veyveytool_unpacker::KeySource::default();
            Ok(Box::new(veyveytool_unpacker::GameFiles::open_as(
                kind, dir, &keys,
            )?))
        }
        #[cfg(not(feature = "archives"))]
        _ => anyhow::bail!(
            "{} keeps its files in archives; rebuild with the `archives` feature",
            title.label()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loose_files_include_nested_and_linked_directories() {
        let dir = tempfile::tempdir().unwrap();
        let chr = dir.path().join("Chr");
        std::fs::create_dir(&chr).unwrap();
        std::fs::write(chr.join("A.bin"), b"abc").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&chr, dir.path().join("link")).unwrap();
        let check = |files: &dyn Source| {
            assert_eq!(files.read("/chr/a.bin").unwrap(), b"abc");
            #[cfg(unix)]
            assert_eq!(files.read("/link/a.bin").unwrap(), b"abc");
        };
        check(&Loose::open(dir.path()));
        #[cfg(feature = "archives")]
        check(&veyveytool_unpacker::GameFiles::from_archives(
            veyveytool_unpacker::GameKind::DarkSoulsRemastered,
            dir.path(),
            Vec::new(),
        ));
    }
}
