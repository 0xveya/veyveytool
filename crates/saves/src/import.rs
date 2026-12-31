//! Bringing saves over from other organizers. Their files are only read.
//!
//! Importing the same source again adds what's new: a save that's already
//! there with the same contents is skipped, and one with other contents is
//! added beside it under a free name.
use crate::{
    games::{self, KNOWN, Known},
    prefix,
    prefs::{self, Prefs},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

/// How deep to look for saves, as deep as bawa lists them.
const MAX_DEPTH: usize = 32;

/// Saves of one game in another organizer.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Stays the same however the source is changed, and in another session.
    pub id: String,
    /// Which organizer they're from.
    pub organizer: String,
    /// The game's name, as bawa names it; empty if it isn't known.
    pub game: String,
    pub save_file: Option<PathBuf>,
    /// The save files to choose `save_file` from, if there's a choice.
    pub accounts: Vec<PathBuf>,
    pub folder: PathBuf,
    pub profiles: Vec<Profile>,
    /// The profile selected there, if it's among `profiles`.
    pub selected_profile: Option<String>,
    /// Whether the game was the selected one there.
    pub selected: bool,
    /// The games the saves can be from, if `game` is empty and they tell.
    pub fits: Vec<&'static str>,
    /// Whether `game` is only one of those that the saves could be from.
    pub is_guess: bool,
    /// What couldn't be read, and is missing from `profiles`.
    pub unread: Vec<PathBuf>,
    /// Why it can't be imported like this.
    pub problem: Option<String>,
    /// What its copies would take, once [`measured`](Self::measure).
    pub space: Option<Space>,
    layout: Layout,
    not: Option<Foreign>,
}

/// The space that importing takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Space {
    /// At most, in bytes; none if the copies share the originals' data.
    pub takes: u64,
    /// What the disk has left for them.
    pub free: Option<u64>,
}

impl std::iter::Sum for Space {
    fn sum<I: Iterator<Item = Self>>(spaces: I) -> Self {
        spaces.fold(Self::default(), |all, space| Self {
            takes: all.takes + space.takes,
            free: all.free.or(space.free),
        })
    }
}

/// Like "takes up to 1.2 GB", and what is left if that's more than there is.
impl std::fmt::Display for Space {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.takes == 0 {
            return out.write_str("takes no extra space");
        }
        write!(out, "takes up to {}", size(self.takes))?;
        match self.free {
            Some(free) if free < self.takes => write!(out, ", {} left", size(free)),
            _ => Ok(()),
        }
    }
}

/// A file size, as people read it.
#[must_use]
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{:.0} KB", bytes as f64 / 1024.),
        1_048_576..1_073_741_824 => format!("{:.1} MB", bytes as f64 / 1_048_576.),
        _ => format!("{:.1} GB", bytes as f64 / 1_073_741_824.),
    }
}

/// How an organizer keeps saves in its folder.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Layout {
    /// Every folder is a profile, and files beside them are none of its saves.
    Profiles,
    /// Like that, but beside the game's save, where other folders may be too.
    BesideSave,
    /// Like the first, but each save has a folder that names it.
    SaveFolders,
    /// Found out by looking.
    #[default]
    Any,
}

/// The saves in a shared folder that are another game's.
#[derive(Clone, Debug, PartialEq)]
struct Foreign {
    file: &'static str,
    bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub files: Vec<Copy>,
}

/// A save to copy to a path relative to the profile.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub from: PathBuf,
    pub to: PathBuf,
    pub bytes: u64,
}

impl Source {
    fn new(organizer: &str, game: &str, folder: PathBuf, layout: Layout) -> Self {
        Self {
            id: format!("{organizer}\n{game}\n{}", folder.display()),
            organizer: organizer.to_owned(),
            game: game.to_owned(),
            save_file: None,
            accounts: Vec::new(),
            folder,
            profiles: Vec::new(),
            selected_profile: None,
            selected: false,
            fits: Vec::new(),
            is_guess: false,
            unread: Vec::new(),
            problem: None,
            space: None,
            layout,
            not: None,
        }
    }

    pub fn saves(&self) -> usize {
        self.profiles.iter().map(|p| p.files.len()).sum()
    }

    pub fn bytes(&self) -> u64 {
        let files = self.profiles.iter().flat_map(|p| &p.files);
        files.map(|file| file.bytes).sum()
    }

    /// Finds out how much space importing it into the library takes.
    pub fn measure(&mut self, library: &Path) {
        let mut files = self.profiles.iter().flat_map(|profile| &profile.files);
        // An empty one says nothing.
        let first = files.find(|file| file.bytes > 0);
        self.space = Some(match first {
            Some(file) if !veyveytool_clone::is_free(&file.from, library) => Space {
                takes: self.bytes(),
                free: veyveytool_clone::free_space(library),
            },
            _ => Space::default(),
        });
    }

    /// Whether it can be imported without asking anything.
    pub fn is_ready(&self) -> bool {
        self.problem.is_none() && !self.game.is_empty() && !self.profiles.is_empty()
    }

    /// Say which game the saves are from.
    pub fn set_game(&mut self, game: &str) {
        game.clone_into(&mut self.game);
        self.fits.clear();
        self.settle();
    }

    /// The same saves once for each game they could be from, if only that has
    /// to be asked.
    #[must_use]
    pub fn guesses(&self) -> Vec<Self> {
        if self.problem.is_some() || !self.game.is_empty() || self.profiles.is_empty() {
            return Vec::new();
        }
        let guess = |game: &&str| {
            let mut guess = self.clone();
            guess.set_game(game);
            guess.id = format!("{}\n{game}\n{}", self.organizer, self.folder.display());
            guess.is_guess = true;
            guess
        };
        self.fits.iter().map(guess).collect()
    }

    /// Look at the folder again: saves come and go while it's shown.
    pub fn read(&mut self) {
        self.problem = None;
        self.unread.clear();
        self.profiles.clear();
        if let Err(error) = fs::read_dir(&self.folder) {
            self.problem = Some(match error.kind() {
                io::ErrorKind::NotFound => "Folder not found".into(),
                io::ErrorKind::NotADirectory => "Not a folder".into(),
                _ => format!("Couldn't be read: {error}"),
            });
            return;
        }
        if self.layout == Layout::Any {
            self.read_any();
        } else {
            for (name, path) in subfolders(&self.folder) {
                self.read_profile(name, &path);
            }
        }
        if self.layout == Layout::BesideSave
            && let Some(live) = &self.save_file
        {
            let bytes = live.metadata().map_or(0, |live| live.len());
            self.profiles.retain(|profile| {
                !games::is_account(Path::new(&profile.name))
                    && (profile.files.iter()).any(|copy| {
                        copy.bytes == bytes || copy.from.file_name() == live.file_name()
                    })
            });
        }
        let selected = self.selected_profile.take().map(|name| clean(&name));
        self.selected_profile =
            selected.filter(|name| self.profiles.iter().any(|profile| profile.name == *name));
    }

    fn read_profile(&mut self, name: String, path: &Path) {
        let mut files = Vec::new();
        let named_by_folder = matches!(self.layout, Layout::SaveFolders | Layout::Any);
        let mut found = Found {
            named_by_folder,
            files: &mut files,
            unread: &mut self.unread,
        };
        found.collect(path, &PathBuf::new(), 1);
        if let Some(not) = &self.not {
            files.retain(|file| {
                let name = file.from.file_name().unwrap_or_default();
                !name.eq_ignore_ascii_case(not.file) && Some(file.bytes) != not.bytes
            });
        }
        if !files.is_empty() {
            self.profiles.push(Profile {
                name: clean(&name),
                files,
            });
        }
    }

    /// Each folder in it is a profile, or if it holds saves itself, it's one.
    /// Also reads the folder of omgftw's Dark Souls Save Manager, which lists
    /// its saves in a file.
    fn read_any(&mut self) {
        let folder = self.folder.clone();
        let own_name = (folder.file_name())
            .map_or_else(|| "main".into(), |name| name.to_string_lossy().into_owned());
        if let Some((save_file, saves)) = save_manager(&folder, &own_name, &mut self.unread) {
            self.organizer = "Dark Souls Save Manager".into();
            self.save_file = save_file;
            self.profiles.push(saves);
            return;
        }
        let folders = subfolders(&folder);
        // Each save has a folder of its own, so this is what groups them.
        let one_save_each =
            !folders.is_empty() && folders.iter().all(|(_, path)| only_save(path).is_some());
        let has_folders = folders.iter().any(|(_, path)| holds_files(path, 1));
        let has_saves = (fs::read_dir(&folder).into_iter().flatten().flatten())
            .map(|item| item.path())
            .filter(|path| is_visible(path) && path.is_file())
            .any(|path| !has_folders || !is_beside_profiles(&path));
        if one_save_each || has_saves {
            self.read_profile(own_name, &folder);
        } else {
            for (name, path) in folders {
                self.read_profile(name, &path);
            }
        }
    }

    /// Fill in what the organizer didn't say from what's on this computer.
    fn settle(&mut self) {
        if self.game.is_empty() && self.fits.len() > 1 {
            // Of two games that look the same, it's the installed one.
            let installed = |name: &str| {
                let known = KNOWN.iter().find(|known| known.name == name);
                known.is_some_and(|known| !known.save_files().is_empty())
            };
            let found: Vec<_> = (self.fits.iter().copied())
                .filter(|name| installed(name))
                .collect();
            if let [game] = found[..] {
                self.game = game.to_owned();
            }
        }
        if self.game.is_empty() && self.fits.len() == 1 {
            self.game = self.fits[0].to_owned();
        }
        if !self.game.is_empty() {
            self.fits.clear();
        }
        self.accounts.clear();
        if self.save_file.as_ref().is_some_and(|file| file.is_file()) {
            return;
        }
        let Some(known) = games::identify(&self.game, self.save_file.as_deref()) else {
            return;
        };
        let mut found: Vec<_> = known
            .save_files()
            .into_iter()
            .filter(|file| {
                let mut copies = self.profiles.iter().flat_map(|profile| &profile.files);
                !copies.any(|copy| copy.from == *file)
            })
            .map(|file| (modified(&file), file))
            .collect();
        // The account that was played last is most likely the one in use.
        found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
        if let Some((_, file)) = found.first() {
            self.save_file = Some(file.clone());
        }
        if found.len() > 1 {
            self.accounts = found.into_iter().map(|(_, file)| file).collect();
        }
    }

    /// The saves are in `folder` now, or in a folder in it that's called like
    /// the one they were in.
    pub fn relocate(&mut self, folder: &Path) -> Result<()> {
        let name = self.folder.file_name().unwrap_or_default();
        for folder in [folder.join(name), folder.to_owned()] {
            let mut moved = self.clone();
            moved.folder = folder;
            moved.read();
            if moved.problem.is_none() && (moved.profiles.is_empty() || holds_saves(&moved.folder))
            {
                // A profile was chosen, not the folder it's in.
                moved.layout = Layout::Any;
                moved.selected_profile.clone_from(&self.selected_profile);
                moved.read();
            }
            if moved.saves() > 0 {
                moved.settle();
                *self = moved;
                return Ok(());
            }
        }
        bail!("no saves in {}", folder.display())
    }

    /// Follow a move that `from` made to `to`, if this source was moved along.
    pub fn move_along(&mut self, from: &Path, to: &Path) -> bool {
        let (mut from, mut to) = (from, to);
        while let (Some(a), Some(b)) = (from.file_name(), to.file_name())
            && a == b
            && let (Some(a), Some(b)) = (from.parent(), to.parent())
        {
            (from, to) = (a, b);
        }
        let Ok(rest) = self.folder.strip_prefix(from) else {
            return false;
        };
        let mut moved = self.clone();
        moved.folder = to.join(rest);
        moved.read();
        let found = moved.saves() > 0;
        if found {
            moved.settle();
            *self = moved;
        }
        found
    }
}

/// Every organizer's saves on this computer.
#[allow(
    clippy::disallowed_methods,
    reason = "other programs keep theirs there"
)]
pub fn detect() -> Vec<Source> {
    let mut found = Vec::new();
    let native = |path: &str| {
        let path = PathBuf::from(path);
        existing(&path).unwrap_or(path)
    };
    for (organizer, node) in SOULSSPEEDRUNS {
        if let Some(prefs) = prefs::java(node) {
            found.extend(soulsspeedruns(organizer, &prefs, &native));
        }
    }
    if let (true, Some(local)) = (cfg!(windows), dirs::data_local_dir()) {
        found.extend(sekiro_organizers(&local, &native));
    }
    if !cfg!(windows) {
        for prefix in prefix::all() {
            let path = |path: &str| prefix.path(path);
            let registry = prefix.registry().unwrap_or_default();
            for (organizer, node) in SOULSSPEEDRUNS {
                if let Some(prefs) = prefs::java_wine(&registry, node) {
                    found.extend(soulsspeedruns(organizer, &prefs, &path));
                }
            }
            for local in prefix.local_folders() {
                found.extend(sekiro_organizers(&local, &path));
            }
        }
    }
    found.extend(beside_saves());
    settled(found)
}

/// The organizers with these settings. The second is what the first was called
/// until 2024; it moves the settings over.
const SOULSSPEEDRUNS: [(&str, &str); 2] = [
    (
        "SoulsSpeedruns Save Organizer",
        "com/soulsspeedruns/organizer/prefs",
    ),
    (
        "SpeedSouls Save Organizer",
        "com/speedsouls/organizer/prefs",
    ),
];

/// Each game's folder once, with what's missing filled in.
fn settled(found: Vec<Source>) -> Vec<Source> {
    let real = |folder: &Path| folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    let mut sources: Vec<Source> = Vec::new();
    for source in found {
        let same = |other: &Source| {
            other.game == source.game && real(&other.folder) == real(&source.folder)
        };
        if !sources.iter().any(same) {
            sources.push(source);
        }
    }
    // Both versions of Dark Souls II save in one folder, where their profiles
    // are too if nobody chose another one.
    for index in 0..sources.len() {
        let of = |source: &Source| {
            let known = games::identify(&source.game, None)?;
            let live = source.save_file.as_ref()?.metadata().ok();
            Some((known, live.map(|file| file.len())))
        };
        let source = &sources[index];
        let other = (sources.iter().enumerate())
            .find(|(at, other)| *at != index && real(&other.folder) == real(&source.folder))
            .and_then(|(_, other)| of(other));
        if let (Some((known, bytes)), Some((other, others))) = (of(source), other)
            && known.file != other.file
        {
            sources[index].not = Some(Foreign {
                file: other.file,
                bytes: others.filter(|_| others != bytes),
            });
            sources[index].read();
        }
    }
    for source in &mut sources {
        source.settle();
    }
    sources.retain(|source| {
        source.saves() > 0
            // One that's gone matters if the game is here, or was the last one
            // that was used.
            || source.problem.is_some()
                && (source.selected
                    || source.save_file.as_ref().is_some_and(|file| file.is_file()))
    });
    sources
}

fn soulsspeedruns(organizer: &str, prefs: &Prefs, path: &dyn Fn(&str) -> PathBuf) -> Vec<Source> {
    // Its id for the game, its title for it and bawa's name.
    let mut games: Vec<(String, String, String)> = [
        ("DS1", "Dark Souls", "Dark Souls"),
        ("DSR", "Dark Souls Remastered", "Dark Souls Remastered"),
        ("DS2", "Dark Souls II", "Dark Souls II"),
        ("DS2SOTFS", "Dark Souls II: SotFS", "Dark Souls II: SotFS"),
        ("DS3", "Dark Souls III", "Dark Souls III"),
        ("SSDT", "Sekiro", "Sekiro"),
        ("ER", "Elden Ring", "Elden Ring"),
    ]
    .map(|(id, title, name)| (id.into(), title.into(), name.into()))
    .into();
    games.extend(prefs.iter().filter_map(|(key, name)| {
        let id = key.strip_prefix("CustomGame_")?.strip_suffix("_GameName")?;
        Some((format!("CustomGame_{id}"), id.to_owned(), name.clone()))
    }));

    let selected = prefs.get("selectedGame").map(String::as_str);
    let mut found = Vec::new();
    for (id, title, name) in games {
        let value = |field: &str| {
            let key = if id.starts_with("CustomGame_") {
                format!("{id}_{field}")
            } else {
                format!("{id}{field}")
            };
            prefs.get(&key).filter(|value| !value.is_empty())
        };
        let Some(folder) = value("Path") else {
            continue;
        };
        let mut source = Source::new(organizer, &name, path(folder), Layout::Profiles);
        source.save_file = value("Savefile").map(|file| path(file));
        // Older versions store the title.
        source.selected = selected == Some(&id) || selected == Some(&title);
        source.selected_profile = (prefs.get("selectedProfile"))
            .filter(|_| source.selected)
            .cloned();
        source.read();
        found.push(source);
    }
    found
}

/// Asiern's Sekiro Save Organizer, a Windows app with a folder per save, by
/// its settings below `local`.
fn sekiro_organizers(local: &Path, path: &dyn Fn(&str) -> PathBuf) -> Vec<Source> {
    let list = |folder: &Path| subfolders(folder).into_iter().map(|(_, path)| path);
    let is_sekiro = |path: &Path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().contains("Sekiro"))
    };
    // `<company>/<program>_Url_<hash>/<version>/user.config`, where a program
    // without a company uses its own name.
    let mut settings: Vec<_> = list(local)
        .flat_map(|company| {
            let any = is_sekiro(&company);
            list(&company)
                .filter(|program| any || is_sekiro(program))
                .collect::<Vec<_>>()
        })
        .flat_map(|install| list(&install).collect::<Vec<_>>())
        .map(|version| version.join("user.config"))
        .filter(|file| file.is_file())
        .map(|file| (modified(&file), file))
        .collect();
    // Each version of the app leaves its settings behind.
    settings.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    settings
        .into_iter()
        .filter_map(|(_, file)| {
            let prefs = prefs::dotnet_xml(&fs::read_to_string(file).ok()?);
            sekiro(&prefs, path)
        })
        .collect()
}

fn sekiro(prefs: &Prefs, path: &dyn Fn(&str) -> PathBuf) -> Option<Source> {
    let value = |name: &str| prefs.get(name).filter(|value| !value.is_empty());
    let folder = path(value("profilepath")?);
    let mut source = Source::new(
        "Sekiro Save Organizer",
        "Sekiro",
        folder,
        Layout::SaveFolders,
    );
    source.save_file = value("savefilepath").map(|file| path(file));
    source.read();
    Some(source)
}

/// Profiles beside a game's own save, where the organizers put them, even if
/// the organizer's settings are gone.
fn beside_saves() -> Vec<Source> {
    let mut found = Vec::new();
    for known in KNOWN {
        for file in known.save_files() {
            let Some(folder) = file.parent() else {
                continue;
            };
            let mut source = Source::new(
                "Beside the game's save",
                known.name,
                folder.to_owned(),
                Layout::BesideSave,
            );
            source.save_file = Some(file.clone());
            source.read();
            found.push(source);
        }
    }
    found
}

/// The saves in a folder that was chosen, which may be of several games.
/// `detected` is what organizers' settings say about it.
pub fn folder(path: &Path, detected: &[Source]) -> Result<Vec<Source>> {
    fs::read_dir(path).with_context(|| format!("couldn't read {}", path.display()))?;
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let chosen = real(path);
    let known: Vec<_> = (detected.iter())
        .filter(|source| source.saves() > 0 && real(&source.folder).starts_with(&chosen))
        .cloned()
        .collect();
    if !known.is_empty() {
        return Ok(known);
    }
    // What a folder of folders holds is one game's profiles, or one folder for
    // each game.
    let folders = subfolders(path);
    let mut each = Vec::new();
    for (_, folder) in &folders {
        let source = any(folder);
        if source.saves() > 0 {
            each.push(source);
        }
    }
    let differ = |a: &Source, b: &Source| (&a.game, &a.fits) != (&b.game, &b.fits);
    if (each.iter()).all(|source| !source.game.is_empty() || !source.fits.is_empty())
        && each.iter().any(|source| differ(source, &each[0]))
    {
        return Ok(each);
    }
    let mut source = any(path);
    if source.saves() == 0 {
        bail!("no saves in {}", path.display());
    }
    // One profile of an organizer.
    if let Some(inside) = (detected.iter())
        .find(|other| other.layout == Layout::Profiles && chosen.starts_with(real(&other.folder)))
    {
        source.save_file.clone_from(&inside.save_file);
        source.set_game(&inside.game);
    }
    Ok(vec![source])
}

fn any(folder: &Path) -> Source {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    let mut source = Source::new(&name, "", folder.to_owned(), Layout::Any);
    source.read();
    source.fits = fits(&source);
    source.settle();
    source
}

/// The games the saves can be from.
fn fits(source: &Source) -> Vec<&'static str> {
    let names = |known: Vec<&'static Known>| known.into_iter().map(|known| known.name);
    // Where the saves were loaded to says best which game they're from.
    if let Some(file) = &source.save_file {
        let fits: Vec<_> = names(games::matching(file)).collect();
        if !fits.is_empty() {
            return fits;
        }
    }
    let files: Vec<_> = (source.profiles.iter())
        .flat_map(|profile| &profile.files)
        .collect();
    let mut called: Vec<Vec<&str>> = (files.iter())
        .map(|file| names(games::matching(&file.from)).collect())
        .filter(|names: &Vec<_>| !names.is_empty())
        .collect();
    called.dedup();
    if let Some(first) = called.first() {
        let mut fits = first.clone();
        fits.retain(|name| called.iter().all(|names| names.contains(name)));
        return fits;
    }
    // Renamed, but the folders they're in may be called like a game.
    let folders = source.folder.ancestors().take(3);
    let mut named = folders.filter_map(|folder| {
        let name = folder.file_name()?.to_string_lossy();
        games::identify(&name, None)
    });
    if let Some(known) = named.next() {
        // People call either version of the first one Dark Souls.
        let same = KNOWN.iter().filter(|other| other.file == known.file);
        return same.map(|known| known.name).collect();
    }
    // Every save of a game is as big as the next.
    let Some(bytes) = files.first().map(|file| file.bytes) else {
        return Vec::new();
    };
    if files.iter().any(|file| file.bytes != bytes) {
        return Vec::new();
    }
    (KNOWN.iter())
        .filter(|known| {
            let mut live = known.save_files().into_iter();
            live.any(|file| file.metadata().is_ok_and(|file| file.len() == bytes))
        })
        .map(|known| known.name)
        .collect()
}

/// Whether a file at the top of a folder of profiles is nothing to import: the
/// game's own save, or something that's no save at all.
fn is_beside_profiles(path: &Path) -> bool {
    let is_live = games::is_live(path);
    let other = [
        "ini", "vdf", "xml", "jar", "exe", "txt", "json", "lnk", "log", "md",
    ];
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    is_live || other.contains(&&*extension.to_lowercase())
}

/// Whether saves are right in this folder.
fn holds_saves(folder: &Path) -> bool {
    (fs::read_dir(folder).into_iter().flatten().flatten())
        .map(|item| item.path())
        .any(|path| is_visible(&path) && path.is_file() && !is_beside_profiles(&path))
}

fn holds_files(folder: &Path, depth: usize) -> bool {
    (fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|item| is_visible(&item.path()))
        .any(|item| match item.file_type() {
            Ok(kind) if kind.is_dir() => depth < MAX_DEPTH && holds_files(&item.path(), depth + 1),
            Ok(_) => item.path().is_file(),
            Err(_) => false,
        })
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

fn save_manager(
    folder: &Path,
    name: &str,
    unread: &mut Vec<PathBuf>,
) -> Option<(Option<PathBuf>, Profile)> {
    let text = fs::read_to_string(folder.join("settings.json")).ok()?;
    let settings: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut profile = Profile {
        name: name.to_owned(),
        files: Vec::new(),
    };
    for save in settings["saves"].as_array()? {
        let Some(from) = save["path"].as_str().map(|path| match folder.join(path) {
            // It's a Windows app, but its folder may have come here.
            as_is if cfg!(windows) || as_is.exists() => as_is,
            _ => folder.join(path.replace('\\', "/")),
        }) else {
            continue;
        };
        let Some(file) = from.metadata().ok().filter(fs::Metadata::is_file) else {
            unread.push(from);
            continue;
        };
        let mut save_name = clean(save["name"].as_str().unwrap_or("save"));
        if let Some(extension) = from.extension().and_then(|e| e.to_str())
            && Path::new(&save_name).extension() != from.extension()
        {
            save_name = format!("{save_name}.{extension}");
        }
        let to = match save["category"].as_str().filter(|c| !c.trim().is_empty()) {
            Some(category) => Path::new(&clean(category)).join(save_name),
            None => save_name.into(),
        };
        profile.files.push(Copy {
            from,
            to,
            bytes: file.len(),
        });
    }
    let save_file = settings["settings"]["saveFileLocation"]
        .as_str()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    Some((save_file, profile))
}

struct Found<'a> {
    /// `before boss/S0000.sl2` is one save named by its folder.
    named_by_folder: bool,
    files: &'a mut Vec<Copy>,
    unread: &'a mut Vec<PathBuf>,
}

impl Found<'_> {
    fn collect(&mut self, folder: &Path, to: &Path, depth: usize) {
        let Ok(items) = fs::read_dir(folder) else {
            self.unread.push(folder.to_owned());
            return;
        };
        for item in items.flatten() {
            let path = item.path();
            if !is_visible(&path) {
                continue;
            }
            // A linked folder may lead back here, so links only count for files.
            let (Ok(kind), Ok(meta)) = (item.file_type(), path.metadata()) else {
                self.unread.push(path);
                continue;
            };
            if kind.is_symlink() && meta.is_dir() {
                self.unread.push(path);
                continue;
            }
            let name = clean(&item.file_name().to_string_lossy());
            if meta.is_file() {
                self.files.push(Copy {
                    from: path,
                    to: to.join(name),
                    bytes: meta.len(),
                });
            } else if meta.is_dir() && depth == MAX_DEPTH {
                self.unread.push(path);
            } else if let (true, Some((save, bytes))) = (self.named_by_folder, only_save(&path)) {
                let name = name.strip_suffix(".sl2").unwrap_or(&name);
                self.files.push(Copy {
                    to: to.join(format!("{name}.sl2")),
                    from: save,
                    bytes,
                });
            } else if meta.is_dir() {
                self.collect(&path, &to.join(name), depth + 1);
            }
        }
    }
}

/// The save in a folder that holds one of Sekiro's under its own name and
/// nothing else, as only its organizer leaves them.
fn only_save(folder: &Path) -> Option<(PathBuf, u64)> {
    let mut items = fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|item| is_visible(&item.path()));
    let path = items.next()?.path();
    let name = path.file_name()?;
    let is_save = name.eq_ignore_ascii_case("S0000.sl2");
    let meta = path.metadata().ok()?;
    (is_save && meta.is_file() && items.next().is_none()).then_some((path, meta.len()))
}

fn is_visible(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        !name.as_encoded_bytes().starts_with(b".")
            && !["desktop.ini", "Thumbs.db"]
                .iter()
                .any(|system| name.eq_ignore_ascii_case(system))
    })
}

fn subfolders(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|item| item.path())
        .filter(|path| is_visible(path) && path.is_dir())
        .filter_map(|path| Some((path.file_name()?.to_string_lossy().into_owned(), path)))
        .collect();
    found.sort_by_cached_key(|(name, _)| name.to_lowercase());
    found
}

/// A name bawa accepts, as close to `name` as possible.
pub(crate) fn clean(name: &str) -> String {
    let mut name: String = name
        .chars()
        .map(|c| {
            let bad = c == '/' || c.is_control() || (cfg!(windows) && r#"\:*?"<>|"#.contains(c));
            if bad { '-' } else { c }
        })
        .collect();
    if cfg!(windows) {
        name.truncate(name.trim_end_matches(['.', ' ']).len());
    }
    let name = name.trim_start_matches('.').to_owned();
    if bawa_core::validate_name(&name).is_ok() {
        name
    } else {
        format!("save {name}").trim_end().to_owned()
    }
}

/// `path`, or where it is now if it was stored before the home folder was
/// renamed or the game moved to another Steam library.
fn existing(path: &Path) -> Option<PathBuf> {
    if path.exists() {
        return Some(path.to_owned());
    }
    let text = path.to_str()?;
    let in_home = text
        .strip_prefix("/home/")
        .and_then(|rest| rest.split_once('/'))
        .and_then(|(_, rest)| Some(dirs::home_dir()?.join(rest)));
    let in_library = text
        .split_once("/steamapps/compatdata/")
        .into_iter()
        .flat_map(|(_, rest)| {
            games::steam_libraries()
                .into_iter()
                .map(move |library| library.join("steamapps/compatdata").join(rest))
        });
    in_home.into_iter().chain(in_library).find(|p| p.exists())
}

/// Copies `file` below `folder`, which must exist, unless it's there already;
/// returns whether it was copied.
pub(crate) fn copy(file: &Copy, folder: &Path) -> Result<bool> {
    let mut parent = folder.to_owned();
    let mut steps: Vec<_> = file.to.components().collect();
    let name = steps.pop().context("a save needs a name")?;
    // Nothing may lead out of the profile: no `..`, and no linked folder.
    if !(steps.iter().chain([&name])).all(|step| matches!(step, Component::Normal(_))) {
        bail!("{} is not a path in a profile", file.to.display());
    }
    if !folder.is_dir() {
        bail!("{} is gone; import again", folder.display());
    }
    for step in steps {
        parent.push(step);
        match parent.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => bail!("{} is in the way", parent.display()),
            Err(_) => fs::create_dir(&parent)
                .with_context(|| format!("couldn't create {}", parent.display()))?,
        }
    }
    let target = parent.join(name);
    let name = name.as_os_str().to_string_lossy();
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) => (stem, format!(".{extension}")),
        None => (&*name, String::new()),
    };
    let mut path = target.clone();
    for number in 2.. {
        match path.symlink_metadata() {
            Err(_) => break,
            Ok(_) if same_contents(&file.from, &path).unwrap_or(false) => return Ok(false),
            Ok(_) => path = parent.join(format!("{stem} ({number}){extension}")),
        }
    }
    copy_new(&file.from, &path).with_context(|| {
        format!(
            "couldn't copy {} to {}",
            file.from.display(),
            path.display()
        )
    })?;
    Ok(true)
}

/// What a copy is called until it's whole.
const STAGED: (&str, &str) = (".veyveytool-", ".tmp");

/// Removes what an import that was cut off left where `profile` goes.
pub(crate) fn remove_cut_off(profile: &Profile, folder: &Path) {
    // One that runs elsewhere right now keeps its own.
    let is_old = |path: &Path| {
        let changed = path.metadata().and_then(|meta| meta.modified());
        let age = changed.ok().and_then(|time| time.elapsed().ok());
        age.is_some_and(|age| age.as_secs() > 3600)
    };
    let folders: BTreeSet<_> = (profile.files.iter())
        .filter_map(|file| file.to.parent())
        .collect();
    let items = (folders.iter()).filter_map(|inner| fs::read_dir(folder.join(inner)).ok());
    for item in items.flatten().flatten() {
        let name = item.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(STAGED.0) && name.ends_with(STAGED.1) && is_old(&item.path()) {
            let _ = fs::remove_file(item.path());
        }
    }
}

/// Whether an error from [`copy`] would also happen to every other save.
pub(crate) fn is_final(error: &anyhow::Error) -> bool {
    is_full(error) || is_caused_by(error, &[io::ErrorKind::ReadOnlyFilesystem])
}

/// Whether an error from [`copy`] is about space.
pub(crate) fn is_full(error: &anyhow::Error) -> bool {
    use io::ErrorKind as Kind;
    is_caused_by(error, &[Kind::StorageFull, Kind::QuotaExceeded])
}

fn is_caused_by(error: &anyhow::Error, kinds: &[io::ErrorKind]) -> bool {
    (error.chain())
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|error| kinds.contains(&error.kind()))
}

/// Copies to a file that doesn't exist, which only appears once it's whole.
fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let folder = to.parent().ok_or(io::ErrorKind::NotFound)?;
    // Hidden, so a copy that was cut short is never taken for a save.
    let staged = folder.join(format!(
        "{}{:016x}{}",
        STAGED.0,
        fastrand::u64(..),
        STAGED.1
    ));
    let result = (|| {
        // Never a link: the other organizer or its game may write to the file.
        veyveytool_clone::copy(from, &staged)?;
        // Permissions aren't copied: a read-only save couldn't be replaced.
        let copy = File::options().write(true).open(&staged)?;
        if let Ok(time) = from.metadata().and_then(|meta| meta.modified()) {
            let _ = copy.set_modified(time);
        }
        copy.sync_all()?;
        drop(copy);
        fs::hard_link(&staged, to).or_else(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => Err(error),
            // No links on this filesystem. A rename could replace a file that
            // was just made; this can't.
            _ => veyveytool_clone::copy(&staged, to).map(|_| ()),
        })
    })();
    let _ = fs::remove_file(&staged);
    result
}

fn same_contents(a: &Path, b: &Path) -> io::Result<bool> {
    let (a, b) = (File::open(a)?, File::open(b)?);
    if a.metadata()?.len() != b.metadata()?.len() || !b.metadata()?.is_file() {
        return Ok(false);
    }
    let (mut a, mut b) = (a, b);
    let (mut left, mut right) = (vec![0; 1 << 17], vec![0; 1 << 17]);
    loop {
        let read = a.read(&mut left)?;
        if read == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..read])?;
        if left[..read] != right[..read] {
            return Ok(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, files: &[&str]) {
        for file in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, file).unwrap();
        }
    }

    fn targets(source: &Source) -> Vec<String> {
        let mut found: Vec<String> = source
            .profiles
            .iter()
            .flat_map(|p| {
                p.files.iter().map(|f| {
                    Path::new(&p.name)
                        .join(&f.to)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
            })
            .collect();
        found.sort();
        found
    }

    #[test]
    fn soulsspeedruns_games_are_found_with_their_profiles() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                "dsr/any%/asylum/start.sl2",
                "dsr/any%/bells",
                "dsr/all bosses/a.sl2",
                "dsr/DRAKS0005.sl2",
                "dsr/.hidden/x",
                "custom/main/one.dat",
            ],
        );
        fs::create_dir_all(dir.path().join("dsr/empty")).unwrap();
        let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        let prefs = Prefs::from([
            ("DSRPath".into(), at("dsr")),
            ("DSRSavefile".into(), at("dsr/DRAKS0005.sl2")),
            ("ERPath".into(), at("gone")),
            ("CustomGame_3_GameName".into(), "Lies of P".into()),
            ("CustomGame_3_Path".into(), at("custom")),
            ("CustomGame_3_Savefile".into(), at("live.dat")),
            ("selectedGame".into(), "DSR".into()),
            ("selectedProfile".into(), "any%".into()),
        ]);
        let found = settled(soulsspeedruns("SSO", &prefs, &|path| path.into()));
        assert_eq!(found.len(), 2);
        // The game's own save beside the profiles isn't one of the saves.
        assert_eq!(
            targets(&found[0]),
            ["all bosses/a.sl2", "any%/asylum/start.sl2", "any%/bells"]
        );
        assert_eq!(found[0].game, "Dark Souls Remastered");
        assert_eq!(found[0].selected_profile.as_deref(), Some("any%"));
        assert_eq!(found[1].game, "Lies of P");
        assert_eq!(found[1].save_file, Some(dir.path().join("live.dat")));
        assert!(found[0].selected && !found[1].selected);
    }

    #[test]
    fn a_folder_per_save_becomes_a_named_save() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                "profiles/any%/ogre/S0000.sl2",
                "profiles/any%/genichiro/S0000.sl2",
                "one/before boss/S0000.sl2",
            ],
        );
        let many = folder(&dir.path().join("profiles"), &[]).unwrap().remove(0);
        assert_eq!(targets(&many), ["any%/genichiro.sl2", "any%/ogre.sl2"]);
        assert_eq!(many.game, "Sekiro");
        let one = folder(&dir.path().join("one"), &[]).unwrap().remove(0);
        assert_eq!(targets(&one), ["one/before boss.sl2"]);
        assert!(folder(&dir.path().join("one/before boss/none"), &[]).is_err());
    }

    #[test]
    fn the_save_managers_list_names_its_saves() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &["saves/1.sl2", "saves/2.sl2", "saves/dir.sl2/x"],
        );
        let list = serde_json::json!({
            "saves": [
                { "path": "saves/1.sl2", "name": "O/S", "category": "Bosses" },
                { "path": "saves/2.sl2", "name": "start.sl2", "category": "" },
                { "path": "saves/gone.sl2", "name": "gone" },
                { "path": "saves/dir.sl2", "name": "a folder" },
            ],
            "settings": { "saveFileLocation": "/games/DRAKS0005.sl2" },
        });
        fs::write(dir.path().join("settings.json"), list.to_string()).unwrap();
        let found = folder(dir.path(), &[]).unwrap().remove(0);
        let names: Vec<_> = found.profiles[0].files.iter().map(|f| &f.to).collect();
        assert_eq!(names, [Path::new("Bosses/O-S.sl2"), Path::new("start.sl2")]);
        assert_eq!(found.save_file, Some("/games/DRAKS0005.sl2".into()));
    }

    fn prefs(entries: &[(&str, PathBuf)]) -> Prefs {
        (entries.iter())
            .map(|(key, value)| (key.to_string(), value.to_string_lossy().into_owned()))
            .collect()
    }

    #[test]
    fn two_games_in_one_folder_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("DarkSoulsII/0110");
        write(
            &shared,
            &["main/zones/DARKSII0000.sl2", "main/DS2SOFS0000.sl2"],
        );
        for (file, bytes) in [
            ("DARKSII0000.sl2", 100),
            ("main/old", 100),
            ("DS2SOFS0000.sl2", 200),
            ("main/scholar", 200),
            ("main/other", 300),
        ] {
            fs::write(shared.join(file), vec![0; bytes]).unwrap();
        }
        let prefs = prefs(&[
            ("DS2Path", shared.clone()),
            ("DS2Savefile", shared.join("DARKSII0000.sl2")),
            ("DS2SOTFSPath", shared.clone()),
            ("DS2SOTFSSavefile", shared.join("DS2SOFS0000.sl2")),
        ]);
        let mut found = settled(soulsspeedruns("SSO", &prefs, &|path| path.into()));
        // Looking again doesn't mix them.
        found.iter_mut().for_each(Source::read);
        let of = |game: &str| targets(found.iter().find(|s| s.game == game).unwrap());
        // What can't be told apart is in both, as the organizer shows it.
        assert_eq!(
            of("Dark Souls II"),
            ["main/old", "main/other", "main/zones/DARKSII0000.sl2"]
        );
        assert_eq!(
            of("Dark Souls II: SotFS"),
            ["main/DS2SOFS0000.sl2", "main/other", "main/scholar"]
        );
    }

    #[test]
    fn a_folder_that_moved_is_picked_up_where_it_is() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &[
                "new/sso/ds3/Any%/Vordt",
                "new/sso/er/Main/x/Margit",
                "live.sl2",
            ],
        );
        let old = dir.path().join("old/sso");
        let mut prefs = prefs(&[
            ("DS3Path", old.join("ds3")),
            ("DS3Savefile", dir.path().join("live.sl2")),
            ("ERPath", old.join("er")),
            ("ERSavefile", dir.path().join("live.sl2")),
            ("SSDTPath", old.join("sekiro")),
            ("SSDTSavefile", dir.path().join("gone.sl2")),
        ]);
        // As version 1.4 stored it.
        prefs.insert("selectedGame".into(), "Dark Souls III".into());
        prefs.insert("selectedProfile".into(), "Any%".into());
        let found = settled(soulsspeedruns("SSO", &prefs, &|path| path.into()));
        // The one whose game isn't here either is of no use.
        assert_eq!(found.len(), 2);
        assert!(found.iter().all(|source| !source.is_ready()));
        assert_eq!(found[0].problem.as_deref(), Some("Folder not found"));
        // With the game installed it's told where the saves are missing.
        games::INSTALLED.with_borrow_mut(|folders| folders.push(dir.path().join("pfx")));
        for account in ["1", "2"] {
            write(dir.path(), &[&format!("pfx/Sekiro/{account}/S0000.sl2")]);
        }
        let sekiro = settled(soulsspeedruns("SSO", &prefs, &|path| path.into())).remove(1);
        assert_eq!(sekiro.game, "Sekiro");
        assert_eq!(sekiro.accounts.len(), 2);
        assert_eq!(sekiro.save_file.as_ref(), Some(&sekiro.accounts[0]));
        games::INSTALLED.with_borrow_mut(Vec::clear);
        // Any of these is understood.
        for chosen in ["new/sso/ds3", "new/sso", "new/sso/ds3/Any%"] {
            let mut ds3 = found[0].clone();
            ds3.relocate(&dir.path().join(chosen)).unwrap();
            assert_eq!(targets(&ds3), ["Any%/Vordt"], "{chosen}");
            assert!(ds3.is_ready() && ds3.selected);
            assert_eq!(ds3.selected_profile.as_deref(), Some("Any%"));
            assert_eq!(ds3.id, found[0].id);
        }
        let mut er = found[1].clone();
        assert!(!er.move_along(&old.join("ds3"), &dir.path().join("elsewhere/ds3")));
        assert!(er.move_along(&old.join("ds3"), &dir.path().join("new/sso/ds3")));
        assert_eq!(targets(&er), ["Main/x/Margit"]);
    }

    #[test]
    fn a_chosen_folder_is_read_like_the_organizer_reads_it() {
        let dir = tempfile::tempdir().unwrap();
        // The default place: beside the game's own save, here in a backup.
        write(
            dir.path(),
            &[
                "123456789/DRAKS0005.sl2",
                "123456789/desktop.ini",
                "123456789/notes.txt",
                "123456789/Any%/Capra/DRAKS0005.sl2",
                "123456789/All Bosses/start",
                "loose/Any%/DRAKS0005.sl2",
                "loose/Any%/zones/a.sl2",
                "all/DS3/Any%/Vordt",
                "all/Elden Ring/Any%/Margit",
                "mystery/Any%/one",
            ],
        );
        let read = |name: &str| folder(&dir.path().join(name), &[]).unwrap();
        let default = read("123456789");
        assert_eq!(
            targets(&default[0]),
            ["All Bosses/start", "Any%/Capra/DRAKS0005.sl2"]
        );
        // A save that kept its name is one, unless it's the game's.
        let profile = read("loose/Any%");
        assert_eq!(
            targets(&profile[0]),
            ["Any%/DRAKS0005.sl2", "Any%/zones/a.sl2"]
        );
        let games = read("all");
        assert_eq!(
            games.iter().map(|s| &*s.game).collect::<Vec<_>>(),
            ["Dark Souls III", "Elden Ring"]
        );
        assert_eq!(targets(&games[1]), ["Any%/Margit"]);
        // Nothing says what these are, so it has to be asked.
        let unknown = read("mystery");
        assert!(unknown[0].game.is_empty() && !unknown[0].is_ready());
        // Settings that point there do.
        let mut known = Source::new(
            "SSO",
            "Lies of P",
            dir.path().join("mystery"),
            Layout::Profiles,
        );
        known.read();
        for chosen in ["mystery", "mystery/Any%"] {
            let found = folder(&dir.path().join(chosen), &[known.clone()]).unwrap();
            assert_eq!(found[0].game, "Lies of P");
            assert_eq!(targets(&found[0]), ["Any%/one"]);
        }
    }

    #[test]
    fn the_space_it_takes_is_told() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &["from/Any%/a.sl2"]);
        let mut source = folder(&dir.path().join("from"), &[]).unwrap().remove(0);
        source.measure(&dir.path().join("library/not/there"));
        let space = source.space.unwrap();
        assert!([0, source.bytes()].contains(&space.takes));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let copied = Space {
            takes: 3 << 30,
            free: Some(5 << 30),
        };
        assert_eq!(copied.to_string(), "takes up to 3.0 GB");
        let all: Space = [copied, copied].into_iter().sum();
        assert_eq!(all.to_string(), "takes up to 6.0 GB, 5.0 GB left");
        assert_eq!(Space::default().to_string(), "takes no extra space");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1 KB");
        assert_eq!(size(1_048_576), "1.0 MB");
    }

    #[test]
    fn copying_again_adds_only_what_changed() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), &["from/a.sl2"]);
        let file = Copy {
            from: dir.path().join("from/a.sl2"),
            to: "x/a.sl2".into(),
            bytes: 0,
        };
        let to = dir.path().join("to");
        fs::create_dir(&to).unwrap();
        assert!(copy(&file, &to).unwrap());
        assert!(!copy(&file, &to).unwrap());
        fs::write(&file.from, "changed").unwrap();
        assert!(copy(&file, &to).unwrap());
        assert!(!copy(&file, &to).unwrap());
        let mut names: Vec<_> = fs::read_dir(to.join("x"))
            .unwrap()
            .map(|item| item.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["a (2).sl2", "a.sl2"]);
        assert_eq!(
            fs::read_to_string(to.join("x/a.sl2")).unwrap(),
            "from/a.sl2"
        );
    }
}
