//! Browse, compare, extract, preview, and repack game archives, loose files,
//! folders, and binders.
mod render;
mod task;
mod tree;

use super::*;
use gpui::RenderImage;
use gpui::component::menu::{DropdownMenu as _, PopupMenuItem};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering::Relaxed};
use task::{
    ActionResult, FormatChoices, Mode, PreviewData, Progress, Selection, SourceKind, Summary,
    TakeOutTarget,
};
use tree::{ContainerKey, ContainerState, Row};
use veyveytool_unpacker::compare::Cache;
use veyveytool_unpacker::repack::{self, FileKind};
use widgets::{page_header, page_title};

#[derive(Clone, Debug)]
pub(in crate::app) enum UnpackAction {
    OpenSource(PathBuf),
    PickFolder,
    PickFile,
    FocusFilter,
}

#[derive(Default)]
pub(super) struct Page {
    inputs: Option<[Entity<InputState>; 3]>,
    archives: Vec<String>,
    checked: Option<Selection>,
    summary: Arc<Summary>,
    cache: Cache,
    progress: Option<(Arc<Progress>, Instant)>,
    category: usize,
    dismissed: bool,
    rows: tree::Rows,
    loading: bool,
    last: Option<task::Last>,
    scroll: UniformListScrollHandle,
    kinds: BTreeSet<FileKind>,
    filter: tree::Filter,
    plan: Plan,
    formats: FormatChoices,
    containers: HashMap<ContainerKey, ContainerState>,
    ticked: BTreeSet<TakeOutTarget>,
    cursor: Option<usize>,
    preview: Option<PreviewData>,
    preview_image: Option<Arc<RenderImage>>,
    result: Option<ActionResult>,
    pending_source: Option<PathBuf>,
    pending_focus_filter: bool,
}

/// What "Take out" would write now.
#[derive(Default)]
struct Plan {
    targets: Arc<Vec<TakeOutTarget>>,
    bytes: u64,
    /// Folders with every shown file ticked.
    full: HashSet<usize>,
}

impl Page {
    /// Goes through all files of the game, so only when something has changed.
    fn refresh_plan(&mut self) {
        let tree = &self.summary.tree;
        let ticked: HashSet<&str> = self
            .ticked
            .iter()
            .filter_map(|target| match target {
                TakeOutTarget::File(key) => Some(key.as_str()),
                TakeOutTarget::Entry(_) => None,
            })
            .collect();
        let full = tree.full_folders(&self.filter, &ticked);
        let (targets, bytes) = if self.ticked.is_empty() {
            let mut files = Vec::new();
            tree.matching(0, &self.filter, &mut files);
            let targets = files
                .iter()
                .map(|file| TakeOutTarget::File(file.key.clone()))
                .collect();
            (targets, files.iter().map(|file| file.bytes).sum())
        } else {
            let files: u64 = tree
                .folders
                .iter()
                .flat_map(|folder| &folder.files)
                .filter(|file| ticked.contains(file.key.as_str()))
                .map(|file| file.bytes)
                .sum();
            let entries: u64 = self
                .ticked
                .iter()
                .filter_map(|target| match target {
                    TakeOutTarget::File(_) => None,
                    TakeOutTarget::Entry(key) => Some(self.entry_size(key)),
                })
                .sum();
            (self.ticked.iter().cloned().collect(), files + entries)
        };
        self.plan = Plan {
            targets: Arc::new(targets),
            bytes,
            full,
        };
    }

    /// Only some files are wanted, not the whole game.
    fn selective(&self) -> bool {
        !self.ticked.is_empty() || self.filter.is_on()
    }

    /// The space the main button is going to need.
    fn needed(&self) -> u64 {
        if self.selective() {
            self.plan.bytes
        } else {
            self.summary.added
        }
    }

    fn entry_size(&self, key: &ContainerKey) -> u64 {
        let Some((&last, rest)) = key.chain.split_last() else {
            return 0;
        };
        let parent = ContainerKey {
            file_key: key.file_key.clone(),
            chain: rest.to_vec(),
        };
        match self.containers.get(&parent) {
            Some(ContainerState::Loaded(list)) => list.get(last).map_or(0, |e| e.size),
            _ => 0,
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows
            .rebuild(&self.summary.tree, &self.filter, &self.containers);
    }

    fn selection(&self, cx: &App) -> Option<Selection> {
        let fields = self.inputs.as_ref()?;
        let source = fields[0].read(cx).value().trim().to_owned();
        let output = fields[1].read(cx).value().trim().to_owned();
        if source.is_empty() {
            return None;
        }
        let output = if output.is_empty() {
            suggested_output(&source)
        } else {
            output
        };
        Some(Selection {
            source: source.into(),
            output: output.into(),
            archives: self.archives.clone(),
        })
    }

    pub(super) fn output_dir(&self, cx: &App) -> Option<PathBuf> {
        let fields = self.inputs.as_ref()?;
        let raw = fields[1].read(cx).value().trim().to_owned();
        if !raw.is_empty() {
            return Some(PathBuf::from(raw));
        }
        let source = fields[0].read(cx).value().trim().to_owned();
        (!source.is_empty()).then(|| PathBuf::from(suggested_output(&source)))
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        if let Some((p, _)) = &self.progress {
            p.cancel.store(true, Relaxed);
        }
    }
}

fn number(n: usize) -> String {
    let mut text = n.to_string();
    for i in (1..text.len()).rev().skip(2).step_by(3) {
        text.insert(i, ',');
    }
    text
}

fn suggested_output(source: &str) -> String {
    let path = Path::new(source);
    if repack::is_packable_path(path)
        && let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !repack::is_inside_game_dir(parent)
    {
        return parent.display().to_string();
    }
    let name = path
        .file_name()
        .filter(|name| !name.eq_ignore_ascii_case("game"))
        .or_else(|| path.parent()?.file_name())
        .unwrap_or_default();
    dirs::home_dir()
        .unwrap_or_default()
        .join("Unpacked")
        .join(name)
        .display()
        .to_string()
}

fn size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.2} GiB", bytes as f64 / 1073741824.)
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / 1048576.)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{} B", number(bytes as usize))
    }
}

fn bar(fraction: f32) -> Div {
    div().h(dp(3.)).w_full().bg(BORDER.rgb()).child(
        div()
            .h_full()
            .bg(ACCENT.rgb())
            .w(relative(fraction.clamp(0., 1.))),
    )
}

impl Desktop {
    #[cfg(feature = "launch")]
    fn unpack_installs(&self) -> Option<Vec<(String, String)>> {
        use veyveytool_core::launch::LaunchGame;
        Some(
            self.snapshot
                .launch
                .discovery
                .steam
                .games
                .values()
                .filter(|g| g.game != LaunchGame::ArmoredCore6)
                .filter_map(|g| {
                    Some((
                        g.game.label().to_owned(),
                        g.exe_path.parent()?.display().to_string(),
                    ))
                })
                .collect(),
        )
    }

    #[cfg(not(any(feature = "inspector", feature = "launch")))]
    fn unpack_installs(&self) -> Option<Vec<(String, String)>> {
        Some(Vec::new())
    }

    #[cfg(not(any(feature = "inspector", feature = "launch")))]
    fn attached_install(&self) -> Option<String> {
        None
    }

    #[cfg(feature = "launch")]
    fn attached_install(&self) -> Option<String> {
        let game = veyveytool_core::launch::LaunchGame::from_practice_game(self.snapshot.game?)?;
        self.snapshot.connection.as_ref()?;
        self.unpack_installs()?
            .into_iter()
            .find(|(name, _)| name == game.label())
            .map(|(_, path)| path)
    }

    pub(super) fn unpack_action(
        &mut self,
        action: UnpackAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.go(Location {
            tab: Tab::Unpack,
            context: self.context(),
        });
        match action {
            UnpackAction::OpenSource(path) => {
                let text = path.display().to_string();
                if self.unpack.inputs.is_some() {
                    self.set_unpack_field(0, text, window, cx);
                } else {
                    self.unpack.pending_source = Some(path);
                }
            }
            UnpackAction::PickFolder => self.browse_unpack_source(false, window, cx),
            UnpackAction::PickFile => self.browse_unpack_source(true, window, cx),
            UnpackAction::FocusFilter => {
                if !self.focus_unpack_filter(window, cx) {
                    self.unpack.pending_focus_filter = true;
                }
            }
        }
    }

    pub(super) fn unpack_palette_items(&self) -> Vec<PickItem> {
        let mut items = vec![
            PickItem {
                title: "Unpack · Open folder".into(),
                detail: "Pick a game, mod, or unpacked folder".into(),
                action: Action::Unpack(UnpackAction::PickFolder),
                game: None,
            },
            PickItem {
                title: "Unpack · Open file".into(),
                detail: "Pick a binder, TPF, DCX, Lua, ESD, FMG, or PARAM".into(),
                action: Action::Unpack(UnpackAction::PickFile),
                game: None,
            },
            PickItem {
                title: "Unpack · Focus filter".into(),
                detail: "Filter files in the Unpack tab".into(),
                action: Action::Unpack(UnpackAction::FocusFilter),
                game: None,
            },
        ];
        if let Some(installs) = self.unpack_installs() {
            for (name, path) in installs {
                items.push(PickItem {
                    title: format!("Unpack · {name}"),
                    detail: path.clone(),
                    action: Action::Unpack(UnpackAction::OpenSource(PathBuf::from(path))),
                    game: None,
                });
            }
        }
        items
    }

    pub(super) fn drop_unpack_paths(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = paths.paths().first() else {
            return;
        };
        let text = first.display().to_string();
        if self.unpack.inputs.is_some() {
            self.set_unpack_field(0, text, window, cx);
        } else {
            self.unpack.pending_source = Some(first.clone());
            cx.notify();
        }
    }

    pub(super) fn focus_unpack_filter(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(fields) = &self.unpack.inputs else {
            return false;
        };
        fields[2].update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
        true
    }

    pub(super) fn unpack_filter_value(&self, cx: &App) -> String {
        self.unpack
            .inputs
            .as_ref()
            .map(|fields| fields[2].read(cx).value().to_string())
            .unwrap_or_default()
    }

    /// Takes over the search and the kinds.
    pub(super) fn filter_unpack(&mut self, cx: &mut Context<Self>) {
        let query = self.unpack_filter_value(cx);
        let page = &mut self.unpack;
        page.filter = tree::Filter::new(&page.summary.tree, &page.kinds, &query);
        page.refresh_plan();
        self.rebuild_unpack_rows(cx);
    }

    fn rebuild_unpack_rows(&mut self, cx: &mut Context<Self>) {
        let page = &mut self.unpack;
        page.rebuild_rows();
        if page.cursor.is_some_and(|i| i >= page.rows.len()) {
            page.cursor = page.rows.len().checked_sub(1);
        }
        cx.notify();
    }

    pub(super) fn unpack_key(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.workspace.location.tab != Tab::Unpack || !modifiers.is_empty() {
            return false;
        }
        if Self::typing(window) {
            if key == "escape" || key == "down" {
                let in_filter = self
                    .unpack
                    .inputs
                    .as_ref()
                    .is_some_and(|f| f[2].focus_handle(cx).is_focused(window));
                if in_filter {
                    window.focus(&self.ui.focus, cx);
                    if key == "down" && self.unpack.rows.len() > 0 {
                        self.unpack.cursor = Some(0);
                    }
                    cx.notify();
                    return true;
                }
            }
            return false;
        }
        if key == "escape" {
            if self.unpack.preview.take().is_some() {
                self.unpack.preview_image = None;
                cx.notify();
                return true;
            }
            if !self.unpack_filter_value(cx).is_empty() {
                self.set_unpack_field(2, String::new(), window, cx);
                return true;
            }
            return false;
        }
        if self.unpack.category != 0 || self.unpack.rows.len() == 0 {
            return false;
        }
        let len = self.unpack.rows.len();
        match key {
            "up" | "down" | "pageup" | "pagedown" => {
                let delta: isize = match key {
                    "up" => -1,
                    "down" => 1,
                    "pageup" => -10,
                    _ => 10,
                };
                let next = match self.unpack.cursor {
                    Some(cur) => cur.saturating_add_signed(delta).min(len - 1),
                    None => 0,
                };
                self.unpack.cursor = Some(next);
                self.unpack
                    .scroll
                    .scroll_to_item(next, ScrollStrategy::Nearest);
                cx.notify();
                true
            }
            "space" => {
                let Some(idx) = self.unpack.cursor else {
                    return false;
                };
                self.toggle_row_tick(idx, cx);
                true
            }
            "enter" | "right" | "left" => {
                let Some(idx) = self.unpack.cursor else {
                    return false;
                };
                self.activate_row(idx, key, cx);
                true
            }
            _ => false,
        }
    }

    fn toggle_row_tick(&mut self, row_index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.unpack.rows.rows.get(row_index).cloned() else {
            return;
        };
        match row {
            Row::Folder { id, .. } => self.toggle_folder_tick(id, cx),
            Row::File {
                folder_id, offset, ..
            } => {
                let key = self.unpack.summary.tree.folders[folder_id].files[offset]
                    .key
                    .clone();
                self.toggle_tick(TakeOutTarget::File(key), cx);
            }
            Row::Entry { parent, index, .. } => {
                let mut chain = parent.chain;
                chain.push(index);
                self.toggle_tick(
                    TakeOutTarget::Entry(ContainerKey {
                        file_key: parent.file_key,
                        chain,
                    }),
                    cx,
                );
            }
            Row::ContainerNote { .. } => {}
        }
    }

    fn activate_row(&mut self, row_index: usize, key: &str, cx: &mut Context<Self>) {
        let Some(row) = self.unpack.rows.rows.get(row_index).cloned() else {
            return;
        };
        match row {
            Row::Folder { id, .. } => {
                let open = self.unpack.rows.open_folders.contains(&id);
                if (key == "right" && !open) || (key == "left" && open) || key == "enter" {
                    let p = &mut self.unpack;
                    p.rows
                        .toggle_folder(&p.summary.tree, id, &p.filter, &p.containers);
                    cx.notify();
                }
            }
            Row::File {
                folder_id, offset, ..
            } => {
                let file = self.unpack.summary.tree.folders[folder_id].files[offset].clone();
                let ckey = ContainerKey {
                    file_key: file.key,
                    chain: Vec::new(),
                };
                let open = self.unpack.rows.open_containers.contains(&ckey);
                if key == "left" {
                    if open {
                        self.toggle_container(ckey, cx);
                    }
                } else if key == "right" {
                    if file.expandable && !open {
                        self.toggle_container(ckey, cx);
                    }
                } else {
                    self.select_preview(ckey.clone(), cx);
                    if file.expandable {
                        self.toggle_container(ckey, cx);
                    }
                }
            }
            Row::Entry { parent, index, .. } => {
                let expandable = match self.unpack.containers.get(&parent) {
                    Some(ContainerState::Loaded(list)) => {
                        list.get(index).is_some_and(|e| e.expandable)
                    }
                    _ => false,
                };
                let mut chain = parent.chain;
                chain.push(index);
                let ckey = ContainerKey {
                    file_key: parent.file_key,
                    chain,
                };
                let open = self.unpack.rows.open_containers.contains(&ckey);
                if key == "left" {
                    if open {
                        self.toggle_container(ckey, cx);
                    }
                } else if key == "right" {
                    if expandable && !open {
                        self.toggle_container(ckey, cx);
                    }
                } else {
                    self.select_preview(ckey.clone(), cx);
                    if expandable {
                        self.toggle_container(ckey, cx);
                    }
                }
            }
            Row::ContainerNote { .. } => {}
        }
    }

    pub(super) fn toggle_folder_tick(&mut self, folder_id: usize, cx: &mut Context<Self>) {
        let page = &mut self.unpack;
        let mut files = Vec::new();
        page.summary
            .tree
            .matching(folder_id, &page.filter, &mut files);
        let full = page.plan.full.contains(&folder_id);
        for file in files {
            let target = TakeOutTarget::File(file.key.clone());
            if full {
                page.ticked.remove(&target);
            } else {
                page.ticked.insert(target);
            }
        }
        page.refresh_plan();
        cx.notify();
    }

    fn toggle_tick(&mut self, target: TakeOutTarget, cx: &mut Context<Self>) {
        let page = &mut self.unpack;
        if !page.ticked.remove(&target) {
            page.ticked.insert(target);
        }
        page.refresh_plan();
        cx.notify();
    }

    fn toggle_container(&mut self, key: ContainerKey, cx: &mut Context<Self>) {
        let opened = {
            let p = &mut self.unpack;
            p.rows
                .toggle_container(&p.summary.tree, key.clone(), &p.filter, &p.containers)
        };
        if !opened || self.unpack.containers.contains_key(&key) {
            cx.notify();
            return;
        }
        let source = self.unpack.summary.source_path.clone();
        let source_kind = self.unpack.summary.source_kind;
        self.unpack
            .containers
            .insert(key.clone(), ContainerState::Loading);
        self.rebuild_unpack_rows(cx);

        cx.spawn(async move |this, cx| {
            let key_bg = key.clone();
            let result = cx
                .background_executor()
                .spawn(async move { task::list_container_task(source, source_kind, key_bg) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let state = match result {
                    Ok(entries) => ContainerState::Loaded(entries),
                    Err(err) => ContainerState::Failed(format!("{err:#}")),
                };
                this.unpack.containers.insert(key, state);
                this.rebuild_unpack_rows(cx);
            });
        })
        .detach();
    }

    fn select_preview(&mut self, key: ContainerKey, cx: &mut Context<Self>) {
        let source = self.unpack.summary.source_path.clone();
        let source_kind = self.unpack.summary.source_kind;
        let expected_source = source.clone();
        let expected_key = key.clone();
        cx.spawn(async move |this, cx| {
            let preview = cx
                .background_executor()
                .spawn(async move { task::preview_item_task(source, source_kind, key) })
                .await;
            let image = render::build_preview_image(&preview);
            let _ = this.update(cx, |this, cx| {
                if this.unpack.summary.source_path == expected_source && preview.key == expected_key
                {
                    this.unpack.preview = Some(preview);
                    this.unpack.preview_image = image;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn take_out_planned(&mut self, allow_game_dir: bool, cx: &mut Context<Self>) {
        let targets = self.unpack.plan.targets.to_vec();
        self.start_take_out_inner(targets, allow_game_dir, cx);
    }

    fn start_take_out(&mut self, targets: Vec<TakeOutTarget>, cx: &mut Context<Self>) {
        self.start_take_out_inner(targets, false, cx);
    }

    fn start_take_out_inner(
        &mut self,
        targets: Vec<TakeOutTarget>,
        allow_game_dir: bool,
        cx: &mut Context<Self>,
    ) {
        if self.unpack.progress.is_some() || targets.is_empty() {
            return;
        }
        let Some(output) = self.unpack.output_dir(cx) else {
            return;
        };
        let req = task::TakeOutRequest {
            source: self.unpack.summary.source_path.clone(),
            source_kind: self.unpack.summary.source_kind,
            output,
            targets,
            only_kinds: self.unpack.kinds.clone(),
            formats: self.unpack.formats,
            allow_game_dir,
        };
        let progress = Arc::new(Progress::with_verb("Taking out"));
        self.unpack.progress = Some((progress.clone(), Instant::now()));
        self.unpack.result = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { task::run_take_out(req, &progress) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.unpack.progress = None;
                match res {
                    Ok(action_res) => {
                        if !action_res.errors.is_empty() {
                            let mut s =
                                (*this.unpack.summary).clone_errors_only_with(&action_res.errors);
                            if let Some(existing) = Arc::get_mut(&mut this.unpack.summary) {
                                existing.errors = std::mem::take(&mut s);
                            }
                        }
                        this.unpack.result = Some(action_res);
                    }
                    Err(err) => {
                        this.set_status(format!("{err:#}"), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_repack(&mut self, allow_game_dir: bool, cx: &mut Context<Self>) {
        if self.unpack.progress.is_some() {
            return;
        }
        let source = self.unpack.summary.source_path.clone();
        let output = self.unpack.output_dir(cx);
        let progress = Arc::new(Progress::with_verb("Repacking"));
        self.unpack.progress = Some((progress.clone(), Instant::now()));
        self.unpack.result = None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { task::run_repack(source, output, allow_game_dir, &progress) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.unpack.progress = None;
                match res {
                    Ok(action_res) => {
                        this.unpack.result = Some(action_res);
                    }
                    Err(err) => {
                        this.set_status(format!("{err:#}"), true);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn scan_unpack(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let page = &mut self.unpack;
        let Some(selection) = page.selection(cx) else {
            return;
        };
        if page.progress.is_some() {
            return;
        }
        let mut cache = std::mem::take(&mut page.cache);
        let progress = Arc::new(Progress::default());
        page.progress = Some((progress.clone(), Instant::now()));
        page.checked = None;
        page.result = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (cache, result, selection) = cx
                .background_executor()
                .spawn(async move {
                    let result = selection.run(mode, &mut cache, &progress);
                    (cache, result, selection)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let query = this.unpack_filter_value(cx);
                let page = &mut this.unpack;
                page.progress = None;
                page.cache = cache;
                page.scroll = UniformListScrollHandle::new();
                page.containers.clear();
                page.ticked.clear();
                page.preview = None;
                page.preview_image = None;
                page.cursor = None;
                let summary = match result {
                    Ok(s) => {
                        page.checked = Some(selection);
                        s
                    }
                    Err(e) => Summary {
                        errors: vec![format!("{e:#}")],
                        ..Default::default()
                    },
                };
                page.category = if (summary.source_kind == SourceKind::Empty)
                    || (summary.written.is_some() && !summary.errors.is_empty())
                {
                    5
                } else {
                    0
                };
                page.rows = tree::Rows::new(&summary.tree);
                page.filter = tree::Filter::new(&summary.tree, &page.kinds, &query);
                page.dismissed = false;
                let auto_file = (summary.source_kind == SourceKind::SingleFile)
                    .then(|| summary.tree.folders[0].files.first().cloned())
                    .flatten();
                page.summary = Arc::new(summary);
                page.refresh_plan();
                page.rebuild_rows();
                if let Some(file) = auto_file {
                    let key = ContainerKey {
                        file_key: file.key,
                        chain: Vec::new(),
                    };
                    this.select_preview(key.clone(), cx);
                    if file.expandable {
                        this.toggle_container(key, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_unpack_field(
        &mut self,
        index: usize,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.unpack.progress.is_some() {
            return;
        }
        if let Some(fields) = &self.unpack.inputs {
            if index == 0 {
                let output = suggested_output(&value);
                fields[1].update(cx, |state, cx| state.set_value(output, window, cx));
                fields[2].update(cx, |state, cx| state.set_value("", window, cx));
            }
            fields[index].update(cx, |state, cx| state.set_value(value, window, cx));
        }
        if index == 0 {
            self.unpack.archives.clear();
            self.unpack.kinds.clear();
        }
        if index == 2 {
            self.filter_unpack(cx);
        } else {
            self.scan_unpack(Mode::Look, cx);
        }
        cx.notify();
    }

    fn browse_unpack_source(&self, pick_file: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: pick_file,
            directories: !pick_file,
            multiple: false,
            prompt: Some(
                if pick_file {
                    "Open file"
                } else {
                    "Open folder"
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            this.set_unpack_field(0, path.display().to_string(), window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    error => this.set_status(format!("Picker unavailable: {error:?}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn browse_unpack_output(&self, window: &mut Window, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Output folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = picker.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            this.set_unpack_field(1, path.display().to_string(), window, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    error => this.set_status(format!("Folder picker unavailable: {error:?}"), true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn init_unpack_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        #[cfg(all(feature = "inspector", not(feature = "launch")))]
        self.ensure_installations(cx);
        if !self.unpack.loading {
            self.unpack.loading = true;
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async { task::previous() })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.unpack.last = Some(result.unwrap_or_else(|e| {
                        this.set_status(format!("{e:#}"), true);
                        task::Last::default()
                    }));
                    cx.notify();
                });
            })
            .detach();
        }
        let Some(installs) = self.unpack_installs() else {
            return false;
        };
        let Some(last) = self.unpack.last.take() else {
            return false;
        };
        self.unpack.formats = FormatChoices::from_last(&last);
        let previous = last.game.display().to_string();
        let pending = self
            .unpack
            .pending_source
            .take()
            .map(|p| p.display().to_string());
        let source = pending
            .or_else(|| self.attached_install())
            .or_else(|| (!previous.is_empty()).then(|| previous.clone()))
            .or_else(|| installs.first().map(|(_, path)| path.clone()))
            .unwrap_or_default();
        let output = if source == previous && !last.output.as_os_str().is_empty() {
            last.output.display().to_string()
        } else if !source.is_empty() {
            suggested_output(&source)
        } else {
            String::new()
        };
        self.unpack.inputs = Some(
            [
                ("Game, folder, or file", source),
                ("Output folder", output),
                ("Filter files…", String::new()),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, (placeholder, value))| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                });
                cx.subscribe_in(
                    &input,
                    window,
                    move |this, input, event: &InputEvent, window, cx| {
                        if matches!(event, InputEvent::Change) {
                            if index == 2 {
                                this.filter_unpack(cx);
                                return;
                            }
                            if index == 0
                                && this.unpack.checked.as_ref().is_some_and(|checked| {
                                    this.unpack
                                        .selection(cx)
                                        .is_none_or(|current| current.source != checked.source)
                                })
                            {
                                this.unpack.archives.clear();
                            }
                        }
                        let entered = matches!(event, InputEvent::PressEnter { .. });
                        if entered && index == 0 {
                            let source = input.read(cx).value().trim().to_owned();
                            let checked = this.unpack.checked.as_ref();
                            if checked.is_some_and(|c| c.source != Path::new(&source)) {
                                this.set_unpack_field(0, source, window, cx);
                                return;
                            }
                        }
                        if entered && index < 2 {
                            this.scan_unpack(Mode::Look, cx);
                        }
                        cx.notify();
                    },
                )
                .detach();
                input
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
        );
        if std::mem::take(&mut self.unpack.pending_focus_filter) {
            self.focus_unpack_filter(window, cx);
        }
        self.scan_unpack(Mode::Look, cx);
        true
    }

    pub(super) fn unpack_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.unpack.inputs.is_none() && !self.init_unpack_inputs(window, cx) {
            return muted("Finding games…").p_4().into_any_element();
        }
        let accent = ACCENT.get();
        let page = &self.unpack;
        let selection = page.selection(cx);
        let busy = page.progress.is_some();
        let ready = selection.is_some() && page.checked == selection && !busy;
        let summary = &page.summary;
        let narrow = window.viewport_size().width < dp(1080.);
        let header = self.unpack_header(ready, selection.is_some(), window, cx);

        let mut view = column()
            .id("unpack-drop-zone")
            .size_full()
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(landing(accent)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.drop_unpack_paths(paths, window, cx);
                cx.stop_propagation();
            }))
            .child(header);

        if let Some((p, _)) = &page.progress {
            view = view.child(bar(
                p.done.load(Relaxed) as f32 / p.total.load(Relaxed).max(1) as f32
            ));
        }
        view = view.child(self.unpack_inputs(ready, busy, cx));
        if let Some(res_bar) = self.unpack_result_bar(cx) {
            view = view.child(res_bar);
        }
        if !busy && page.checked.is_some() && !ready {
            return view
                .child(muted("Selection changed").p_4())
                .into_any_element();
        }
        if summary.source_kind == SourceKind::Empty && summary.errors.is_empty() {
            return view
                .child(muted("No source selected").p_4())
                .into_any_element();
        }
        if ready && summary.updated && !page.dismissed {
            view = view.child(self.unpack_update_banner(cx));
        }
        if ready && let Some(kinds) = self.unpack_kind_bar(narrow, cx) {
            view = view.child(kinds.py_1());
        }
        if ready && let Some(fmts) = self.unpack_format_bar(cx) {
            view = view.child(fmts.pb_1());
        }

        let preview = self.unpack_preview_pane(narrow, cx);
        let mut body = row().items_stretch().flex_1().min_h_0().py_2();
        if summary.source_kind.has_archives() {
            body = body.child(
                self.unpack_archives_sidebar(narrow, cx)
                    .overflow_y_scrollbar(),
            );
        } else {
            body = body.pl_4();
        }
        body = body.child(self.unpack_list(cx));
        if !narrow && let Some(pane) = preview {
            body = body.child(pane);
            view.child(body).into_any_element()
        } else {
            view = view.child(body);
            if let Some(pane) = preview {
                view = view.child(pane);
            }
            view.into_any_element()
        }
    }

    fn unpack_inputs(&self, ready: bool, busy: bool, cx: &Context<Self>) -> Div {
        let fields = self.unpack.inputs.as_ref().unwrap();
        let summary = &self.unpack.summary;
        let mut inputs = column().px_4().py_2().gap_2();

        // Source row
        let mut src_row = row()
            .gap_2()
            .child(muted("Source").w(dp(56.)))
            .child(Input::new(&fields[0]).small().flex_1().disabled(busy))
            .child(
                Button::new("unpack-pick-folder")
                    .small()
                    .label("Folder")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.browse_unpack_source(false, window, cx)
                    })),
            )
            .child(
                Button::new("unpack-pick-file")
                    .small()
                    .label("File")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.browse_unpack_source(true, window, cx)
                    })),
            );
        let installs = self.unpack_installs().unwrap_or_default();
        if !installs.is_empty() {
            src_row = src_row.child(self.unpack_choices("Installed", 0, installs, cx));
        }
        inputs = inputs.child(src_row);

        // Output + Filter row
        let mut out_row = row()
            .gap_2()
            .child(muted("Output").w(dp(56.)))
            .child(Input::new(&fields[1]).small().flex_1().disabled(busy))
            .child(
                Button::new("unpack-browse-out")
                    .small()
                    .label("Browse")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.browse_unpack_output(window, cx)),
                    ),
            );
        if ready && let Some(free) = summary.free {
            out_row = out_row.child(
                if summary.source_kind.has_archives() && free < self.unpack.needed() {
                    label(format!("Not enough space · {} free", size(free))).text_color(BAD.rgb())
                } else {
                    muted(format!("{} free", size(free)))
                },
            );
        }
        inputs = inputs.child(out_row);

        let mut filter_row = row()
            .gap_2()
            .child(muted("Filter").w(dp(56.)))
            .child(Input::new(&fields[2]).small().flex_1().disabled(busy));
        if !fields[2].read(cx).value().is_empty() {
            filter_row = filter_row.child(
                Button::new("unpack-clear")
                    .small()
                    .label("Clear")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_unpack_field(2, String::new(), window, cx)
                    })),
            );
        }
        inputs.child(filter_row)
    }

    fn unpack_update_banner(&self, cx: &Context<Self>) -> Div {
        let count = self.unpack.summary.changed.len();
        let message = if count == 0 {
            "Game updated · No unpacked files changed"
        } else {
            "Game archives changed"
        };
        row()
            .px_4()
            .gap_2()
            .child(label(message).text_color(if count == 0 {
                GOOD.rgb()
            } else {
                WARNING.rgb()
            }))
            .when(count > 0, |row| {
                row.child(
                    Button::new("show-changed")
                        .small()
                        .label(format!("What changed ({})", number(count)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unpack.category = 6;
                            this.unpack.scroll = UniformListScrollHandle::new();
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("dismiss-update")
                    .small()
                    .ghost()
                    .label("Dismiss")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.unpack.dismissed = true;
                        cx.notify();
                    })),
            )
    }

    fn unpack_header(
        &self,
        ready: bool,
        can_scan: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let page = &self.unpack;
        let summary = &page.summary;
        let title = if ready && !summary.title.is_empty() {
            summary.title.as_str()
        } else {
            "Unpack"
        };
        let mut header = page_header()
            .child(page_title(title).flex_shrink(1.).truncate())
            .child(div().flex_1());
        if let Some((p, start)) = &page.progress {
            return self.unpack_header_progress(header, p, *start, window);
        }
        if ready && summary.source_kind == SourceKind::Packable {
            let target = summary.pack_target.as_deref().unwrap_or("archive");
            return header.child(
                Button::new("unpack-repack")
                    .small()
                    .primary()
                    .label(format!("Repack {target}"))
                    .on_click(cx.listener(|this, _, _, cx| this.start_repack(false, cx))),
            );
        }
        if ready && summary.source_kind.has_archives() && !page.selective() {
            return self.unpack_header_whole_game(header, can_scan, cx);
        }
        let (count, bytes) = (page.plan.targets.len(), page.plan.bytes);
        let action_label = if !ready {
            "Scan".to_owned()
        } else if count == 0 {
            "No matches".to_owned()
        } else {
            format!(
                "Take out {} {} · {}",
                number(count),
                if count == 1 { "file" } else { "files" },
                size(bytes)
            )
        };
        header = header.child(
            Button::new("unpack-scan")
                .small()
                .label("Rescan")
                .disabled(!can_scan)
                .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Scan, cx))),
        );
        if ready {
            header = header.child(
                Button::new("unpack-take-out")
                    .small()
                    .primary()
                    .label(action_label)
                    .disabled(count == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.take_out_planned(false, cx))),
            );
        } else {
            header = header.child(
                Button::new("unpack-scan-primary")
                    .small()
                    .primary()
                    .label("Scan")
                    .disabled(!can_scan)
                    .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Look, cx))),
            );
        }
        header
    }

    fn unpack_header_progress(
        &self,
        header: Div,
        p: &Arc<Progress>,
        start: Instant,
        window: &mut Window,
    ) -> Div {
        window.request_animation_frame();
        let paused = p.paused.load(Relaxed);
        let done = p.done.load(Relaxed);
        let total = p.total.load(Relaxed);
        let counts = format!("{} / {}", number(done), number(total));
        let mut status = if !p.verb.is_empty() {
            format!("{} · {counts}", p.verb)
        } else {
            format!("Checking · {counts}")
        };
        if paused {
            status = format!("Paused · {counts}");
        } else if let Some(at) = p.writing.get() {
            let bytes = p.bytes.load(Relaxed);
            let rate = (bytes as f64 / at.elapsed().as_secs_f64().max(0.01)) as u64;
            let verb = if p.verb.is_empty() { "Writing" } else { p.verb };
            status = if rate > 0 {
                format!("{verb} · {counts} · {}/s", size(rate))
            } else {
                format!("{verb} · {counts}")
            };
            if let Some(seconds) = p.size.load(Relaxed).saturating_sub(bytes).checked_div(rate) {
                status.push_str(&format!(" · {} s left", number(seconds as usize)));
            }
        } else if total == 0 {
            status = format!("Opening · {} s", start.elapsed().as_secs());
        }
        let pause = p.clone();
        let cancel = p.clone();
        header
            .child(label(status))
            .when(p.verb.is_empty(), |h| {
                h.child(
                    Button::new("unpack-pause")
                        .label(if paused { "Resume" } else { "Pause" })
                        .small()
                        .on_click(move |_, _, _| {
                            pause.paused.fetch_xor(true, Relaxed);
                        }),
                )
            })
            .child(
                Button::new("unpack-cancel")
                    .label("Cancel")
                    .small()
                    .on_click(move |_, _, _| cancel.cancel.store(true, Relaxed)),
            )
    }

    fn unpack_header_whole_game(&self, mut header: Div, can_scan: bool, cx: &Context<Self>) -> Div {
        let summary = &self.unpack.summary;
        let pending = summary.missing.len() + summary.different.len();
        let all = &summary.tree.folders[0];
        let action = if all.count == 0 {
            "No matches".to_owned()
        } else if pending == 0 {
            "Up to date".to_owned()
        } else {
            format!(
                "Unpack {} {} · {}",
                number(pending),
                if pending == 1 { "file" } else { "files" },
                size(summary.bytes)
            )
        };
        if let Some(n) = summary.written {
            header = header.child(muted(format!("{} written", number(n))));
        }
        let desktop = cx.entity();
        let rewrite = format!(
            "Rewrite all {} files · {}",
            number(all.count),
            size(all.bytes)
        );
        let take_all = format!(
            "Take out all {} files · {}",
            number(all.count),
            size(all.bytes)
        );
        header
            .child(
                Button::new("unpack-scan")
                    .small()
                    .label("Scan")
                    .disabled(!can_scan)
                    .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Scan, cx))),
            )
            .child(
                Button::new("unpack-update")
                    .small()
                    .primary()
                    .label(action)
                    .disabled(
                        !can_scan
                            || pending == 0
                            || summary.free.is_some_and(|free| free < summary.added),
                    )
                    .tooltip("Restore missing files and replace files that differ from the game")
                    .on_click(cx.listener(|this, _, _, cx| this.scan_unpack(Mode::Update, cx))),
            )
            .child(
                Button::new("unpack-more")
                    .small()
                    .icon(icon("more"))
                    .disabled(all.count == 0)
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                        let d1 = desktop.clone();
                        let d2 = desktop.clone();
                        menu.item(
                            PopupMenuItem::new(rewrite.clone()).on_click(move |_, _, cx| {
                                d1.update(cx, |this, cx| this.scan_unpack(Mode::Rewrite, cx));
                            }),
                        )
                        .item(
                            PopupMenuItem::new(take_all.clone()).on_click(move |_, _, cx| {
                                d2.update(cx, |this, cx| this.take_out_planned(false, cx));
                            }),
                        )
                    }),
            )
    }

    fn unpack_choices(
        &self,
        title: &'static str,
        index: usize,
        choices: Vec<(String, String)>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let desktop = cx.entity();
        Button::new(title)
            .small()
            .label(title)
            .disabled(self.unpack.progress.is_some())
            .dropdown_caret(true)
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for (name, value) in &choices {
                    let desktop = desktop.clone();
                    let value = value.clone();
                    menu = menu.item(PopupMenuItem::new(name.clone()).on_click(
                        move |_, window, cx| {
                            desktop.update(cx, |this, cx| {
                                this.set_unpack_field(index, value.clone(), window, cx)
                            });
                        },
                    ));
                }
                menu
            })
    }
}

impl Summary {
    fn clone_errors_only_with(&self, extra: &[String]) -> Vec<String> {
        let mut out = self.errors.clone();
        out.extend(extra.iter().cloned());
        out
    }
}
