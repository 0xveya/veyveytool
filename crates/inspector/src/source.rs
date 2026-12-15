//! Where game files come from: a loose install or (feature `archives`) the
//! unpacker's single-file reads from BDT archives, so nothing is unpacked.
use crate::Title;
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub trait Source: Send + Sync {
    /// Raw bytes of a game path such as `/chr/c2240.anibnd.dcx`.
    fn read(&self, path: &str) -> Result<Vec<u8>>;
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

/// Files on disk (DSR ships everything loose).
pub struct Loose {
    files: BTreeMap<String, PathBuf>,
}

impl Loose {
    pub fn open(dir: &Path) -> Self {
        let mut files = BTreeMap::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(current) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&current) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if let Some(rel) = path.strip_prefix(dir).ok().and_then(|r| r.to_str()) {
                    files.insert(normalize(rel), path);
                }
            }
        }
        Self { files }
    }
}

impl Source for Loose {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        let real = self
            .files
            .get(&normalize(path))
            .with_context(|| format!("{path} not found"))?;
        std::fs::read(real).with_context(|| format!("read {}", real.display()))
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        let prefix = normalize(prefix);
        self.files
            .range(prefix.clone()..)
            .take_while(|(k, _)| k.starts_with(&prefix))
            .map(|(k, _)| k.clone())
            .collect()
    }
    fn exists(&self, path: &str) -> bool {
        self.files.contains_key(&normalize(path))
    }
}

#[cfg(feature = "archives")]
impl Source for veyveytool_unpacker::GameFiles {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        veyveytool_unpacker::GameFiles::read(self, path)
    }
    fn list(&self, prefix: &str) -> Vec<String> {
        veyveytool_unpacker::GameFiles::list(self, prefix)
    }
    fn exists(&self, path: &str) -> bool {
        veyveytool_unpacker::GameFiles::exists(self, path)
    }
}

/// Open the right source for `title` in `dir`.
pub fn open(title: Title, dir: &Path) -> Result<Box<dyn Source>> {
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
