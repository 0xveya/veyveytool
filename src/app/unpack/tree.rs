//! Folder totals are built during the scan. Expanding a folder only adds
//! its immediate children, even when it contains thousands of descendants.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use veyveytool_unpacker::compare::State;

#[derive(Default)]
pub(super) struct Folder {
    pub children: BTreeMap<String, usize>,
    pub files: Vec<(PathBuf, State, u64)>,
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

pub(super) struct Tree(pub Vec<Folder>);

impl Default for Tree {
    fn default() -> Self {
        Self(vec![Folder::default()])
    }
}

impl Tree {
    pub fn insert(&mut self, path: PathBuf, state: State, bytes: u64) {
        let mut parent = 0;
        self.0[parent].add(state, bytes);
        for part in path.parent().unwrap_or(Path::new("")).iter() {
            let name = part.to_string_lossy();
            let id = self.0.len();
            let folder = &mut self.0[parent];
            parent = if let Some(&child) = folder.children.get(name.as_ref()) {
                child
            } else {
                let path = format!("{}{name}/", folder.path);
                folder.children.insert(name.into_owned(), id);
                self.0.push(Folder {
                    path,
                    ..Default::default()
                });
                id
            };
            self.0[parent].add(state, bytes);
        }
        self.0[parent].files.push((path, state, bytes));
    }
}

#[derive(Clone, Copy)]
pub(super) enum Line {
    Folder(usize),
    File(usize, usize),
}

#[derive(Default)]
pub(super) struct Rows {
    open: std::collections::HashSet<usize>,
    // A single span covers all direct files, independent of their count.
    spans: Vec<(usize, Line)>,
    pub len: usize,
}

impl Rows {
    pub fn new(tree: &Tree) -> Self {
        let mut rows = Self::default();
        rows.append(tree, 0);
        rows
    }

    pub fn expanded(&self, id: usize) -> bool {
        self.open.contains(&id)
    }

    pub fn toggle(&mut self, tree: &Tree, id: usize) {
        if !self.open.remove(&id) {
            self.open.insert(id);
        }
        self.spans.clear();
        self.len = 0;
        self.append(tree, 0);
    }

    fn append(&mut self, tree: &Tree, id: usize) {
        let folder = &tree.0[id];
        for &child in folder.children.values() {
            self.spans.push((self.len, Line::Folder(child)));
            self.len += 1;
            if self.expanded(child) {
                self.append(tree, child);
            }
        }
        if !folder.files.is_empty() {
            self.spans.push((self.len, Line::File(id, 0)));
            self.len += folder.files.len();
        }
    }

    pub fn at(&self, index: usize) -> Line {
        let (start, line) =
            self.spans[self.spans.partition_point(|(start, _)| *start <= index) - 1];
        match line {
            Line::Folder(_) => line,
            Line::File(id, _) => Line::File(id, index - start),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expanding_keeps_sibling_offsets_and_subtree_totals() {
        let mut tree = Tree::default();
        tree.insert("a/b/x".into(), State::Different, 3);
        tree.insert("a/y".into(), State::Missing, 4);
        tree.insert("a/z".into(), State::Same, 5);
        tree.insert("c/t".into(), State::Same, 1);
        let a = &tree.0[1];
        assert_eq!((a.count, a.missing, a.different, a.bytes), (3, 1, 1, 12));
        let mut rows = Rows::new(&tree);
        assert_eq!(rows.len, 2);
        rows.toggle(&tree, 1);
        rows.toggle(&tree, 2);
        assert!(matches!(rows.at(2), Line::File(2, 0)));
        assert!(matches!(rows.at(4), Line::File(1, 1)));
        assert!(matches!(rows.at(5), Line::Folder(3)));
        rows.toggle(&tree, 1);
        assert!(matches!(rows.at(1), Line::Folder(3)));
    }
}
