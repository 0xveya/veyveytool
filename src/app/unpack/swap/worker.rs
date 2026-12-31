//! A single writer per open game. Scanning runs independently, so edits and
//! searches don't wait for the last archive.
use super::{ContainerKey, LaunchGame};
use anyhow::{Context, Result, ensure};
use image::RgbaImage;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant, SystemTime},
};
use veyveytool_core::textures::{
    self, Batch, Change, GameFiles, Library, Modded, OfMods, Replacement, Store, Target,
};

pub(super) enum Job {
    Drop(Vec<PathBuf>, Option<ContainerKey>),
    Choose(Option<Vec<Target>>),
    Search(String, usize),
    EditOriginal(ContainerKey),
    /// The picture of a mod, for one on top of it.
    EditModded(Modded),
    /// Look at the mods again.
    Mods,
    Edit(Replacement),
    Change(Change),
    Undo,
    Export(PathBuf),
    Cancel,
}

pub(super) enum Event {
    Library(Library),
    Mods(OfMods),
    Image(String, RgbaImage),
    Progress(usize, usize),
    Choices {
        picture: PathBuf,
        groups: Vec<Vec<Target>>,
        offset: usize,
        more: bool,
        /// They have the picture's name, otherwise they're from a search.
        named: bool,
    },
    Done {
        message: String,
        undo: bool,
        /// A choice stays open.
        open: bool,
        /// How many pictures were put in.
        placed: usize,
        /// The last change was taken back.
        undone: bool,
    },
    Open(PathBuf),
    Error(String),
}

struct Watch {
    targets: Vec<Target>,
    modified: SystemTime,
    /// Written for the player's editor, so a later save always counts.
    edit: bool,
}

struct Worker {
    game: LaunchGame,
    files: Arc<GameFiles>,
    store: Store,
    events: Sender<Event>,
    library: Library,
    undo: Option<Vec<Replacement>>,
    index: Vec<Target>,
    /// How much of the index can be matched already.
    settled: usize,
    /// Replacements placed before the whole game was searched.
    early: Vec<String>,
    pending: VecDeque<PathBuf>,
    choosing: bool,
    searching: Option<(String, usize)>,
    previews: HashSet<String>,
    watching: HashMap<PathBuf, Watch>,
    scan: Option<Receiver<Result<Batch>>>,
    look: Option<Receiver<Result<OfMods>>>,
    mods: Vec<PathBuf>,
    /// Pictures of mods that are still to be read, and whether from the mod.
    unseen: VecDeque<(Target, bool)>,
    cancel: Arc<AtomicBool>,
    complete: bool,
}

pub(super) fn run(
    game: LaunchGame,
    requests: Receiver<Job>,
    events: Sender<Event>,
    closed: Arc<AtomicBool>,
) {
    if let Err(e) = start(game, requests, events.clone(), closed) {
        let _ = events.send(Event::Error(format!("{e:#}")));
    }
}

fn start(
    game: LaunchGame,
    requests: Receiver<Job>,
    events: Sender<Event>,
    closed: Arc<AtomicBool>,
) -> Result<()> {
    let store = textures::store(game)?;
    let library = store.load()?;
    events.send(Event::Library(library.clone()))?;
    let first = if library.items.is_empty() {
        Some(requests.recv()?)
    } else {
        None
    };
    let mut worker = Worker {
        game,
        files: Arc::new(textures::files(game)?),
        store,
        events,
        library,
        undo: None,
        index: Vec::new(),
        settled: 0,
        early: Vec::new(),
        pending: VecDeque::new(),
        choosing: false,
        searching: None,
        previews: HashSet::new(),
        watching: HashMap::new(),
        scan: None,
        look: None,
        mods: Vec::new(),
        unseen: VecDeque::new(),
        cancel: Arc::default(),
        complete: false,
    };
    worker.refresh();
    if let Some(job) = first {
        worker.handle(job);
    }
    let mut last = Instant::now();
    while !closed.load(Ordering::Relaxed) {
        let wait = if !worker.unseen.is_empty() {
            0
        } else if worker.scan.is_some() || worker.look.is_some() {
            25
        } else {
            400
        };
        match requests.recv_timeout(Duration::from_millis(wait)) {
            Ok(job) => worker.handle(job),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => (),
        }
        if let Err(e) = worker.batches() {
            worker.error(e);
        }
        if let Err(e) = worker.looked() {
            worker.error(e);
        }
        if last.elapsed() >= Duration::from_millis(750) {
            if let Err(e) = worker.watch() {
                worker.error(e);
            }
            last = Instant::now();
        }
    }
    worker.cancel.store(true, Ordering::Relaxed);
    Ok(())
}

impl Worker {
    fn send(&self, event: Event) {
        let _ = self.events.send(event);
    }
    fn done(&self, message: String, placed: usize, undone: bool) {
        let open = self.choosing || self.searching.is_some();
        self.send(Event::Done {
            message,
            undo: self.undo.is_some(),
            open,
            placed,
            undone,
        });
    }

    fn error(&self, e: anyhow::Error) {
        self.send(Event::Error(format!("{e:#}")));
    }

    fn handle(&mut self, job: Job) {
        if let Err(e) = self.action(job) {
            self.error(e);
        }
    }

    fn action(&mut self, job: Job) -> Result<()> {
        match job {
            Job::Drop(paths, Some(key)) => {
                ensure!(paths.len() == 1, "Choose one picture for this texture");
                let target = self.target(key)?;
                self.change(vec![Change::Put(paths[0].clone(), vec![target])])?;
            }
            Job::Drop(paths, None) => {
                for path in &paths {
                    self.previews.remove(&super::picture_key(path));
                }
                self.pending.retain(|p| !paths.contains(p));
                self.pending.extend(paths);
                self.choosing = false;
                if self.scan.is_none() && !self.complete {
                    let cache = textures::cache(self.game)?;
                    let (tx, rx) = mpsc::channel();
                    self.cancel = Arc::default();
                    let cancel = self.cancel.clone();
                    let files = self.files.clone();
                    self.scan = Some(rx);
                    self.send(Event::Progress(0, 0));
                    std::thread::spawn(move || {
                        if let Err(e) = textures::scan(&files, &cache, &cancel, |batch| {
                            tx.send(Ok(batch)).is_ok()
                        }) {
                            let _ = tx.send(Err(e));
                        }
                    });
                }
                self.resolve()?;
            }
            Job::Choose(targets) => {
                self.choosing = false;
                self.searching = None;
                let path = self.pending.pop_front().context("No picture selected")?;
                let placed = if let Some(targets) = targets {
                    self.place(vec![(path, targets)])
                } else {
                    self.done(String::new(), 0, false);
                    Ok(())
                };
                self.resolve()?;
                placed?;
            }
            Job::Search(query, offset) => {
                if !self.pending.is_empty() {
                    self.choosing = true;
                    self.search(&query, offset)?;
                    self.searching = Some((query, offset));
                }
            }
            Job::EditOriginal(key) => {
                let target = self.target(key)?;
                let pixels = textures::original(&self.files, &[], &target, u32::MAX)?;
                self.editor(vec![target], pixels)?;
            }
            Job::EditModded(texture) => {
                let target = texture.after.first().context("Texture missing")?;
                self.before([target].into_iter(), &self.mods.clone());
                let pixels = textures::original(&self.files, &self.mods, target, u32::MAX)?;
                self.editor(texture.after, pixels)?;
            }
            Job::Mods => {
                let (tx, rx) = mpsc::channel();
                let (game, files) = (self.game, self.files.clone());
                self.look = Some(rx);
                std::thread::spawn(move || {
                    let found = textures::of_mods(game, &files, &AtomicBool::new(false));
                    let _ = tx.send(found);
                });
            }
            Job::Edit(item) => self.editor(item.targets.clone(), self.saved(&item)?)?,
            Job::Change(change) => {
                self.change(vec![change])?;
                self.reopen()?;
            }
            Job::Undo => {
                let items = self.undo.take().context("Nothing to undo")?;
                self.change(vec![Change::Restore(items)])?;
                self.reopen()?;
            }
            Job::Export(parent) => {
                let dest = parent.join("My textures");
                self.store.export(&dest)?;
                self.done(format!("Exported to {}", dest.display()), 0, false);
            }
            Job::Cancel => {
                self.cancel.store(true, Ordering::Relaxed);
                self.pending.clear();
                self.searching = None;
                self.choosing = false;
                self.scan = None;
                self.index.clear();
                self.settled = 0;
                self.early.clear();
                self.complete = false;
                self.send(Event::Progress(0, 0));
                self.done(String::new(), 0, false);
            }
        }
        Ok(())
    }

    fn target(&self, key: ContainerKey) -> Result<Target> {
        let file = key.file_key.trim_start_matches('/').to_ascii_lowercase();
        textures::inspect(&self.files, &file)?
            .into_iter()
            .find(|t| t.chain == key.chain)
            .context("Texture isn't in this game")
    }

    fn batches(&mut self) -> Result<()> {
        let Some(rx) = &self.scan else { return Ok(()) };
        let mut progress = None;
        let mut resolve = false;
        let mut complete = false;
        loop {
            match rx.try_recv() {
                Ok(Ok(batch)) => {
                    self.index.extend(batch.targets);
                    progress = Some((batch.done, batch.total));
                    if batch.settled {
                        self.settled = self.index.len();
                        resolve = true;
                    }
                }
                Ok(Err(e)) => {
                    self.scan = None;
                    return Err(e);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.complete = true;
                    complete = true;
                    resolve = true;
                    progress = Some((0, 0));
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        // Copies are still looked for once every picture has its place.
        if let Some((done, total)) = progress {
            let total = if self.pending.is_empty() { 0 } else { total };
            self.send(Event::Progress(done, total));
        }
        if complete {
            self.settled = self.index.len();
            self.extend()?;
        }
        if resolve {
            self.resolve()?;
        }
        if resolve && let Some((query, offset)) = self.searching.clone() {
            self.search(&query, offset)?;
        }
        Ok(())
    }

    /// Shows what the mods replace, and one more of their pictures.
    fn looked(&mut self) -> Result<()> {
        if let Some(found) = self.look.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.look = None;
            let found = found?;
            self.mods.clone_from(&found.roots);
            self.unseen = (found.textures.iter())
                .flat_map(|texture| {
                    let before = texture.before.iter().map(|t| (t.clone(), false));
                    before.chain(texture.after.first().map(|t| (t.clone(), true)))
                })
                .collect();
            self.send(Event::Mods(found));
        }
        if let Some((target, is_modded)) = self.unseen.pop_front() {
            let mods = if is_modded {
                self.mods.clone()
            } else {
                Vec::new()
            };
            self.before([&target].into_iter(), &mods);
        }
        Ok(())
    }

    /// Copies found after the replacement was made get it as well.
    fn extend(&mut self) -> Result<()> {
        for id in std::mem::take(&mut self.early) {
            let Some(item) = self.library.items.iter().find(|r| r.id == id) else {
                continue;
            };
            let known = &item.targets;
            let found = textures::copies(&self.index, known);
            let more: Vec<_> = found.into_iter().filter(|t| !known.contains(t)).collect();
            if !more.is_empty() {
                let targets = known.iter().cloned().chain(more).collect();
                let change = Change::Put(item.source.clone(), targets);
                let undo = self.undo.take();
                let result = self.write(vec![change], 0);
                self.undo = undo;
                result?;
            }
        }
        Ok(())
    }

    /// Pack dropped pictures at once, since they often share an archive. If one
    /// of them is bad, the others still get in.
    fn place(&mut self, pictures: Vec<(PathBuf, Vec<Target>)>) -> Result<()> {
        if pictures.is_empty() {
            return Ok(());
        }
        let put =
            |(path, targets): &(PathBuf, Vec<Target>)| Change::Put(path.clone(), targets.clone());
        let mut result = self.change(pictures.iter().map(put).collect());
        if result.is_err() && pictures.len() > 1 {
            result = Ok(());
            for picture in &pictures {
                if let Err(e) = self.change(vec![put(picture)]) {
                    result = Err(e);
                }
            }
        }
        if !self.complete {
            let placed = |r: &&Replacement| pictures.iter().any(|(p, _)| *p == r.source);
            let ids = self.library.items.iter().filter(placed);
            self.early.extend(ids.map(|r| r.id.clone()));
        }
        result
    }

    fn resolve(&mut self) -> Result<()> {
        if self.choosing {
            return Ok(());
        }
        let mut found = Vec::new();
        let mut open = None;
        while let Some(path) = self.pending.front() {
            let mut groups = textures::groups(&self.index[..self.settled], path, None);
            if groups.len() == 1 {
                found.extend(self.pending.pop_front().zip(groups.pop()));
                self.searching = None;
            } else {
                open = Some(groups);
                break;
            }
        }
        let placed = self.place(found);
        match open {
            Some(groups) if !groups.is_empty() => {
                self.choosing = true;
                self.searching = None;
                self.choices(groups, 0, false, true)?;
            }
            Some(_) if self.complete => {
                self.choosing = true;
                self.searching = None;
                self.search("", 0)?;
            }
            Some(_) if !self.index.is_empty() && self.searching.is_none() => {
                self.search("", 0)?;
                self.searching = Some((String::new(), 0));
            }
            _ => (),
        }
        placed
    }

    /// Show the open choice again after something else was done.
    fn reopen(&mut self) -> Result<()> {
        self.choosing = false;
        self.searching = None;
        self.resolve()
    }

    fn search(&mut self, query: &str, offset: usize) -> Result<()> {
        let results = textures::search(&self.index, query);
        let more = results.len() > offset + super::PAGE;
        let page = results.into_iter().skip(offset).take(super::PAGE).collect();
        self.choices(page, offset, more, false)
    }

    fn choices(
        &mut self,
        groups: Vec<Vec<Target>>,
        offset: usize,
        more: bool,
        named: bool,
    ) -> Result<()> {
        let picture = self.pending.front().context("No picture selected")?.clone();
        let key = super::picture_key(&picture);
        let extension = picture.extension().and_then(|e| e.to_str());
        let bytes = fs::read(&picture);
        self.send(Event::Choices {
            picture: picture.clone(),
            groups: groups.clone(),
            offset,
            more,
            named,
        });
        if let (Ok(bytes), Some(extension)) = (bytes, extension)
            && self.previews.insert(key.clone())
            && let Ok(pixels) = textures::picture(&bytes, extension)
        {
            self.send(Event::Image(key, bgra(small(pixels))));
        }
        self.before(groups.iter().filter_map(|g| g.first()), &[]);
        Ok(())
    }

    /// Small pictures of the originals or of `mods`, kept beside the index.
    fn before<'a>(&mut self, targets: impl Iterator<Item = &'a Target>, mods: &[PathBuf]) {
        let cached = |t: &Target| {
            let dir = textures::cache(self.game).ok()?;
            Some(dir.join(format!("{}-{SIDE}.png", t.content)))
        };
        let mut missing = Vec::new();
        for target in targets {
            if !self.previews.insert(target.content.clone()) {
                continue;
            }
            let picture = cached(target).and_then(|p| fs::read(p).ok());
            match picture.and_then(|bytes| textures::picture(&bytes, "png").ok()) {
                Some(pixels) => self.send(Event::Image(target.content.clone(), bgra(pixels))),
                None => missing.push(target),
            }
        }
        textures::originals(&self.files, mods, &missing, SIDE, |target, pixels| {
            let Ok(pixels) = pixels.map(small) else {
                return;
            };
            if let (Some(path), Ok(bytes)) = (cached(target), textures::png(&pixels)) {
                let _ = path.parent().map(fs::create_dir_all);
                let _ = fs::write(path, bytes);
            }
            self.send(Event::Image(target.content.clone(), bgra(pixels)));
        });
    }

    fn saved(&self, item: &Replacement) -> Result<RgbaImage> {
        let path = self.store.saved(item)?;
        textures::picture(
            &fs::read(&path)?,
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or_default(),
        )
    }

    fn refresh(&mut self) {
        self.send(Event::Library(self.library.clone()));
        let items = self.library.items.clone();
        self.before(items.iter().filter_map(|r| r.targets.first()), &[]);
        for item in &items {
            if self.previews.insert(item.picture.clone())
                && let Ok(pixels) = self.saved(item)
            {
                self.send(Event::Image(item.picture.clone(), bgra(small(pixels))));
            }
            if item.enabled
                && let Ok(time) = modified(&item.source)
            {
                self.watching
                    .entry(item.source.clone())
                    .and_modify(|watch| watch.targets.clone_from(&item.targets))
                    .or_insert_with(|| Watch {
                        targets: item.targets.clone(),
                        modified: time,
                        edit: false,
                    });
            }
        }
    }

    fn change(&mut self, changes: Vec<Change>) -> Result<()> {
        let puts = changes.iter().filter(|c| matches!(c, Change::Put(..)));
        let placed = puts.count();
        self.write(changes, placed)
    }

    /// `placed` pictures are shown as the result.
    fn write(&mut self, changes: Vec<Change>, placed: usize) -> Result<()> {
        let restoring = matches!(changes[..], [Change::Restore(_)]);
        let updated = textures::apply(self.game, &self.files, changes)?;
        self.undo = (!restoring).then(|| std::mem::take(&mut self.library.items));
        self.library = updated;
        self.watching.retain(|path, watch| {
            watch.edit
                || (self.library.items.iter())
                    .any(|r| r.enabled && r.source == *path && r.targets == watch.targets)
        });
        self.done(String::new(), placed, restoring);
        self.refresh();
        Ok(())
    }

    fn editor(&mut self, targets: Vec<Target>, pixels: RgbaImage) -> Result<()> {
        let target = targets.first().context("Texture missing")?;
        let dir = self.store.0.join("edit");
        ensure!(
            !veyveytool_unpacker::repack::is_inside_game_dir(&dir),
            "Choose a folder outside the game"
        );
        fs::create_dir_all(&dir)?;
        let name: String = target
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(64)
            .collect();
        let mut file = tempfile::Builder::new()
            .prefix(&format!("{name}-"))
            .suffix(".png")
            .tempfile_in(&dir)?;
        std::io::Write::write_all(&mut file, &textures::png(&pixels)?)?;
        let (_, path) = file.keep()?;
        self.watching.insert(
            path.clone(),
            Watch {
                targets,
                modified: modified(&path)?,
                edit: true,
            },
        );
        self.send(Event::Open(path));
        Ok(())
    }

    fn watch(&mut self) -> Result<()> {
        for (path, watch) in &mut self.watching {
            // An editor may still be writing it.
            if let Ok(time) = modified(path)
                && time != watch.modified
                && time.elapsed().is_ok_and(|age| age.as_millis() > 400)
            {
                watch.modified = time;
                let change = Change::Put(path.clone(), watch.targets.clone());
                self.change(vec![change])?;
                break;
            }
        }
        Ok(())
    }
}

/// The longer side of the pictures the panel shows.
const SIDE: u32 = 512;

fn modified(path: &Path) -> std::io::Result<SystemTime> {
    fs::metadata(path)?.modified()
}

fn small(image: RgbaImage) -> RgbaImage {
    let size = image.width().max(image.height()).max(1);
    if size > SIDE {
        image::imageops::thumbnail(
            &image,
            (image.width() * SIDE / size).max(1),
            (image.height() * SIDE / size).max(1),
        )
    } else {
        image
    }
}

fn bgra(mut image: RgbaImage) -> RgbaImage {
    for px in image.pixels_mut() {
        px.0.swap(0, 2);
    }
    image
}
