//! Folder, file, and lazily expanded nested container tree for the Unpack tab.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use veyveytool_unpacker::compare::State;
use veyveytool_unpacker::repack::{ContainerEntry, FileKind, classify_path, is_container_name};

/// One file inside a folder of [`Tree`].
#[derive(Clone, Debug)]
pub(super) struct FileItem {
    pub path: PathBuf,
    /// Normalized `/`-prefixed key for container expansion, selection, and filtering.
    pub key: String,
    pub state: State,
    pub bytes: u64,
    pub kind: FileKind,
    pub expandable: bool,
}

#[derive(Default)]
pub(super) struct Folder {
    pub children: BTreeMap<String, usize>,
    pub files: Vec<FileItem>,
    pub path: String,
    pub count: usize,
    pub missing: usize,
    pub different: usize,
    pub bytes: u64,
}

impl Folder {
    fn add(&mut self, state: State, bytes: u64) {
        self.count += 1;
        self.bytes += bytes;
        self.missing += usize::from(state == State::Missing);
        self.different += usize::from(state == State::Different);
    }
}

pub(super) struct Tree {
    pub folders: Vec<Folder>,
    pub kind_totals: [(usize, u64); 8],
}

impl Default for Tree {
    fn default() -> Self {
        Self {
            folders: vec![Folder::default()],
            kind_totals: [(0, 0); 8],
        }
    }
}

impl Tree {
    pub fn insert(&mut self, path: PathBuf, state: State, bytes: u64) {
        let key = format!("/{}", path.to_string_lossy().replace('\\', "/"));
        let kind = classify_path(&key);
        let kind_idx = kind_index(kind);
        self.kind_totals[kind_idx].0 += 1;
        self.kind_totals[kind_idx].1 += bytes;
        let expandable = is_container_name(&key);

        let mut parent = 0;
        self.folders[parent].add(state, bytes);
        for part in path.parent().unwrap_or(Path::new("")).iter() {
            let name = part.to_string_lossy();
            let id = self.folders.len();
            let folder = &mut self.folders[parent];
            parent = if let Some(&child) = folder.children.get(name.as_ref()) {
                child
            } else {
                let folder_path = format!("{}{name}/", folder.path);
                folder.children.insert(name.into_owned(), id);
                self.folders.push(Folder {
                    path: folder_path,
                    ..Default::default()
                });
                id
            };
            self.folders[parent].add(state, bytes);
        }
        self.folders[parent].files.push(FileItem {
            path,
            key,
            state,
            bytes,
            kind,
            expandable,
        });
    }

    pub fn sort(&mut self) {
        for folder in &mut self.folders {
            folder.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        }
    }

    /// Every file under `folder_id` that passes `filter`.
    pub fn matching<'a>(&'a self, folder_id: usize, filter: &Filter, out: &mut Vec<&'a FileItem>) {
        let folder = &self.folders[folder_id];
        for &child in folder.children.values() {
            self.matching(child, filter, out);
        }
        out.extend(folder.files.iter().filter(|file| filter.matches(file)));
    }

    /// The folders in which every file that passes `filter` is in `ticked`.
    pub fn full_folders(&self, filter: &Filter, ticked: &HashSet<&str>) -> HashSet<usize> {
        fn walk(
            tree: &Tree,
            id: usize,
            filter: &Filter,
            ticked: &HashSet<&str>,
            full: &mut HashSet<usize>,
        ) -> (bool, bool) {
            let (mut any, mut all) = (false, true);
            for &child in tree.folders[id].children.values() {
                let inner = walk(tree, child, filter, ticked, full);
                any |= inner.0;
                all &= inner.1;
            }
            for file in tree.folders[id].files.iter().filter(|f| filter.matches(f)) {
                any = true;
                all &= ticked.contains(file.key.as_str());
            }
            if any && all {
                full.insert(id);
            }
            (any, all)
        }
        let mut full = HashSet::new();
        if !ticked.is_empty() {
            walk(self, 0, filter, ticked, &mut full);
        }
        full
    }
}

pub(super) fn kind_index(kind: FileKind) -> usize {
    match kind {
        FileKind::Textures => 0,
        FileKind::Scripts => 1,
        FileKind::Text => 2,
        FileKind::Params => 3,
        FileKind::Animations => 4,
        FileKind::Models => 5,
        FileKind::Maps => 6,
        FileKind::Other => 7,
    }
}

/// Identifies either a top-level file container (`chain.is_empty()`) or a nested container inside it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct ContainerKey {
    pub file_key: String,
    pub chain: Vec<usize>,
}

/// Lazy load state of one expanded container.
#[derive(Clone, Debug)]
pub(super) enum ContainerState {
    Loading,
    Loaded(Vec<ContainerEntry>),
    Failed(String),
}

/// One visible row in the virtualized tree list.
#[derive(Clone, Debug)]
pub(super) enum Row {
    Folder {
        id: usize,
        depth: usize,
        matched_count: usize,
        matched_bytes: u64,
        expanded: bool,
    },
    File {
        folder_id: usize,
        offset: usize,
        depth: usize,
    },
    Entry {
        parent: ContainerKey,
        index: usize,
        depth: usize,
    },
    ContainerNote {
        depth: usize,
        text: String,
        error: bool,
    },
}

/// Visible row list rebuilt when folders/containers expand or filters change.
#[derive(Default)]
pub(super) struct Rows {
    pub open_folders: HashSet<usize>,
    pub open_containers: HashSet<ContainerKey>,
    pub rows: Vec<Row>,
}

impl Rows {
    pub fn new(tree: &Tree) -> Self {
        let mut me = Self::default();
        // Auto-expand root single-file or small top folders.
        if tree.folders[0].children.len() == 1
            && tree.folders[0].files.is_empty()
            && let Some(&only) = tree.folders[0].children.values().next()
        {
            me.open_folders.insert(only);
        }
        me.rebuild(tree, &Filter::default(), &HashMap::new());
        me
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn toggle_folder(
        &mut self,
        tree: &Tree,
        id: usize,
        filter: &Filter,
        containers: &HashMap<ContainerKey, ContainerState>,
    ) {
        if !self.open_folders.remove(&id) {
            self.open_folders.insert(id);
        }
        self.rebuild(tree, filter, containers);
    }

    pub fn toggle_container(
        &mut self,
        tree: &Tree,
        key: ContainerKey,
        filter: &Filter,
        containers: &HashMap<ContainerKey, ContainerState>,
    ) -> bool {
        let opened = if self.open_containers.remove(&key) {
            false
        } else {
            self.open_containers.insert(key);
            true
        };
        self.rebuild(tree, filter, containers);
        opened
    }

    pub fn rebuild(
        &mut self,
        tree: &Tree,
        filter: &Filter,
        containers: &HashMap<ContainerKey, ContainerState>,
    ) {
        self.rows.clear();
        let mut stats = vec![(0usize, 0u64); tree.folders.len()];
        if filter.is_on() {
            compute_filtered_stats(tree, 0, filter, &mut stats);
        } else {
            for (i, f) in tree.folders.iter().enumerate() {
                stats[i] = (f.count, f.bytes);
            }
        }
        self.append_folder(tree, 0, 0, filter, &stats, containers);
    }

    fn append_folder(
        &mut self,
        tree: &Tree,
        id: usize,
        depth: usize,
        filter: &Filter,
        stats: &[(usize, u64)],
        containers: &HashMap<ContainerKey, ContainerState>,
    ) {
        let folder = &tree.folders[id];
        for &child in folder.children.values() {
            let (mc, mb) = stats[child];
            if mc == 0 {
                continue;
            }
            let expanded = self.open_folders.contains(&child) || (filter.searching() && mc <= 64);
            self.rows.push(Row::Folder {
                id: child,
                depth,
                matched_count: mc,
                matched_bytes: mb,
                expanded,
            });
            if expanded {
                self.append_folder(tree, child, depth + 1, filter, stats, containers);
            }
        }
        for (offset, file) in folder.files.iter().enumerate() {
            if !filter.matches(file) {
                continue;
            }
            self.rows.push(Row::File {
                folder_id: id,
                offset,
                depth,
            });
            if file.expandable {
                let key = ContainerKey {
                    file_key: file.key.clone(),
                    chain: Vec::new(),
                };
                if self.open_containers.contains(&key) {
                    self.append_container(&key, depth + 1, containers);
                }
            }
        }
    }

    fn append_container(
        &mut self,
        key: &ContainerKey,
        depth: usize,
        containers: &HashMap<ContainerKey, ContainerState>,
    ) {
        match containers.get(key) {
            None | Some(ContainerState::Loading) => {
                self.rows.push(Row::ContainerNote {
                    depth,
                    text: "Reading…".into(),
                    error: false,
                });
            }
            Some(ContainerState::Failed(err)) => {
                self.rows.push(Row::ContainerNote {
                    depth,
                    text: err.clone(),
                    error: true,
                });
            }
            Some(ContainerState::Loaded(entries)) if entries.is_empty() => {
                self.rows.push(Row::ContainerNote {
                    depth,
                    text: "Empty container".into(),
                    error: false,
                });
            }
            Some(ContainerState::Loaded(entries)) => {
                for (index, entry) in entries.iter().enumerate() {
                    self.rows.push(Row::Entry {
                        parent: key.clone(),
                        index,
                        depth,
                    });
                    if entry.expandable {
                        let mut child_chain = key.chain.clone();
                        child_chain.push(index);
                        let child_key = ContainerKey {
                            file_key: key.file_key.clone(),
                            chain: child_chain,
                        };
                        if self.open_containers.contains(&child_key) {
                            self.append_container(&child_key, depth + 1, containers);
                        }
                    }
                }
            }
        }
    }
}

fn compute_filtered_stats(
    tree: &Tree,
    id: usize,
    filter: &Filter,
    stats: &mut [(usize, u64)],
) -> (usize, u64) {
    let folder = &tree.folders[id];
    let mut count = 0usize;
    let mut bytes = 0u64;
    for &child in folder.children.values() {
        let (cc, cb) = compute_filtered_stats(tree, child, filter, stats);
        count += cc;
        bytes += cb;
    }
    for file in &folder.files {
        if filter.matches(file) {
            count += 1;
            bytes += file.bytes;
        }
    }
    stats[id] = (count, bytes);
    (count, bytes)
}

/// What the kind switches and the search leave of the files.
#[derive(Clone, Debug, Default)]
pub(super) struct Filter {
    kinds: BTreeSet<FileKind>,
    search: Search,
}

#[derive(Clone, Debug, Default)]
enum Search {
    #[default]
    Nothing,
    /// `/chr/*, *.tpf.dcx`
    Patterns(Vec<String>),
    /// Every word is somewhere in the path.
    Words(Vec<String>),
    /// The letters of every word follow each other in the path, with gaps.
    Letters(Vec<String>),
}

impl Filter {
    /// Looks for the words as they are, and only with gaps between their
    /// letters if no file has them: `c4500` isn't meant to find `c3450_div00`.
    pub fn new(tree: &Tree, kinds: &BTreeSet<FileKind>, query: &str) -> Self {
        let query = query.trim();
        let mut filter = Self {
            kinds: kinds.clone(),
            search: Search::Nothing,
        };
        if query.contains(['*', '?', ',']) {
            let patterns = query
                .split(',')
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(|part| {
                    let all = if part.ends_with('/') { "*" } else { "" };
                    veyveytool_unpacker::bhd5::normalize(&format!("{part}{all}"))
                })
                .collect();
            filter.search = Search::Patterns(patterns);
        } else if !query.is_empty() {
            let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
            filter.search = Search::Words(words.clone());
            let found = tree
                .folders
                .iter()
                .any(|folder| folder.files.iter().any(|file| filter.matches(file)));
            if !found {
                filter.search = Search::Letters(words);
            }
        }
        filter
    }

    pub fn is_on(&self) -> bool {
        !self.kinds.is_empty() || self.searching()
    }

    pub fn searching(&self) -> bool {
        !matches!(self.search, Search::Nothing)
    }

    pub fn matches(&self, file: &FileItem) -> bool {
        if !self.kinds.is_empty() && !self.kinds.contains(&file.kind) {
            return false;
        }
        match &self.search {
            Search::Nothing => true,
            Search::Patterns(patterns) => {
                let path = veyveytool_unpacker::bhd5::normalize(&file.key);
                patterns
                    .iter()
                    .any(|pattern| veyveytool_unpacker::glob_match(pattern, &path))
            }
            Search::Words(words) => {
                let path = file.key.to_lowercase();
                words.iter().all(|word| path.contains(word.as_str()))
            }
            Search::Letters(words) => words.iter().all(|word| {
                let mut path = file.key.chars().flat_map(char::to_lowercase);
                word.chars().all(|letter| path.any(|c| c == letter))
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree_filters_by_kind_and_fuzzy_query_and_expands_containers() {
        let mut tree = Tree::default();
        tree.insert("chr/c1000.chrbnd.dcx".into(), State::Same, 100);
        tree.insert("chr/c1000.anibnd.dcx".into(), State::Missing, 200);
        tree.insert("script/aiCommon.luabnd.dcx".into(), State::Same, 50);
        tree.sort();

        assert_eq!(tree.kind_totals[kind_index(FileKind::Models)], (1, 100));
        assert_eq!(tree.kind_totals[kind_index(FileKind::Animations)], (1, 200));
        assert_eq!(tree.kind_totals[kind_index(FileKind::Scripts)], (1, 50));

        let mut rows = Rows::new(&tree);
        assert_eq!(rows.len(), 2); // chr/ and script/

        let mut kinds = BTreeSet::new();
        kinds.insert(FileKind::Scripts);
        rows.rebuild(&tree, &Filter::new(&tree, &kinds, ""), &HashMap::new());
        assert_eq!(rows.len(), 1); // only script/

        // Fuzzy query auto-expands matching folders.
        let search = |query| Filter::new(&tree, &BTreeSet::new(), query);
        rows.rebuild(&tree, &search("c1000 ani"), &HashMap::new());
        assert_eq!(rows.len(), 2); // chr/ + c1000.anibnd.dcx

        // Inline container expansion inserts child rows.
        let key = ContainerKey {
            file_key: "/chr/c1000.chrbnd.dcx".into(),
            chain: Vec::new(),
        };
        let mut containers = HashMap::new();
        containers.insert(
            key.clone(),
            ContainerState::Loaded(vec![ContainerEntry {
                index: 0,
                id: 100,
                name: "c1000.tpf".into(),
                display: "c1000.tpf".into(),
                size: 64,
                kind: FileKind::Textures,
                expandable: true,
                is_texture: false,
            }]),
        );
        rows.open_folders.insert(1);
        rows.open_containers.insert(key);
        rows.rebuild(&tree, &Filter::default(), &containers);
        assert!(rows.rows.iter().any(|r| matches!(r, Row::Entry { .. })));
    }

    #[test]
    fn a_search_is_exact_unless_nothing_has_the_words() {
        let mut tree = Tree::default();
        for path in ["chr/c3450_div00.anibnd.dcx", "chr/c4500.chrbnd.dcx"] {
            tree.insert(path.into(), State::Same, 1);
        }
        let found = |query| {
            let mut files = Vec::new();
            let filter = Filter::new(&tree, &BTreeSet::new(), query);
            tree.matching(0, &filter, &mut files);
            files
                .iter()
                .map(|file| file.key.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(found("C4500"), ["/chr/c4500.chrbnd.dcx"]);
        assert_eq!(found("chrbnd c45"), ["/chr/c4500.chrbnd.dcx"]);
        assert_eq!(found("34div"), ["/chr/c3450_div00.anibnd.dcx"]);
        assert_eq!(found("*.anibnd.dcx"), ["/chr/c3450_div00.anibnd.dcx"]);
        assert_eq!(found("nothing here").len(), 0);
    }

    #[test]
    fn a_folder_is_ticked_when_all_its_shown_files_are() {
        let mut tree = Tree::default();
        for path in ["chr/a.tpf", "chr/b.anibnd", "map/c.tpf"] {
            tree.insert(path.into(), State::Same, 1);
        }
        let id = |name: &str| tree.folders[0].children[name];
        let ticked = HashSet::from(["/chr/a.tpf"]);
        let full = tree.full_folders(&Filter::default(), &ticked);
        assert!(full.is_empty());
        let textures = Filter::new(&tree, &BTreeSet::from([FileKind::Textures]), "");
        let full = tree.full_folders(&textures, &ticked);
        assert_eq!(full, HashSet::from([id("chr")]));
    }
}
