//! Strategy notes for bosses and their attacks.
//!
//! A [`Note`] belongs to one game and is attached to any number of
//! [`Target`]s: a boss (model id), one of its attacks (animation id) or an AI
//! act. Its text can reference attacks, acts, bosses and its own media with
//! `[[...]]` links (see [`Reference`]), and it can carry images and videos
//! with timestamps. Notes travel as JSON [`Bundle`]s with images embedded.
use anyhow::{Context, Result, bail, ensure};
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// What a note is about.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Target {
    /// A concrete NPC/AI binding, independent of shared model assets.
    Encounter { chr: u32, key: String },
    /// A boss or enemy by model id (`c2240` = 2240).
    Boss { chr: u32 },
    /// One attack: the animation the AI plays (`a00_3000` = 3000).
    Attack { chr: u32, animation: u32 },
    /// An AI act (battle id and act number, as in the target view).
    Act { battle_id: u32, act: u32 },
}

impl Target {
    pub fn chr(&self) -> Option<u32> {
        match self {
            Self::Boss { chr } | Self::Attack { chr, .. } | Self::Encounter { chr, .. } => {
                Some(*chr)
            }
            Self::Act { battle_id, .. } => Some(battle_id / 100),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Encounter { key, .. } => key.clone(),
            Self::Boss { chr } => format!("c{chr:04}"),
            Self::Attack { chr, animation } => format!("c{chr:04} attack {animation}"),
            Self::Act { battle_id, act } => format!("{battle_id} act {act}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Media {
    /// An image on disk (absolute, or relative to the media folder).
    Image {
        path: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        caption: String,
    },
    /// A video URL or file, optionally starting at a timestamp.
    Video {
        source: String,
        #[serde(default)]
        start: u32,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        caption: String,
    },
}

impl Media {
    pub fn caption(&self) -> &str {
        match self {
            Self::Image { caption, .. } | Self::Video { caption, .. } => caption,
        }
    }

    /// Whether a video is a web address. Anything else is a file.
    pub fn is_online(&self) -> bool {
        matches!(self, Self::Video { source, .. }
            if source.starts_with("https://") || source.starts_with("http://"))
    }

    /// Where to open a video at its start time: YouTube/Twitch URLs get a
    /// `t=` parameter; files are returned as-is (players take `--start`).
    pub fn video_url(&self, at: Option<u32>) -> Option<String> {
        let Self::Video { source, start, .. } = self else {
            return None;
        };
        let seconds = at.unwrap_or(*start);
        if seconds == 0 || !self.is_online() {
            return Some(source.clone());
        }
        let joiner = if source.contains('?') { '&' } else { '?' };
        if source.contains("twitch.tv") {
            let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
            return Some(format!("{source}{joiner}t={h}h{m}m{s}s"));
        }
        Some(format!("{source}{joiner}t={seconds}"))
    }
}

/// A recorded moment of a boss fight that a strategy is about. It has everything
/// there is to show of it, so it still makes sense without the recording.
///
/// Times are in seconds since the boss began the attack.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Strat {
    /// What fights against the boss are recorded under.
    pub boss: String,
    /// The NPC parameter of the boss that attacked, and the act that it used.
    pub param: u32,
    pub act: u8,
    /// The animations of its attacks.
    #[serde(default)]
    pub attacks: Vec<i32>,
    /// The names of the category and of the weapons.
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub weapon: String,
    #[serde(default)]
    pub parts: Vec<StratPart>,
    /// From when until when the player could attack after the last part.
    #[serde(default)]
    pub opening: Option<(f32, f32)>,
    /// What the player did meanwhile, in order.
    #[serde(default)]
    pub deeds: Vec<Deed>,
    /// What the player did to the boss.
    #[serde(default)]
    pub damage: i64,
    /// When the fight began, in Unix milliseconds, and when the attack did, in the
    /// time of the recording.
    #[serde(default)]
    pub began_at: i64,
    #[serde(default)]
    pub at: u64,
}

impl Strat {
    /// Whether every time in it is one that an attack can have. A damaged one can be
    /// too large to be stored.
    pub fn is_possible(&self) -> bool {
        const LONGEST: f32 = 3600.;
        let parts = self.parts.iter().map(|part| (part.from, part.until));
        let deeds = self.deeds.iter().map(|deed| (deed.from, deed.until));
        let mut spans = parts.chain(deeds).chain(self.opening);
        spans.all(|(from, until)| from.abs() <= LONGEST && until.abs() <= LONGEST)
    }
}

/// One part of the attack of a [`Strat`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StratPart {
    /// When it could hit.
    pub from: f32,
    pub until: f32,
    /// What the player did about it, such as "Rolled".
    pub did: String,
    /// Whether it hit the player.
    #[serde(default)]
    pub hit: bool,
}

/// Something the player did in a [`Strat`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Deed {
    pub name: String,
    pub from: f32,
    pub until: f32,
    /// Whether it was an attack.
    #[serde(default)]
    pub attack: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    /// Game short id (`dsr`, `ds2`, `ds3`, `er`, ...).
    pub game: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub media: Vec<Media>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Set for a note about a recorded moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strat: Option<Strat>,
    /// Unix seconds.
    #[serde(default)]
    pub updated: u64,
}

impl Note {
    pub fn references(&self) -> Vec<Reference> {
        references(&self.body)
    }

    pub fn is_about(&self, target: &Target) -> bool {
        self.targets.contains(target)
            || self
                .references()
                .iter()
                .any(|r| r.target(self.boss()).as_ref() == Some(target))
    }

    /// Legacy model notes are shared; explicit encounter notes stay with their binding.
    pub fn in_encounter(&self, key: &str) -> bool {
        !self
            .targets
            .iter()
            .any(|target| matches!(target, Target::Encounter { .. }))
            || self.targets.iter().any(
                |target| matches!(target, Target::Encounter { key: found, .. } if found == key),
            )
    }

    /// Whether the note shows up under this encounter of `game`.
    pub fn is_for(&self, game: &str, chr: u32, key: &str) -> bool {
        self.game == game && self.about_boss(chr) && self.in_encounter(key)
    }

    /// The boss this note is mainly about, if any.
    pub fn boss(&self) -> Option<u32> {
        self.targets.iter().find_map(Target::chr)
    }

    /// Whether the note is attached to or mentions this boss at all.
    pub fn about_boss(&self, chr: u32) -> bool {
        self.targets.iter().any(|t| t.chr() == Some(chr))
            || self
                .references()
                .iter()
                .any(|r| r.target(self.boss()).and_then(|t| t.chr()) == Some(chr))
    }
}

/// A `[[...]]` link in a note body.
///
/// - `[[attack:3000]]` (this note's boss) or `[[attack:c2240:3000]]`
/// - `[[act:224000:1]]`, `[[boss:c2240]]`
/// - `[[image:1]]`, `[[video:1]]`, `[[video:1@1:23]]` (media are 1-based)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    /// Byte range of the whole `[[...]]` in the body.
    pub span: std::ops::Range<usize>,
    pub kind: ReferenceKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    Attack { chr: Option<u32>, animation: u32 },
    Act { battle_id: u32, act: u32 },
    Boss { chr: u32 },
    Image { index: usize },
    Video { index: usize, at: Option<u32> },
}

impl Reference {
    /// The target this link points at, resolving `[[attack:N]]` against the
    /// note's boss.
    pub fn target(&self, boss: Option<u32>) -> Option<Target> {
        match &self.kind {
            ReferenceKind::Attack { chr, animation } => Some(Target::Attack {
                chr: chr.or(boss)?,
                animation: *animation,
            }),
            ReferenceKind::Act { battle_id, act } => Some(Target::Act {
                battle_id: *battle_id,
                act: *act,
            }),
            ReferenceKind::Boss { chr } => Some(Target::Boss { chr: *chr }),
            _ => None,
        }
    }

    pub fn label(&self) -> String {
        match &self.kind {
            ReferenceKind::Attack {
                chr: Some(chr),
                animation,
            } => format!("c{chr:04} · {animation}"),
            ReferenceKind::Attack { animation, .. } => format!("attack {animation}"),
            ReferenceKind::Act { act, .. } => format!("act {act}"),
            ReferenceKind::Boss { chr } => format!("c{chr:04}"),
            ReferenceKind::Image { index } => format!("image {index}"),
            ReferenceKind::Video {
                index,
                at: Some(at),
            } => format!("video {index} @ {}", timestamp(*at)),
            ReferenceKind::Video { index, .. } => format!("video {index}"),
        }
    }
}

fn chr(text: &str) -> Option<u32> {
    text.trim().trim_start_matches(['c', 'C']).parse().ok()
}

/// `83`, `1:23` or `1:02:03` -> seconds.
pub fn parse_timestamp(text: &str) -> Option<u32> {
    text.trim().split(':').try_fold(0u32, |acc, part| {
        acc.checked_mul(60)?.checked_add(part.parse().ok()?)
    })
}

pub fn timestamp(seconds: u32) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

pub fn references(body: &str) -> Vec<Reference> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = body[from..].find("[[").map(|i| i + from) {
        let Some(close) = body[open..].find("]]").map(|i| i + open) else {
            break;
        };
        let inner = &body[open + 2..close];
        let parts: Vec<&str> = inner.split(':').collect();
        let kind = match parts.as_slice() {
            ["attack", anim] => anim
                .trim()
                .parse()
                .ok()
                .map(|animation| ReferenceKind::Attack {
                    chr: None,
                    animation,
                }),
            ["attack", c, anim] => {
                anim.trim()
                    .parse()
                    .ok()
                    .map(|animation| ReferenceKind::Attack {
                        chr: chr(c),
                        animation,
                    })
            }
            ["act", battle, act] => battle
                .trim()
                .parse()
                .ok()
                .zip(act.trim().parse().ok())
                .map(|(battle_id, act)| ReferenceKind::Act { battle_id, act }),
            ["boss", c] => chr(c).map(|chr| ReferenceKind::Boss { chr }),
            ["image", i] => i
                .trim()
                .parse()
                .ok()
                .map(|index| ReferenceKind::Image { index }),
            ["video", rest @ ..] => {
                let rest = rest.join(":");
                let (index, at) = match rest.split_once('@') {
                    Some((i, t)) => (i.trim().parse().ok(), parse_timestamp(t)),
                    None => (rest.trim().parse().ok(), None),
                };
                index.map(|index| ReferenceKind::Video { index, at })
            }
            _ => None,
        };
        if let Some(kind) = kind {
            out.push(Reference {
                span: open..close + 2,
                kind,
            });
        }
        from = close + 2;
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteBook {
    #[serde(default)]
    pub notes: Vec<Note>,
}

impl NoteBook {
    /// A fresh id no note here uses (see [`random_id`]).
    pub fn next_id(&self) -> u64 {
        loop {
            let id = random_id();
            if self.get(id).is_none() {
                return id;
            }
        }
    }

    pub fn create(&mut self, game: &str, title: &str, targets: Vec<Target>) -> u64 {
        let id = self.next_id();
        self.notes.push(Note {
            id,
            game: game.to_owned(),
            title: title.to_owned(),
            body: String::new(),
            targets,
            media: Vec::new(),
            tags: Vec::new(),
            strat: None,
            updated: now(),
        });
        id
    }

    pub fn get(&self, id: u64) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn edit(&mut self, id: u64, change: impl FnOnce(&mut Note)) -> bool {
        match self.notes.iter_mut().find(|n| n.id == id) {
            Some(note) => {
                change(note);
                note.updated = now();
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, id: u64) -> Option<Note> {
        let index = self.notes.iter().position(|n| n.id == id)?;
        Some(self.notes.remove(index))
    }

    /// Notes of `game` attached to or mentioning `target`, newest first.
    pub fn about<'a>(
        &'a self,
        game: &'a str,
        target: &'a Target,
    ) -> impl Iterator<Item = &'a Note> + 'a {
        let mut notes: Vec<&Note> = self
            .notes
            .iter()
            .filter(move |n| n.game == game && n.is_about(target))
            .collect();
        notes.sort_by_key(|n| std::cmp::Reverse(n.updated));
        notes.into_iter()
    }

    /// The strategies against the boss whose fights are recorded under `boss`, in the
    /// order in which they were made.
    pub fn strats<'a>(
        &'a self,
        game: &'a str,
        boss: &'a str,
    ) -> impl Iterator<Item = (&'a Note, &'a Strat)> {
        let notes = self.notes.iter().filter(move |note| note.game == game);
        let strats = notes.filter_map(|note| Some((note, note.strat.as_ref()?)));
        strats.filter(move |(_, strat)| strat.boss == boss)
    }

    /// Notes scoped to one encounter.
    pub fn for_encounter(&self, game: &str, chr: u32, key: &str) -> Vec<&Note> {
        let mut notes: Vec<_> = self
            .notes
            .iter()
            .filter(|note| note.is_for(game, chr, key))
            .collect();
        notes.sort_by_key(|note| std::cmp::Reverse(note.updated));
        notes
    }

    /// Bundle `ids` (all notes when empty) with their images embedded. The
    /// images that couldn't be are in [`Bundle::left_out`].
    pub fn export(&self, ids: &[u64], media_dirs: &[&Path]) -> Result<Bundle> {
        let notes: Vec<Note> = self
            .notes
            .iter()
            .filter(|n| ids.is_empty() || ids.contains(&n.id))
            .cloned()
            .collect();
        let mut files: Vec<EmbeddedFile> = Vec::new();
        let mut left_out: Vec<String> = Vec::new();
        for media in notes.iter().flat_map(|note| &note.media) {
            let Media::Image { path, .. } = media else {
                continue;
            };
            if missing_image(path).is_some()
                || left_out.contains(path)
                || files.iter().any(|file| file.path == *path)
            {
                continue;
            }
            match read_image(&resolve_in(media_dirs, path)) {
                Ok(bytes) => files.push(EmbeddedFile {
                    path: path.clone(),
                    data: base64::engine::general_purpose::STANDARD.encode(bytes),
                }),
                Err(_) => left_out.push(path.clone()),
            }
        }
        Ok(Bundle {
            format: BUNDLE_FORMAT.into(),
            version: 2,
            notes,
            files,
            left_out,
            labels: Default::default(),
        })
    }

    /// Import shared names alongside notes, keeping local names on conflict.
    pub fn import_with_labels(
        &mut self,
        bundle: Bundle,
        media_dir: &Path,
        labels: &mut veyveytool_labels::Book,
    ) -> Result<(usize, veyveytool_labels::Merge)> {
        bundle.labels.validate()?;
        let incoming = bundle.labels.clone();
        let changed = self.import(bundle, media_dir)?;
        Ok((changed, labels.merge(&incoming)?))
    }

    /// Merge a bundle. Images are written into `media_dir`; notes whose id
    /// already exists are kept if unchanged, replaced if the import is newer,
    /// and otherwise added as a copy. Returns how many notes were added or
    /// updated.
    pub fn import(&mut self, bundle: Bundle, media_dir: &Path) -> Result<usize> {
        ensure!(
            bundle.format == BUNDLE_FORMAT,
            "not a veyveytool notes bundle"
        );
        ensure!(
            bundle.version <= 2,
            "bundle version {} is newer than this build",
            bundle.version
        );
        // The database holds no larger ones, and one alone would keep all other
        // notes from being saved.
        const LARGEST: u64 = i64::MAX as u64;
        for note in &bundle.notes {
            ensure!(
                note.id <= LARGEST && note.updated <= LARGEST,
                "the note \"{}\" has a damaged id or time",
                note.title
            );
            ensure!(
                note.strat.as_ref().is_none_or(Strat::is_possible),
                "the strat \"{}\" has a damaged time",
                note.title
            );
        }
        let mut renamed = std::collections::HashMap::new();
        for file in &bundle.files {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&file.data)
                .context("decode embedded image")?;
            let ext = image_extension(Path::new(&file.path)).unwrap_or_else(|| "png".into());
            let name = store_media(media_dir, &bytes, &ext)
                .with_context(|| format!("store {}", file.path))?;
            renamed.insert(file.path.clone(), name);
        }
        let mut changed = 0;
        for mut note in bundle.notes {
            for media in &mut note.media {
                if let Media::Image { path, .. } = media {
                    *path = match renamed.get(path) {
                        Some(local) => local.clone(),
                        // Not in the bundle. Its path could name a file of
                        // this computer, which the next export would embed.
                        None => format!("{MISSING}{}", file_name(path)),
                    };
                }
            }
            let existing = self.notes.iter_mut().find(|n| n.id == note.id);
            // Versions that don't know strats leave them out.
            if let Some(existing) = &existing
                && note.strat.is_none()
            {
                note.strat.clone_from(&existing.strat);
            }
            match existing {
                Some(existing) if *existing == note => {}
                Some(existing) if note.updated > existing.updated => {
                    *existing = note;
                    changed += 1;
                }
                Some(_) => {
                    note.title = format!("{} (imported)", note.title);
                    // Importing the same bundle again adds no second copy.
                    let is_here = self.notes.iter().any(|here| {
                        note.id = here.id;
                        *here == note
                    });
                    if is_here {
                        continue;
                    }
                    note.id = self.next_id();
                    self.notes.push(note);
                    changed += 1;
                }
                None => {
                    self.notes.push(note);
                    changed += 1;
                }
            }
        }
        Ok(changed)
    }
}

/// The last part of a path of any system.
fn file_name(path: &str) -> &str {
    match path.rsplit(['/', '\\', ':']).next() {
        Some("." | "..") | None => "",
        Some(name) => name,
    }
}

/// In front of the name of an image that an imported note came without.
const MISSING: &str = "missing:";

/// The name of an image that a note was imported without. No file here is it,
/// even one of the same name.
pub fn missing_image(path: &str) -> Option<&str> {
    path.strip_prefix(MISSING)
}

const BUNDLE_FORMAT: &str = "veyveytool-notes";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bundle {
    #[serde(default)]
    pub labels: veyveytool_labels::Book,
    pub format: String,
    pub version: u32,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub files: Vec<EmbeddedFile>,
    /// Images of the notes that are gone, too large or no image, which the
    /// one who exports should know.
    #[serde(skip)]
    pub left_out: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EmbeddedFile {
    pub path: String,
    /// Base64 of the file bytes.
    pub data: String,
}

impl Bundle {
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }
    pub fn from_json(text: &str) -> Result<Self> {
        let bundle: Self = serde_json::from_str(text).context("read notes bundle")?;
        if bundle.format != BUNDLE_FORMAT {
            bail!("not a veyveytool notes bundle");
        }
        ensure!(
            bundle.version <= 2,
            "bundle version {} is newer than this build",
            bundle.version
        );
        bundle.labels.validate()?;
        Ok(bundle)
    }
}

/// An image path relative to the media folder, or absolute.
pub fn resolve(media_dir: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        media_dir.join(p)
    }
}

/// Like [`resolve`], looking through several media folders (the current one
/// first, then older locations) and returning the first that has the file;
/// the first folder's path when none does.
pub fn resolve_in(media_dirs: &[&Path], path: &str) -> PathBuf {
    let candidates: Vec<PathBuf> = media_dirs.iter().map(|d| resolve(d, path)).collect();
    candidates
        .iter()
        .find(|p| p.exists())
        .or(candidates.first())
        .cloned()
        .unwrap_or_else(|| PathBuf::from(path))
}

/// Image types notes accept, by file extension.
pub const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp"];

/// Largest image a note takes (and embeds in a bundle).
pub const MAX_IMAGE: usize = 8 * 1024 * 1024;

/// The lowercase image extension of `path`, if it is one notes accept.
pub fn image_extension(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    IMAGE_EXTENSIONS.contains(&ext.as_str()).then_some(ext)
}

/// FNV-1a: a hash that stays the same across builds, for media file names.
pub fn content_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, b| {
        (hash ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Store image `bytes` in `media_dir` under a name from their content
/// (`img-<hash>.<ext>`), so the same picture is kept once and names never
/// collide. Writes through a temporary file. Returns the name to record in
/// the note (relative to the media folder).
pub fn store_media(media_dir: &Path, bytes: &[u8], ext: &str) -> Result<String> {
    ensure!(!bytes.is_empty(), "the image is empty");
    ensure!(
        bytes.len() <= MAX_IMAGE,
        "the image is larger than {} MB",
        MAX_IMAGE / (1024 * 1024)
    );
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    ensure!(
        IMAGE_EXTENSIONS.contains(&ext.as_str()),
        "{ext:?} is not an image type notes take"
    );
    std::fs::create_dir_all(media_dir)
        .with_context(|| format!("create {}", media_dir.display()))?;
    let hash = content_hash(bytes);
    let mut n = 0;
    loop {
        let name = if n == 0 {
            format!("img-{hash:016x}.{ext}")
        } else {
            format!("img-{hash:016x}-{n}.{ext}")
        };
        let target = media_dir.join(&name);
        match std::fs::read(&target) {
            // Already stored (the same picture added again).
            Ok(existing) if existing == bytes => return Ok(name),
            // A different file with the same hash: try the next name.
            Ok(_) => n += 1,
            Err(_) => {
                let temp = media_dir.join(format!(".{name}.partial"));
                std::fs::write(&temp, bytes)
                    .with_context(|| format!("write {}", temp.display()))?;
                std::fs::rename(&temp, &target)
                    .with_context(|| format!("write {}", target.display()))?;
                return Ok(name);
            }
        }
    }
}

/// The contents of an image file that notes take.
fn read_image(source: &Path) -> Result<Vec<u8>> {
    ensure!(
        image_extension(source).is_some(),
        "{} is not an image notes take ({})",
        source.display(),
        IMAGE_EXTENSIONS.join(", ")
    );
    let read = || format!("read {}", source.display());
    let size = std::fs::metadata(source).with_context(read)?.len();
    ensure!(
        size <= MAX_IMAGE as u64,
        "{} is larger than {} MB",
        source.display(),
        MAX_IMAGE / (1024 * 1024)
    );
    std::fs::read(source).with_context(read)
}

/// Copy the image file at `source` into `media_dir` (see [`store_media`]).
pub fn import_image(media_dir: &Path, source: &Path) -> Result<String> {
    let bytes = read_image(source)?;
    let ext = image_extension(source).context("not an image")?;
    store_media(media_dir, &bytes, &ext)
}

/// A new note id: the current second in the high bits and 20 random bits
/// below, so notes created at the same time in two processes (the app and
/// `veyveytool notes import`) practically never share an id. Fits in an
/// SQLite integer.
pub fn random_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    (now() << 20) | (hasher.finish() & 0xF_FFFF)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    #[test]
    fn media_is_stored_by_content_and_found_in_old_folders() {
        let new = tempfile::tempdir().unwrap();
        let old = tempfile::tempdir().unwrap();
        let a = super::store_media(new.path(), b"png-bytes", "PNG").unwrap();
        assert!(a.starts_with("img-") && a.ends_with(".png"), "{a}");
        assert_eq!(
            super::store_media(new.path(), b"png-bytes", "png").unwrap(),
            a,
            "same picture once"
        );
        assert_ne!(super::store_media(new.path(), b"other", "png").unwrap(), a);
        assert!(super::store_media(new.path(), b"x", "exe").is_err());
        assert!(super::store_media(new.path(), b"", "png").is_err());
        // An image file copied in keeps working after the original moves.
        let source = old.path().join("shot.JPG");
        std::fs::write(&source, b"jpeg").unwrap();
        let copied = super::import_image(new.path(), &source).unwrap();
        std::fs::remove_file(&source).unwrap();
        assert!(new.path().join(&copied).exists());
        assert!(super::import_image(new.path(), &old.path().join("notes.txt")).is_err());
        // Older notes point into the old folder; the new folder wins.
        std::fs::write(old.path().join("legacy.png"), b"old").unwrap();
        let dirs = [new.path(), old.path()];
        assert_eq!(
            super::resolve_in(&dirs, "legacy.png"),
            old.path().join("legacy.png")
        );
        assert_eq!(super::resolve_in(&dirs, &a), new.path().join(&a));
        assert_eq!(
            super::resolve_in(&dirs, "missing.png"),
            new.path().join("missing.png")
        );
        assert!(std::fs::read_dir(new.path()).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".partial")
        }));
    }

    use super::*;

    #[test]
    fn encounter_notes_do_not_leak_between_shared_models() {
        let mut book = NoteBook::default();
        let first = Target::Encounter {
            chr: 2130,
            key: "margit".into(),
        };
        let second = Target::Encounter {
            chr: 2130,
            key: "morgott".into(),
        };
        let first_id = book.create("er", "Margit", vec![first]);
        let second_id = book.create("er", "Morgott", vec![second]);
        let legacy_id = book.create("er", "Model note", vec![Target::Boss { chr: 2130 }]);
        let ids: Vec<_> = book
            .for_encounter("er", 2130, "margit")
            .iter()
            .map(|note| note.id)
            .collect();
        assert!(ids.contains(&first_id));
        assert!(ids.contains(&legacy_id));
        assert!(!ids.contains(&second_id));
    }

    #[test]
    fn parses_references() {
        let refs = references(
            "Roll [[attack:3000]] late, then [[video:1@1:23]]; see [[act:224000:1]] and [[boss:c2240]] [[nope]]",
        );
        assert_eq!(refs.len(), 4);
        assert_eq!(
            refs[0].kind,
            ReferenceKind::Attack {
                chr: None,
                animation: 3000
            }
        );
        assert_eq!(
            refs[1].kind,
            ReferenceKind::Video {
                index: 1,
                at: Some(83)
            }
        );
        assert_eq!(
            refs[0].target(Some(2240)),
            Some(Target::Attack {
                chr: 2240,
                animation: 3000
            })
        );
        assert_eq!(refs[3].kind, ReferenceKind::Boss { chr: 2240 });
        assert_eq!(
            &"Roll [[attack:3000]]"[refs[0].span.clone()],
            "[[attack:3000]]"
        );
    }

    #[test]
    fn notes_find_targets_through_references() {
        let mut book = NoteBook::default();
        let id = book.create("dsr", "Capra", vec![Target::Boss { chr: 2240 }]);
        book.edit(id, |n| {
            n.body = "Jump slam [[attack:3004]] is delayed".into()
        });
        let attack = Target::Attack {
            chr: 2240,
            animation: 3004,
        };
        assert_eq!(book.about("dsr", &attack).count(), 1);
        assert!(book.notes[0].about_boss(2240) && !book.notes[0].about_boss(2250));
        assert_eq!(book.about("ds3", &attack).count(), 0);
    }

    #[test]
    fn bundles_merge_labels_and_keep_local_conflicts() {
        use veyveytool_labels::{Book, Kind, Scope};
        let scope = Scope {
            game: "dsr".into(),
            script: "410000:410000_battle.lua".into(),
            function: None,
            locals: Default::default(),
            functions: Default::default(),
        };
        let key = scope.key(Kind::Memory, "#0");
        let other_key = scope.key(Kind::Timer, "1");
        let mut local = Book::default();
        local.set(key.clone(), "Opener").unwrap();
        let mut shared = Book::default();
        shared.set(key.clone(), "Opening move").unwrap();
        shared.set(other_key.clone(), "Combo cooldown").unwrap();
        let source = NoteBook::default();
        let dir = tempfile::tempdir().unwrap();
        let mut bundle = source.export(&[], &[dir.path()]).unwrap();
        bundle.labels = shared;
        let bundle = Bundle::from_json(&bundle.to_json().unwrap()).unwrap();
        let mut target = NoteBook::default();
        let (notes, report) = target
            .import_with_labels(bundle, dir.path(), &mut local)
            .unwrap();
        assert_eq!(notes, 0);
        assert_eq!(report.added, 1);
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(report.conflicts[0].key, key);
        assert_eq!(local.name(&key), Some("Opener"));
        assert_eq!(local.name(&other_key), Some("Combo cooldown"));
        let old = r#"{"format":"veyveytool-notes","version":1,"notes":[],"files":[]}"#;
        assert!(Bundle::from_json(old).unwrap().labels.entries.is_empty());
    }

    #[test]
    fn bundles_round_trip_with_images() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("roll.png"), b"\x89PNG fake").unwrap();
        let mut book = NoteBook::default();
        let id = book.create("dsr", "Capra", vec![Target::Boss { chr: 2240 }]);
        book.edit(id, |n| {
            n.media.push(Media::Image {
                path: "roll.png".into(),
                caption: "dodge left".into(),
            });
            n.media.push(Media::Video {
                source: "https://youtu.be/x".into(),
                start: 83,
                caption: String::new(),
            });
        });
        let json = book.export(&[], &[src.path()]).unwrap().to_json().unwrap();
        let mut other = NoteBook::default();
        assert_eq!(
            other
                .import(Bundle::from_json(&json).unwrap(), dst.path())
                .unwrap(),
            1
        );
        // Stored under a content name, which the imported note records.
        let Media::Image { path, .. } = &other.notes[0].media[0] else {
            panic!("image first");
        };
        assert!(path.starts_with("img-") && path.ends_with(".png"), "{path}");
        assert_eq!(
            std::fs::read(dst.path().join(path)).unwrap(),
            b"\x89PNG fake"
        );
        assert_eq!(
            other.notes[0].media[1].video_url(None).unwrap(),
            "https://youtu.be/x?t=83"
        );
        // Importing the same bundle again changes nothing.
        assert_eq!(
            other
                .import(Bundle::from_json(&json).unwrap(), dst.path())
                .unwrap(),
            0
        );
    }

    /// Versions that don't know strats drop them when they pass a note on.
    #[test]
    fn a_strat_survives_an_import_that_lost_it() {
        let media = tempfile::tempdir().unwrap();
        let mut ours = NoteBook::default();
        let id = ours.create("er", "Roll left", Vec::new());
        let strat = super::Strat {
            boss: "1".into(),
            ..super::Strat::default()
        };
        ours.edit(id, |note| note.strat = Some(strat.clone()));
        let mut theirs = ours.export(&[], &[]).unwrap();
        theirs.notes[0].strat = None;
        assert_eq!(ours.import(theirs.clone(), media.path()).unwrap(), 0);
        theirs.notes[0].body = "Then R1".into();
        theirs.notes[0].updated += 1;
        assert_eq!(ours.import(theirs, media.path()).unwrap(), 1);
        assert_eq!(ours.notes.len(), 1);
        assert_eq!(ours.notes[0].body, "Then R1");
        assert_eq!(ours.notes[0].strat, Some(strat));
    }

    #[test]
    fn a_file_is_not_a_web_address() {
        let video = |source: &str| Media::Video {
            source: source.into(),
            start: 5,
            caption: String::new(),
        };
        assert!(video("https://youtu.be/x").is_online());
        assert!(video("http://example.com/x").is_online());
        for file in ["http-runs/a.mp4", "/home/me/a.mp4", "--script=x.lua"] {
            assert!(!video(file).is_online());
            assert_eq!(video(file).video_url(None).unwrap(), file);
        }
    }

    #[test]
    fn an_export_names_the_images_it_leaves_out() {
        let media = tempfile::tempdir().unwrap();
        std::fs::write(media.path().join("here.png"), "an image").unwrap();
        let large = std::fs::File::create(media.path().join("large.png")).unwrap();
        large.set_len(super::MAX_IMAGE as u64 + 1).unwrap();
        let mut book = NoteBook::default();
        let id = book.create("dsr", "Capra", Vec::new());
        book.edit(id, |note| {
            note.media = ["here.png", "gone.png", "large.png", "gone.png"]
                .map(|path| Media::Image {
                    path: path.into(),
                    caption: String::new(),
                })
                .into();
        });
        let bundle = book.export(&[], &[media.path()]).unwrap();
        assert_eq!(bundle.files.len(), 1);
        assert_eq!(bundle.left_out, ["gone.png", "large.png"]);
        assert!(!bundle.to_json().unwrap().contains("left_out"));
    }

    #[test]
    fn a_note_changed_here_gets_one_copy_of_the_older_one() {
        let media = tempfile::tempdir().unwrap();
        let mut theirs = NoteBook::default();
        let id = theirs.create("dsr", "Capra", Vec::new());
        let bundle = theirs.export(&[], &[]).unwrap();
        let mut book = theirs.clone();
        book.edit(id, |note| note.body = "Mine".into());
        for (imported, notes) in [(1, 2), (0, 2)] {
            assert_eq!(book.import(bundle.clone(), media.path()).unwrap(), imported);
            assert_eq!(book.notes.len(), notes);
        }
    }

    #[test]
    fn timestamps_beyond_any_video_are_none() {
        assert_eq!(super::parse_timestamp("1:02:03"), Some(3723));
        assert_eq!(super::parse_timestamp("99999999:59"), None);
        assert_eq!(super::parse_timestamp("4294967295:0"), None);
    }

    #[test]
    fn a_note_the_database_cannot_hold_imports_nothing() {
        let media = tempfile::tempdir().unwrap();
        let mut theirs = super::NoteBook::default();
        let first = theirs.create("dark-souls-1", "good", Vec::new());
        let mut bundle = theirs.export(&[first], &[]).unwrap();
        bundle.files.push(super::EmbeddedFile {
            path: "a.png".into(),
            data: "AAAA".into(),
        });
        for damage in [
            |note: &mut super::Note| note.id = u64::MAX,
            |note: &mut super::Note| note.updated = 1 << 63,
            // The text of a bundle can have numbers that are too large.
            |note: &mut super::Note| {
                note.strat = Some(super::Strat {
                    opening: Some((0., f32::INFINITY)),
                    ..super::Strat::default()
                });
            },
        ] {
            let mut bundle = bundle.clone();
            let mut note = bundle.notes[0].clone();
            damage(&mut note);
            bundle.notes.push(note);
            let mut ours = super::NoteBook::default();
            assert!(ours.import(bundle, media.path()).is_err());
            assert!(ours.notes.is_empty());
            assert_eq!(std::fs::read_dir(media.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn an_imported_note_cannot_embed_files_of_this_computer() {
        let private = tempfile::tempdir().unwrap();
        let media = tempfile::tempdir().unwrap();
        let secret = private.path().join("secret.png");
        std::fs::write(&secret, "private").unwrap();
        std::fs::write(media.path().join("secret.png"), "private too").unwrap();
        let mut book = NoteBook::default();
        for path in [
            secret.to_str().unwrap(),
            "../../secret.png",
            "C:\\Users\\secret.png",
            "C:secret.png",
            "..",
        ] {
            let mut theirs = NoteBook::default();
            let id = theirs.create("dsr", "Capra", Vec::new());
            theirs.edit(id, |note| {
                note.media.push(Media::Image {
                    path: path.into(),
                    caption: String::new(),
                });
            });
            let mut bundle = theirs.export(&[], &[]).unwrap();
            bundle.files.clear();
            book.import(bundle, media.path()).unwrap();
        }
        for note in &book.notes {
            let Media::Image { path, .. } = &note.media[0] else {
                panic!("an image");
            };
            let name = super::missing_image(path);
            assert!([Some("secret.png"), Some("")].contains(&name), "{path}");
        }
        let shared = book.export(&[], &[media.path()]).unwrap();
        assert!(shared.files.is_empty());
    }
}
