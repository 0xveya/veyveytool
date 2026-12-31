//! Background scanning, container browsing, texture preview, take-out, and repack tasks.
use super::tree::{ContainerKey, Tree};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
pub(super) use veyveytool_core::settings::Unpack as Last;
use veyveytool_core::{config, settings::UNPACK};
use veyveytool_unpacker::{
    GameFiles, GameKind, KeySource,
    compare::{Cache, Earlier, State},
    repack::{
        self, Capabilities, ContainerEntry, FileKind, Layout, OpenOptions, OpenReport, PackOptions,
        PackReport, ParamDefSet, ParamFormat, ScriptFormat, TextFormat, TextureFormat,
        TexturePreview,
    },
    unpack::{self, Options},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SourceKind {
    #[default]
    Empty,
    ArchivedGame,
    LooseGame,
    Folder,
    SingleFile,
    Packable,
}

impl SourceKind {
    pub fn has_archives(self) -> bool {
        self == Self::ArchivedGame
    }
}

#[derive(Default)]
pub(super) struct Progress {
    pub cancel: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub bytes: Arc<AtomicU64>,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    pub size: AtomicU64,
    pub writing: std::sync::OnceLock<Instant>,
    pub verb: &'static str,
}

impl Progress {
    pub fn with_verb(verb: &'static str) -> Self {
        Self {
            verb,
            ..Default::default()
        }
    }
}

#[derive(Default)]
pub(super) struct Archive {
    pub name: String,
    pub count: usize,
    pub same: usize,
    pub size: u64,
    pub missing: usize,
    pub different: usize,
}

#[derive(Default)]
pub(super) struct Summary {
    pub source_kind: SourceKind,
    pub source_path: PathBuf,
    pub pack_target: Option<String>,
    pub archives: Vec<Archive>,
    pub missing: Vec<PathBuf>,
    pub different: Vec<PathBuf>,
    pub extra: Vec<PathBuf>,
    pub unknown: Vec<PathBuf>,
    pub errors: Vec<String>,
    pub written: Option<usize>,
    pub tree: Tree,
    pub free: Option<u64>,
    pub updated: bool,
    pub changed: Vec<PathBuf>,
    /// Size of the files to unpack (archive diff).
    pub bytes: u64,
    /// Size of those that are missing.
    pub added: u64,
}

impl Summary {
    /// Some of the game is in the output folder already, so what's missing
    /// there means something.
    pub fn compared(&self) -> bool {
        self.archives.iter().any(|a| a.same + a.different > 0)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Selection {
    pub source: PathBuf,
    pub output: PathBuf,
    pub archives: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    /// Reads only what changed since the last scan.
    Look,
    /// Reads every file.
    Scan,
    Rewrite,
    Update,
}

/// Format choices selected in the UI bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FormatChoices {
    pub textures: TextureFormat,
    pub scripts: ScriptFormat,
    pub text: TextFormat,
    pub params: ParamFormat,
    pub recursive: bool,
}

impl Default for FormatChoices {
    fn default() -> Self {
        Self {
            textures: TextureFormat::Dds,
            scripts: ScriptFormat::Lua,
            text: TextFormat::Json,
            params: ParamFormat::Csv,
            recursive: true,
        }
    }
}

impl FormatChoices {
    pub fn from_last(last: &Last) -> Self {
        Self {
            textures: if last.textures.eq_ignore_ascii_case("png") {
                TextureFormat::Png
            } else {
                TextureFormat::Dds
            },
            scripts: if last.scripts.eq_ignore_ascii_case("raw") {
                ScriptFormat::Raw
            } else {
                ScriptFormat::Lua
            },
            text: if last.text.eq_ignore_ascii_case("raw") {
                TextFormat::Raw
            } else {
                TextFormat::Json
            },
            params: match last.params.to_ascii_lowercase().as_str() {
                "raw" => ParamFormat::Raw,
                "toml" => ParamFormat::Toml,
                _ => ParamFormat::Csv,
            },
            recursive: true,
        }
    }

    pub fn apply_to_last(self, last: &mut Last) {
        last.textures = match self.textures {
            TextureFormat::Dds => "dds",
            TextureFormat::Png => "png",
        }
        .into();
        last.scripts = match self.scripts {
            ScriptFormat::Raw => "raw",
            ScriptFormat::Lua => "lua",
        }
        .into();
        last.text = match self.text {
            TextFormat::Raw => "raw",
            TextFormat::Json => "json",
        }
        .into();
        last.params = match self.params {
            ParamFormat::Raw => "raw",
            ParamFormat::Csv => "csv",
            ParamFormat::Toml => "toml",
        }
        .into();
    }
}

/// Decoded preview + capabilities of the currently selected file or nested container entry.
#[derive(Clone)]
pub(super) struct PreviewData {
    pub key: ContainerKey,
    pub display_name: String,
    pub size: u64,
    pub capabilities: Capabilities,
    pub dcx_name: Option<String>,
    pub texture: Option<PreviewTexture>,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(super) struct PreviewTexture {
    pub width: u32,
    pub height: u32,
    pub orig_width: u32,
    pub orig_height: u32,
    pub mipmaps: u32,
    pub format: &'static str,
    pub bgra: Vec<u8>,
}

/// Result banner shown after a Take-out or Repack run.
#[derive(Clone, Debug)]
pub(super) struct ActionResult {
    pub summary: String,
    pub open_dir: PathBuf,
    pub errors: Vec<String>,
    pub notes: Vec<String>,
    pub is_repack: bool,
    pub blocked_game_dir: bool,
    /// The one folder that was unpacked or packed, and can be packed again.
    pub repackable: Option<PathBuf>,
}

/// One thing to unpack.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum TakeOutTarget {
    File(String),
    Entry(ContainerKey),
}

impl TakeOutTarget {
    /// The file and the containers this is in. Unpacking one of them takes it
    /// along.
    pub(super) fn around(&self) -> Vec<Self> {
        let Self::Entry(key) = self else {
            return Vec::new();
        };
        let outer = (1..key.chain.len()).map(|depth| {
            Self::Entry(ContainerKey {
                file_key: key.file_key.clone(),
                chain: key.chain[..depth].to_vec(),
            })
        });
        std::iter::once(Self::File(key.file_key.clone()))
            .chain(outer)
            .collect()
    }
}

pub(super) fn previous() -> Result<Last> {
    config::load(UNPACK.file)
}

pub(super) fn save_formats(formats: FormatChoices) {
    if let Ok(mut last) = previous() {
        let mut updated = Last {
            game: last.game.clone(),
            output: last.output.clone(),
            archives: last.archives.clone(),
            different: last.different.clone(),
            compared: last.compared,
            textures: last.textures.clone(),
            scripts: last.scripts.clone(),
            text: last.text.clone(),
            params: last.params.clone(),
            hide_details: last.hide_details,
        };
        formats.apply_to_last(&mut updated);
        if updated != last {
            last = updated;
            let _ = config::save(UNPACK.file, &last);
        }
    }
}

pub(super) fn save_details(hide: bool) {
    if let Ok(mut last) = previous() {
        last.hide_details = hide;
        let _ = config::save(UNPACK.file, &last);
    }
}

fn millis(time: SystemTime) -> Option<u64> {
    Some(time.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64)
}

fn written(files: &GameFiles) -> Vec<u64> {
    files
        .archives
        .iter()
        .flat_map(|a| [&a.header_path, &a.data_path])
        .filter_map(|path| millis(path.metadata().ok()?.modified().ok()?))
        .collect()
}

impl Selection {
    pub fn run(&self, mode: Mode, cache: &mut Cache, progress: &Progress) -> Result<Summary> {
        let src = &self.source;
        if !src.exists() {
            bail!("Source not found: {}", src.display());
        }
        if repack::is_packable_path(src) {
            return self.scan_packable(progress);
        }
        if src.is_file() {
            return self.scan_single_file();
        }
        if GameKind::detect(src).is_ok() {
            let files = GameFiles::open(src, &KeySource::default())?;
            if files.is_loose() {
                return self.scan_loose_game(&files, progress);
            }
            return self.scan_archived_game(&files, mode, cache, progress);
        }
        self.scan_plain_folder(progress)
    }

    fn scan_packable(&self, progress: &Progress) -> Result<Summary> {
        let pack_target = if self.source.is_dir() {
            repack::read_manifest(&self.source).ok().map(|m| match m {
                repack::Manifest::Binder { filename, .. }
                | repack::Manifest::Regulation { filename, .. }
                | repack::Manifest::Tpf { filename, .. }
                | repack::Manifest::Dcx { filename, .. } => filename,
            })
        } else {
            let name = file_title(&self.source);
            let stripped = name
                .strip_suffix(".json")
                .or_else(|| name.strip_suffix(".csv"))
                .or_else(|| name.strip_suffix(".toml"))
                .unwrap_or(&name);
            Some(stripped.to_owned())
        };
        let mut summary = if self.source.is_dir() {
            self.scan_dir_tree(&self.source, SourceKind::Packable, progress)?
        } else {
            let mut s = self.scan_single_file()?;
            s.source_kind = SourceKind::Packable;
            s
        };
        summary.pack_target = pack_target;
        self.remember_source(&mut summary);
        Ok(summary)
    }

    fn scan_single_file(&self) -> Result<Summary> {
        let name = file_title(&self.source);
        let bytes = self.source.metadata().map_or(0, |m| m.len());
        let mut tree = Tree::default();
        tree.insert(PathBuf::from(&name), State::Same, bytes);
        tree.sort();
        let mut summary = Summary {
            source_kind: SourceKind::SingleFile,
            source_path: self.source.clone(),
            tree,
            free: veyveytool_clone::free_space(&self.output),
            ..Default::default()
        };
        self.remember_source(&mut summary);
        Ok(summary)
    }

    fn scan_plain_folder(&self, progress: &Progress) -> Result<Summary> {
        let mut summary = self.scan_dir_tree(&self.source, SourceKind::Folder, progress)?;
        self.remember_source(&mut summary);
        Ok(summary)
    }

    fn scan_loose_game(&self, files: &GameFiles, progress: &Progress) -> Result<Summary> {
        let mut summary = self.scan_loose_summary(files, progress)?;
        self.remember_source(&mut summary);
        Ok(summary)
    }

    pub(super) fn scan_loose_summary(
        &self,
        files: &GameFiles,
        progress: &Progress,
    ) -> Result<Summary> {
        let entries = files.loose_entries();
        progress.total.store(entries.len(), Relaxed);
        let mut summary = Summary {
            source_kind: SourceKind::LooseGame,
            source_path: self.source.clone(),
            free: veyveytool_clone::free_space(&self.output),
            ..Default::default()
        };
        for (i, (norm, real)) in entries.into_iter().enumerate() {
            if progress.cancel.load(Relaxed) {
                return Err(veyveytool_unpacker::Cancelled.into());
            }
            let rel = real
                .strip_prefix(&files.dir)
                .map(PathBuf::from)
                .unwrap_or_else(|_| PathBuf::from(norm.trim_start_matches('/')));
            let bytes = real.metadata().map_or(0, |m| m.len());
            summary.tree.insert(rel, State::Same, bytes);
            progress.done.store(i + 1, Relaxed);
        }
        summary.tree.sort();
        Ok(summary)
    }

    fn scan_dir_tree(&self, dir: &Path, kind: SourceKind, progress: &Progress) -> Result<Summary> {
        let mut entries = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(cur) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&cur) else {
                continue;
            };
            for entry in read.flatten() {
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_dir() {
                    stack.push(entry.path());
                } else if ft.is_file() {
                    entries.push(entry.path());
                }
            }
        }
        progress.total.store(entries.len(), Relaxed);
        let mut summary = Summary {
            source_kind: kind,
            source_path: self.source.clone(),
            free: veyveytool_clone::free_space(&self.output),
            ..Default::default()
        };
        for (i, path) in entries.into_iter().enumerate() {
            if progress.cancel.load(Relaxed) {
                return Err(veyveytool_unpacker::Cancelled.into());
            }
            if let Ok(rel) = path.strip_prefix(dir) {
                let bytes = path.metadata().map_or(0, |m| m.len());
                summary.tree.insert(rel.to_path_buf(), State::Same, bytes);
            }
            progress.done.store(i + 1, Relaxed);
        }
        summary.tree.sort();
        Ok(summary)
    }

    fn scan_archived_game(
        &self,
        files: &GameFiles,
        mode: Mode,
        cache: &mut Cache,
        progress: &Progress,
    ) -> Result<Summary> {
        anyhow::ensure!(!files.archives.is_empty(), "No game archives found");
        let mut summary = Summary {
            source_kind: SourceKind::ArchivedGame,
            source_path: self.source.clone(),
            archives: files
                .archives
                .iter()
                .map(|a| Archive {
                    name: a.name.clone(),
                    ..Default::default()
                })
                .collect(),
            errors: files.skipped.clone(),
            ..Default::default()
        };
        let options = Options {
            archives: self.archives.clone(),
            replace: true,
            cancel: Some(progress.cancel.clone()),
            paused: Some(progress.paused.clone()),
            written_bytes: Some(progress.bytes.clone()),
            ..Default::default()
        };
        let tick = |done, total| {
            progress.total.store(total, Relaxed);
            progress.done.fetch_max(done, Relaxed);
        };
        let started = SystemTime::now();
        let last = previous();
        let written_stamps = written(files);
        cache.earlier = last.as_ref().ok().and_then(|last| {
            let known = last.game == self.source
                && last.output == self.output
                && last.archives == written_stamps
                && mode != Mode::Scan;
            (known && last.compared > 0).then(|| Earlier {
                at: UNIX_EPOCH + Duration::from_millis(last.compared),
                different: last.different.clone(),
            })
        });
        let mut diff = cache.scan(files, &self.output, &options, &tick)?;
        let mut compared = started;
        if !matches!(mode, Mode::Look | Mode::Scan) {
            let jobs = if mode == Mode::Rewrite {
                diff.entries.iter().map(|item| item.job.clone()).collect()
            } else {
                diff.changes(true)
            };
            progress
                .size
                .store(jobs.iter().map(|j| j.size).sum(), Relaxed);
            progress.done.store(0, Relaxed);
            progress.total.store(jobs.len(), Relaxed);
            let _ = progress.writing.set(Instant::now());
            let report = unpack::run(files, &jobs, &self.output, &options, &tick)?;
            summary.written = Some(report.written);
            summary.errors.extend(report.failed);
            if report.cancelled {
                return Err(veyveytool_unpacker::Cancelled.into());
            }
            if summary.errors.len() > files.skipped.len() {
                diff = cache.scan(files, &self.output, &options, &|_, _| {})?;
            } else {
                for item in &mut diff.entries {
                    item.state = State::Same;
                }
                compared = SystemTime::now();
            }
        }
        summary.free = veyveytool_clone::free_space(&self.output);
        for item in diff.entries {
            let job = item.job;
            let a = &mut summary.archives[job.archive];
            a.count += 1;
            a.size += job.size;
            if job.name.is_none() {
                summary.unknown.push(job.output.clone());
            }
            summary
                .tree
                .insert(job.output.clone(), item.state, job.size);
            if item.state != State::Same {
                summary.bytes += job.size;
            }
            match item.state {
                State::Missing => {
                    summary.added += job.size;
                    a.missing += 1;
                    summary.missing.push(job.output);
                }
                State::Different => {
                    a.different += 1;
                    summary.different.push(job.output);
                }
                State::Same => a.same += 1,
            }
        }
        summary.extra = diff.extra;
        summary.tree.sort();
        if let Ok(last) = last {
            let full = self.archives.is_empty();
            let same_target = last.game == self.source && last.output == self.output;
            let mut current = Last {
                game: self.source.clone(),
                output: self.output.clone(),
                different: summary.different.iter().cloned().collect(),
                archives: written_stamps,
                compared: if full {
                    millis(compared).unwrap_or(0)
                } else {
                    0
                },
                textures: last.textures.clone(),
                scripts: last.scripts.clone(),
                text: last.text.clone(),
                params: last.params.clone(),
                hide_details: last.hide_details,
            };
            if !full && same_target {
                current.archives.clone_from(&last.archives);
                current.compared = last.compared;
                current.different.clone_from(&last.different);
                for folder in &summary.tree.folders {
                    for file in &folder.files {
                        if file.state == State::Different {
                            current.different.insert(file.path.clone());
                        } else {
                            current.different.remove(&file.path);
                        }
                    }
                }
            }
            summary.updated = full
                && same_target
                && !last.archives.is_empty()
                && last.archives != current.archives;
            if summary.updated {
                summary.changed = current
                    .different
                    .difference(&last.different)
                    .cloned()
                    .collect();
            }
            if current != last
                && let Err(error) = config::save(UNPACK.file, &current)
            {
                summary.errors.push(format!("{error:#}"));
            }
        }
        Ok(summary)
    }

    fn remember_source(&self, summary: &mut Summary) {
        if let Ok(last) = previous() {
            let current = Last {
                game: self.source.clone(),
                output: self.output.clone(),
                textures: last.textures.clone(),
                scripts: last.scripts.clone(),
                text: last.text.clone(),
                params: last.params.clone(),
                hide_details: last.hide_details,
                ..Default::default()
            };
            if current != last
                && let Err(error) = config::save(UNPACK.file, &current)
            {
                summary.errors.push(format!("{error:#}"));
            }
        }
    }
}

fn file_title(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

/// Read raw bytes (and optional sibling `.bdt` bytes) for `file_key` from `source`.
fn read_source_bytes(
    source: &Path,
    source_kind: SourceKind,
    file_key: &str,
) -> Result<(String, Vec<u8>, Option<Vec<u8>>)> {
    let rel = file_key.trim_start_matches('/');
    let name = rel.rsplit('/').next().unwrap_or(rel).to_owned();
    if source_kind == SourceKind::SingleFile {
        let data = std::fs::read(source)?;
        let bdt = sibling_bdt_on_disk(source).and_then(|p| std::fs::read(p).ok());
        return Ok((name, data, bdt));
    }
    if source_kind == SourceKind::ArchivedGame {
        let files = GameFiles::open(source, &KeySource::default())?;
        let data = files.read(file_key)?;
        let bdt = if file_key.to_ascii_lowercase().ends_with("bhd") {
            let bdt_key = format!("{}bdt", &file_key[..file_key.len() - 3]);
            files.read(&bdt_key).ok()
        } else {
            None
        };
        return Ok((name, data, bdt));
    }
    let real = source.join(rel);
    let data = std::fs::read(&real).with_context(|| format!("read {}", real.display()))?;
    let bdt = sibling_bdt_on_disk(&real).and_then(|p| std::fs::read(p).ok());
    Ok((name, data, bdt))
}

fn sibling_bdt_on_disk(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    let lower = name.to_ascii_lowercase();
    let wanted = if lower.ends_with("bhd") {
        format!("{}bdt", &name[..name.len() - 3])
    } else if lower.ends_with("bhd.dcx") {
        format!("{}bdt.dcx", &name[..name.len() - 7])
    } else {
        return None;
    };
    let direct = path.with_file_name(&wanted);
    if direct.is_file() {
        return Some(direct);
    }
    std::fs::read_dir(path.parent()?)
        .ok()?
        .flatten()
        .find_map(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(&wanted))
                .then(|| e.path())
        })
}

/// Expand a container lazily without unpacking to disk.
pub(super) fn list_container_task(
    source: PathBuf,
    source_kind: SourceKind,
    key: ContainerKey,
) -> Result<Vec<ContainerEntry>> {
    let (name, data, bdt) = read_source_bytes(&source, source_kind, &key.file_key)?;
    if key.chain.is_empty() {
        repack::list_container(&name, &data, bdt.as_deref())
    } else {
        let (inner_name, inner_bytes) =
            repack::read_entry_chain(&name, &data, bdt.as_deref(), &key.chain)?;
        repack::list_container(&inner_name, &inner_bytes, None)
    }
}

/// Inspect a selected file or nested entry, decoding texture previews to BGRA8 for GPUI.
pub(super) fn preview_item_task(
    source: PathBuf,
    source_kind: SourceKind,
    key: ContainerKey,
) -> PreviewData {
    let res = (|| -> Result<PreviewData> {
        let (root_name, data, bdt) = read_source_bytes(&source, source_kind, &key.file_key)?;
        let (display_name, bytes) = if key.chain.is_empty() {
            (root_name, data)
        } else {
            repack::read_entry_chain(&root_name, &data, bdt.as_deref(), &key.chain)?
        };
        let size = bytes.len() as u64;
        let capabilities = repack::inspect_capabilities(&display_name, &bytes);
        let dcx_name = repack::dcx_preset_name(&bytes);
        let texture = if capabilities.dds || capabilities.tpf {
            repack::preview_dds(&display_name, &bytes, 512)
                .ok()
                .map(preview_to_bgra)
        } else {
            None
        };
        Ok(PreviewData {
            key: key.clone(),
            display_name,
            size,
            capabilities,
            dcx_name,
            texture,
            error: None,
        })
    })();
    match res {
        Ok(data) => data,
        Err(err) => PreviewData {
            key,
            display_name: String::new(),
            size: 0,
            capabilities: Capabilities::default(),
            dcx_name: None,
            texture: None,
            error: Some(format!("{err:#}")),
        },
    }
}

fn preview_to_bgra(tex: TexturePreview) -> PreviewTexture {
    let mut bgra = tex.rgba;
    for px in bgra.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    PreviewTexture {
        width: tex.width,
        height: tex.height,
        orig_width: tex.info.width,
        orig_height: tex.info.height,
        mipmaps: tex.info.mipmaps,
        format: tex.info.format,
        bgra,
    }
}

fn load_paramdefs_for(source: &Path) -> Option<Arc<ParamDefSet>> {
    let mut defs = ParamDefSet::default();
    for ancestor in source.ancestors() {
        let cand = ancestor.join("paramdef/paramdef.paramdefbnd.dcx");
        if cand.is_file() {
            let _ = defs.load_path(&cand);
            break;
        }
    }
    if defs.is_empty() {
        defs = ParamDefSet::builtin(Layout::Er);
    }
    (!defs.is_empty()).then(|| Arc::new(defs))
}

/// Parameters for a background [`run_take_out`] job.
pub(super) struct TakeOutRequest {
    pub source: PathBuf,
    pub source_kind: SourceKind,
    pub output: PathBuf,
    pub targets: Vec<TakeOutTarget>,
    pub only_kinds: BTreeSet<FileKind>,
    pub formats: FormatChoices,
    pub allow_game_dir: bool,
}

/// Unpacks selected files or nested entries into `output` with the chosen format options.
pub(super) fn run_take_out(req: TakeOutRequest, progress: &Progress) -> Result<ActionResult> {
    let TakeOutRequest {
        source,
        source_kind,
        output,
        targets,
        only_kinds,
        formats,
        allow_game_dir,
    } = req;
    anyhow::ensure!(!targets.is_empty(), "No files selected");
    if !allow_game_dir && repack::is_inside_game_dir(&output) {
        return Ok(ActionResult {
            summary: "Output is inside a game folder".into(),
            open_dir: output,
            errors: vec!["Refused to write into a game directory".into()],
            notes: Vec::new(),
            is_repack: false,
            blocked_game_dir: true,
            repackable: None,
        });
    }
    std::fs::create_dir_all(&output).with_context(|| format!("create {}", output.display()))?;
    let paramdefs = load_paramdefs_for(&source);
    let open_opts = OpenOptions {
        textures: formats.textures,
        scripts: formats.scripts,
        text: formats.text,
        params: formats.params,
        decompress_dcx: true,
        recursive: formats.recursive,
        only: only_kinds.into_iter().collect(),
        jobs: 0,
        replace: true,
        paramdefs,
        cancel: Some(progress.cancel.clone()),
    };

    let game_files = if source_kind == SourceKind::ArchivedGame {
        Some(Arc::new(GameFiles::open(&source, &KeySource::default())?))
    } else {
        None
    };

    progress.total.store(targets.len(), Relaxed);
    let _ = progress.writing.set(Instant::now());
    let done = AtomicUsize::new(0);
    let next_idx = AtomicUsize::new(0);
    let workers = open_opts.workers(targets.len());
    let reports: Vec<OpenReport> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut local = Vec::new();
                    loop {
                        if progress.cancel.load(Relaxed) {
                            local.push(OpenReport {
                                cancelled: true,
                                ..Default::default()
                            });
                            break;
                        }
                        let i = next_idx.fetch_add(1, Relaxed);
                        let Some(target) = targets.get(i) else {
                            break;
                        };
                        let res = take_out_one(
                            &source,
                            source_kind,
                            game_files.as_deref(),
                            &output,
                            target,
                            &open_opts,
                        )
                        .unwrap_or_else(|e| OpenReport {
                            errors: vec![format!("{e:#}")],
                            ..Default::default()
                        });
                        progress.bytes.fetch_add(res.bytes, Relaxed);
                        let finished = done.fetch_add(1, Relaxed) + 1;
                        progress.done.store(finished, Relaxed);
                        local.push(res);
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| {
                h.join().unwrap_or_else(|_| {
                    vec![OpenReport {
                        errors: vec!["A file made the reader stop. Some files are missing".into()],
                        ..Default::default()
                    }]
                })
            })
            .collect()
    });

    let mut written = 0usize;
    let mut bytes = 0u64;
    let mut errors = Vec::new();
    let mut outputs = Vec::new();
    let mut cancelled = false;
    for r in reports {
        written += r.written;
        bytes += r.bytes;
        errors.extend(r.errors);
        outputs.extend(r.outputs);
        cancelled |= r.cancelled;
    }
    if cancelled {
        return Err(veyveytool_unpacker::Cancelled.into());
    }
    Ok(ActionResult {
        summary: format!(
            "{written} {} · {}",
            if written == 1 { "file" } else { "files" },
            super::size(bytes)
        ),
        open_dir: output,
        errors,
        notes: Vec::new(),
        is_repack: false,
        blocked_game_dir: false,
        repackable: match outputs.as_slice() {
            [only] if repack::is_packable_path(only) => Some(only.clone()),
            _ => None,
        },
    })
}

fn take_out_one(
    source: &Path,
    source_kind: SourceKind,
    game_files: Option<&GameFiles>,
    output: &Path,
    target: &TakeOutTarget,
    options: &OpenOptions,
) -> Result<OpenReport> {
    match target {
        TakeOutTarget::File(file_key) => {
            let rel = file_key.trim_start_matches('/');
            let dst = if source_kind == SourceKind::SingleFile {
                output.to_path_buf()
            } else {
                output.join(Path::new(rel).parent().unwrap_or(Path::new("")))
            };
            if let Some(files) = game_files {
                let data = files.read(file_key)?;
                let bdt = if file_key.to_ascii_lowercase().ends_with("bhd") {
                    let bdt_key = format!("{}bdt", &file_key[..file_key.len() - 3]);
                    files.read(&bdt_key).ok()
                } else {
                    None
                };
                let name = rel.rsplit('/').next().unwrap_or(rel);
                repack::open_bytes(name, &data, bdt.as_deref(), &dst, options)
            } else if source_kind == SourceKind::SingleFile {
                repack::open_file(source, &dst, options)
            } else {
                repack::open_file(&source.join(rel), &dst, options)
            }
        }
        TakeOutTarget::Entry(key) => {
            let (root_name, data, bdt) = if let Some(files) = game_files {
                let d = files.read(&key.file_key)?;
                let b = if key.file_key.to_ascii_lowercase().ends_with("bhd") {
                    let bdt_key = format!("{}bdt", &key.file_key[..key.file_key.len() - 3]);
                    files.read(&bdt_key).ok()
                } else {
                    None
                };
                let name = key
                    .file_key
                    .rsplit('/')
                    .next()
                    .unwrap_or(&key.file_key)
                    .to_owned();
                (name, d, b)
            } else {
                read_source_bytes(source, source_kind, &key.file_key)?
            };
            let (entry_name, entry_bytes) =
                repack::read_entry_chain(&root_name, &data, bdt.as_deref(), &key.chain)?;
            let mut single_opts = options.clone();
            single_opts.only.clear();
            repack::open_bytes(&entry_name, &entry_bytes, None, output, &single_opts)
        }
    }
}

/// Repack a manifest folder or converted FMG/PARAM file into `output` (or beside source).
pub(super) fn run_repack(
    source: PathBuf,
    output: Option<PathBuf>,
    allow_game_dir: bool,
    progress: &Progress,
) -> Result<ActionResult> {
    progress.total.store(1, Relaxed);
    let _ = progress.writing.set(Instant::now());
    let dest_dir = output
        .clone()
        .unwrap_or_else(|| source.parent().unwrap_or(Path::new(".")).to_path_buf());
    if !allow_game_dir && repack::is_inside_game_dir(&dest_dir) {
        return Ok(ActionResult {
            summary: "Target is inside a game folder".into(),
            open_dir: dest_dir,
            errors: vec!["Refused to write into a game directory".into()],
            notes: Vec::new(),
            is_repack: true,
            blocked_game_dir: true,
            repackable: Some(source),
        });
    }
    let paramdefs = load_paramdefs_for(&source);
    let opts = PackOptions {
        output: output.clone(),
        backup: true,
        allow_game_dir,
        paramdefs,
        jobs: 0,
        cancel: Some(progress.cancel.clone()),
    };
    let rep: PackReport = repack::pack_path(&source, &opts)?;
    progress.done.store(1, Relaxed);
    let open_dir = rep
        .outputs
        .first()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .or(output)
        .unwrap_or_else(|| source.parent().unwrap_or(Path::new(".")).to_path_buf());
    Ok(ActionResult {
        summary: format!("Repacked · {}", super::size(rep.bytes)),
        open_dir,
        errors: rep.errors,
        notes: rep.fallbacks,
        is_repack: true,
        blocked_game_dir: false,
        repackable: Some(source),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_containers_goes_with_each_of_them() {
        let entry = |chain: &[usize]| {
            TakeOutTarget::Entry(ContainerKey {
                file_key: "a.bnd".into(),
                chain: chain.to_vec(),
            })
        };
        let file = TakeOutTarget::File("a.bnd".into());
        assert_eq!(entry(&[1, 0]).around(), [file.clone(), entry(&[1])]);
        assert_eq!(entry(&[1]).around(), std::slice::from_ref(&file));
        assert_eq!(file.around(), []);
    }

    #[test]
    fn scans_loose_dsr_directory_with_kind_totals() {
        let dir = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("DarkSoulsRemastered.exe"), b"exe").unwrap();
        std::fs::create_dir_all(dir.path().join("chr")).unwrap();
        std::fs::create_dir_all(dir.path().join("script")).unwrap();
        std::fs::write(dir.path().join("chr/c1000.chrbnd.dcx"), b"12345").unwrap();
        std::fs::write(dir.path().join("script/aiCommon.luabnd.dcx"), b"abcdef").unwrap();

        let files = GameFiles::open(dir.path(), &KeySource::default()).unwrap();
        let sel = Selection {
            source: dir.path().to_path_buf(),
            output: out.path().to_path_buf(),
            archives: Vec::new(),
        };
        let summary = sel
            .scan_loose_summary(&files, &Progress::default())
            .unwrap();
        assert_eq!(summary.source_kind, SourceKind::LooseGame);
        assert!(summary.archives.is_empty());
        assert_eq!(summary.tree.folders[0].count, 3);
        assert_eq!(summary.tree.folders[0].bytes, 14);
        assert_eq!(
            summary.tree.kind_totals[super::super::tree::kind_index(FileKind::Models)],
            (1, 5)
        );
        assert_eq!(
            summary.tree.kind_totals[super::super::tree::kind_index(FileKind::Scripts)],
            (1, 6)
        );
    }
}
