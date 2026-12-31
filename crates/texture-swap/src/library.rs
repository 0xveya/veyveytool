use crate::{
    GameFiles, Target, archive, atomic, digest, outside_game, override_path, picture, relative,
    sibling,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Replacement {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub source: PathBuf,
    pub picture: String,
    pub targets: Vec<Target>,
}

impl Replacement {
    pub fn file_count(&self) -> usize {
        self.targets
            .iter()
            .map(|t| &t.file)
            .collect::<BTreeSet<_>>()
            .len()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Library {
    pub items: Vec<Replacement>,
    pub disabled: bool,
    folder: String,
    bases: BTreeMap<String, String>,
}

impl Library {
    pub fn active(&self) -> bool {
        !self.disabled && self.items.iter().any(|r| r.enabled)
    }

    fn files(&self) -> BTreeMap<&str, Vec<(&Target, &str)>> {
        let mut files = BTreeMap::<_, Vec<_>>::new();
        for r in self.items.iter().filter(|r| r.enabled) {
            for target in &r.targets {
                files
                    .entry(target.file.as_str())
                    .or_default()
                    .push((target, r.picture.as_str()));
            }
        }
        files
    }
}

pub enum Change {
    Put(PathBuf, Vec<Target>),
    Toggle(String),
    Remove(String),
    Restore(Vec<Replacement>),
}

/// A private directory per game. Only the current generation is mounted.
#[derive(Clone, Debug)]
pub struct Store(pub PathBuf);

impl Store {
    /// Call right before the game starts with `folder`. It then stays alive
    /// across edits until the next start.
    pub fn mount(&self, folder: &Path) -> Result<()> {
        let _lock = self.lock()?;
        let library = self.load()?;
        ensure!(
            self.folder(&library)? == folder,
            "Textures changed during launch. Try again"
        );
        let marker = self.0.join("mounted");
        let last = fs::read_to_string(&marker).unwrap_or_default();
        atomic(&marker, library.folder.as_bytes())?;
        if last != library.folder
            && last.starts_with("mod-")
            && relative(&last)?.components().count() == 1
        {
            let _ = fs::remove_dir_all(self.0.join(last));
        }
        Ok(())
    }

    pub fn load(&self) -> Result<Library> {
        let bytes = match fs::read(self.0.join("library.json")) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Library::default()),
            Err(e) => return Err(e.into()),
        };
        let library: Library = serde_json::from_slice(&bytes)?;
        self.folder(&library)?;
        Ok(library)
    }

    pub fn folder(&self, library: &Library) -> Result<PathBuf> {
        let name = &library.folder;
        ensure!(
            name.starts_with("mod-") && relative(name)?.components().count() == 1,
            "Invalid texture folder"
        );
        Ok(self.0.join(name))
    }

    pub fn saved(&self, item: &Replacement) -> Result<PathBuf> {
        Ok(self.0.join("pictures").join(relative(&item.picture)?))
    }

    fn lock(&self) -> Result<fs::File> {
        outside_game(&self.0)?;
        fs::create_dir_all(&self.0)?;
        let lock = fs::File::options()
            .create(true)
            // Windows locks no file that is only appended to.
            .read(true)
            .append(true)
            .open(self.0.join("lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn set_disabled(&self, disabled: bool) -> Result<Library> {
        let _lock = self.lock()?;
        let mut library = self.load()?;
        ensure!(!library.folder.is_empty(), "No replacements");
        library.disabled = disabled;
        atomic(&self.0.join("library.json"), &serde_json::to_vec(&library)?)?;
        Ok(library)
    }

    fn put(&self, library: &mut Library, source: PathBuf, targets: Vec<Target>) -> Result<()> {
        let name = targets
            .first()
            .context("No textures selected")?
            .name
            .clone();
        let bytes = fs::read(&source).with_context(|| source.display().to_string())?;
        let ext = source
            .extension()
            .and_then(|e| e.to_str())
            .context("Missing picture extension")?;
        ensure!(
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "tga" | "jpg" | "jpeg" | "dds"
            ),
            "Unsupported picture"
        );
        picture(&bytes, ext)?;
        let filename = format!("{}.{ext}", digest(&bytes));
        let id = digest(&serde_json::to_vec(&targets)?);
        let item = Replacement {
            id,
            name,
            enabled: true,
            source: std::path::absolute(source)?,
            picture: filename,
            targets,
        };
        let saved = self.saved(&item)?;
        if !saved.exists() {
            atomic(&saved, &bytes)?;
        }
        for r in &mut library.items {
            r.targets.retain(|t| {
                !item
                    .targets
                    .iter()
                    .any(|n| n.file == t.file && n.chain == t.chain)
            });
        }
        library.items.retain(|r| !r.targets.is_empty());
        library.items.push(item);
        Ok(())
    }

    /// Rebuild changed files only, including when a different mod wins. Publish
    /// the complete folder and its metadata together by replacing one pointer.
    pub fn apply(
        &self,
        game: &GameFiles,
        mods: &[PathBuf],
        changes: Vec<Change>,
    ) -> Result<Library> {
        let _lock = self.lock()?;
        let old = self.load()?;
        let mut next = old.clone();
        for change in changes {
            match change {
                Change::Put(source, targets) => self.put(&mut next, source, targets)?,
                Change::Toggle(id) => {
                    let r = next
                        .items
                        .iter_mut()
                        .find(|r| r.id == id)
                        .context("Texture missing")?;
                    r.enabled = !r.enabled;
                }
                Change::Remove(id) => next.items.retain(|r| r.id != id),
                Change::Restore(items) => next.items = items,
            }
        }
        let previous = old.files();
        let files = next.files();
        let mut bases = BTreeMap::new();
        let mut images = BTreeMap::new();
        let temp = tempfile::Builder::new()
            .prefix("mod-")
            .tempdir_in(&self.0)?;
        let mut rebuilt = false;
        for (file, edits) in files {
            relative(file)?;
            let stamp = base_stamp(game, mods, file)?;
            let same = previous.get(file) == Some(&edits) && old.bases.get(file) == Some(&stamp);
            bases.insert(file.to_owned(), stamp);
            if same && link_file(&self.folder(&old)?, temp.path(), file)? {
                continue;
            }
            rebuilt = true;
            for (_, picture_name) in &edits {
                if !images.contains_key(picture_name) {
                    let path = self.0.join("pictures").join(relative(picture_name)?);
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .context("Missing extension")?;
                    images.insert(*picture_name, picture(&fs::read(&path)?, ext)?);
                }
            }
            let edits: Vec<_> = edits
                .iter()
                .map(|(target, name)| (*target, &images[name]))
                .collect();
            archive::build(game, mods, file, &edits, temp.path())
                .with_context(|| format!("Replacing {file}"))?;
        }
        if !rebuilt && next == old {
            return Ok(old);
        }
        next.bases = bases;
        next.folder = temp
            .path()
            .file_name()
            .context("Missing folder")?
            .to_string_lossy()
            .into_owned();
        atomic(&self.0.join("library.json"), &serde_json::to_vec(&next)?)?;
        let _ = temp.keep();
        if !old.folder.is_empty()
            && fs::read_to_string(self.0.join("mounted")).ok().as_ref() != Some(&old.folder)
        {
            let _ = fs::remove_dir_all(self.folder(&old)?);
        }
        Ok(next)
    }

    pub fn export(&self, destination: &Path) -> Result<()> {
        outside_game(destination)?;
        let _lock = self.lock()?;
        let library = self.load()?;
        let source = self.folder(&library)?;
        ensure!(!destination.exists(), "Choose a new folder");
        fs::create_dir_all(destination)?;
        for file in library.files().keys() {
            let beside = sibling(file, |p| source.join(p).is_file());
            for part in std::iter::once(file.to_string()).chain(beside) {
                let path = destination.join(relative(&part)?);
                fs::create_dir_all(path.parent().context("Missing folder")?)?;
                fs::copy(source.join(part), path)?;
            }
        }
        Ok(())
    }
}

fn base_stamp(game: &GameFiles, mods: &[PathBuf], file: &str) -> Result<String> {
    let mut stamps = Vec::new();
    let beside = sibling(file, |p| override_path(mods, p).is_some() || game.exists(p));
    for name in std::iter::once(file.to_owned()).chain(beside) {
        let paths = if let Some(path) = override_path(mods, &name) {
            vec![path]
        } else {
            use veyveytool_unpacker::Location;
            match game
                .locate(&name)
                .with_context(|| format!("Missing {name}"))?
            {
                Location::Loose(path) => vec![path],
                Location::Archive { archive, .. } => {
                    let a = &game.archives[archive];
                    vec![a.header_path.clone(), a.data_path.clone()]
                }
            }
        };
        for path in paths {
            let metadata = fs::metadata(&path)?;
            stamps.push((path, metadata.len(), metadata.modified()?));
        }
    }
    Ok(digest(&serde_json::to_vec(&stamps)?))
}

fn link_file(from: &Path, to: &Path, file: &str) -> Result<bool> {
    let parts: Vec<_> = std::iter::once(file.to_owned())
        .chain(sibling(file, |p| from.join(p).is_file()))
        .collect();
    if parts.iter().any(|p| !from.join(p).is_file()) {
        return Ok(false);
    }
    for part in parts {
        let path = to.join(&part);
        fs::create_dir_all(path.parent().context("Missing folder")?)?;
        if fs::hard_link(from.join(&part), &path).is_err() {
            fs::copy(from.join(part), path)?;
        }
    }
    Ok(true)
}
