//! What's selected, marked and open in the tree, with bawa's navigation.
use crate::{View, filter::Filter, keys::Command, view::Node};
use bawa_core::{EntryId, Parent, Position};
use std::collections::HashSet;

/// Where something dragged over the tree would go, and how to show that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropAt {
    pub to: Position,
    pub shown: DropShown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DropShown {
    /// Into the folder in this row.
    Into(usize),
    /// Between the rows, above this one, which may be one past the last.
    Line { row: usize, depth: usize },
}

#[derive(Default)]
pub struct Tree {
    pub selected: Option<EntryId>,
    pub marked: HashSet<EntryId>,
    pub expanded: HashSet<EntryId>,
    /// Only what matches is shown, with the folders it's in.
    filter: Filter,
    /// How many saves match.
    pub matches: usize,
    /// Indices of the shown nodes in [`View::nodes`].
    pub rows: Vec<usize>,
    /// The id of each row, to find a neighbour when the selected one is gone.
    ids: Vec<EntryId>,
}

impl Tree {
    /// Bring the tree up to date with `view`. A profile shown for the first
    /// time starts on its active save.
    pub fn sync(&mut self, view: &View) {
        if self.ids.is_empty() && self.selected.is_none() {
            self.selected = view.active_save;
        }
        self.marked.retain(|id| view.position(*id).is_some());
        self.expanded
            .retain(|id| view.node(*id).is_some_and(|node| node.is_folder));
        if let Some(selected) = self.selected {
            match view.position(selected) {
                Some(index) => {
                    self.reveal(view, index);
                }
                None => self.selected = self.nearest(selected, view),
            }
        }
        self.list(view);
        self.select_match(view);
    }

    pub fn filter(&mut self, view: &View, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
            if let Some(index) = self.selected.and_then(|id| view.position(id)) {
                self.reveal(view, index);
            }
            self.list(view);
            self.select_match(view);
        }
    }

    pub fn is_filtered(&self) -> bool {
        !self.filter.is_empty()
    }

    /// Nothing that isn't shown stays selected.
    fn select_match(&mut self, view: &View) {
        if self.selected.is_none() || (self.is_filtered() && self.row().is_none()) {
            let save = (self.rows.iter()).position(|index| !view.nodes[*index].is_folder);
            let row = save.filter(|_| self.is_filtered()).unwrap_or(0);
            self.selected = self.ids.get(row).copied();
        }
    }

    pub fn select(&mut self, view: &View, id: EntryId) {
        if let Some(index) = view.position(id) {
            self.selected = Some(id);
            if self.reveal(view, index) {
                self.list(view);
            }
        }
    }

    /// Whether the contents of a folder are shown.
    pub fn is_open(&self, id: EntryId) -> bool {
        self.is_filtered() || self.expanded.contains(&id)
    }

    pub fn toggle(&mut self, view: &View, id: EntryId) {
        if self.is_filtered() {
            return;
        }
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        // Closing a folder around the selection selects the folder.
        if let Some(selected) = self.selected
            && let (Some(folder), Some(index)) = (view.position(id), view.position(selected))
            && index > folder
            && index < view.nodes[folder].end
            && !self.expanded.contains(&id)
        {
            self.selected = Some(id);
        }
        self.list(view);
    }

    fn reveal(&mut self, view: &View, index: usize) -> bool {
        let mut changed = false;
        let mut parent = view.nodes[index].parent;
        while let Some(index) = parent {
            if self.expanded.insert(view.nodes[index].id) {
                changed = true;
            }
            parent = view.nodes[index].parent;
        }
        changed
    }

    fn list(&mut self, view: &View) {
        self.rows.clear();
        if self.is_filtered() {
            self.list_matches(view);
            return;
        }
        let mut index = 0;
        while let Some(node) = view.nodes.get(index) {
            self.rows.push(index);
            index = if node.is_folder && !self.expanded.contains(&node.id) {
                node.end
            } else {
                index + 1
            };
        }
        self.ids.clear();
        self.ids
            .extend(self.rows.iter().map(|index| view.nodes[*index].id));
    }

    fn list_matches(&mut self, view: &View) {
        let matches = self.filter.saves(view);
        self.matches = matches.len();
        for save in matches {
            // The folders that aren't listed yet, from the top.
            let last = self.rows.last().copied();
            let start = self.rows.len();
            self.rows.push(save);
            let mut parent = view.nodes[save].parent;
            while let Some(folder) = parent.filter(|folder| last.is_none_or(|last| *folder > last))
            {
                self.rows.push(folder);
                parent = view.nodes[folder].parent;
            }
            self.rows[start..].reverse();
        }
        self.ids.clear();
        self.ids
            .extend(self.rows.iter().map(|index| view.nodes[*index].id));
    }

    /// The remaining row nearest to where `id` was, before it if possible.
    fn nearest(&self, id: EntryId, view: &View) -> Option<EntryId> {
        let row = self.ids.iter().position(|row| *row == id)?;
        let (before, after) = (&self.ids[..row], &self.ids[row + 1..]);
        (before.iter().rev())
            .chain(after)
            .find(|id| view.position(**id).is_some())
            .copied()
    }

    /// The row of the selection.
    pub fn row(&self) -> Option<usize> {
        let selected = self.selected?;
        self.ids.iter().position(|id| *id == selected)
    }

    pub fn node<'a>(&self, view: &'a View) -> Option<&'a Node> {
        view.node(self.selected?)
    }

    /// [`navigate`](Self::navigate) with a count typed before it, which stops
    /// at the ends where a single step goes around. `false` if the command has
    /// no use for one.
    pub fn navigate_by(&mut self, view: &View, command: Command, count: usize) -> bool {
        let Some(last) = self.ids.len().checked_sub(1) else {
            return false;
        };
        let row = self.row();
        let to = match command {
            Command::OnDown => row.map_or(count - 1, |row| row + count).min(last),
            Command::OnUp => (row.unwrap_or(last + 1)).saturating_sub(count),
            Command::SelectFirst | Command::SelectLast => (count - 1).min(last),
            Command::MarkEntry => {
                let Some(row) = row else {
                    return false;
                };
                let end = row.saturating_add(count).min(last + 1);
                // All of them do what the first one would.
                let mark = !self.marked.contains(&self.ids[row]);
                for id in &self.ids[row..end] {
                    if mark {
                        self.marked.insert(*id);
                    } else {
                        self.marked.remove(id);
                    }
                }
                end.min(last)
            }
            Command::DownDirectory | Command::UpDirectory | Command::JumpToParent => {
                for _ in 0..count {
                    let before = (self.selected, self.row());
                    self.navigate(view, command);
                    let went_on = match command {
                        Command::DownDirectory => self.row() > before.1,
                        _ => self.row() < before.1,
                    };
                    if !went_on {
                        self.selected = before.0;
                        break;
                    }
                }
                return true;
            }
            _ => return false,
        };
        self.selected = Some(self.ids[to]);
        true
    }

    /// The selected entry and those shown below it, `count` in all.
    pub fn from_selected(&self, count: usize) -> Vec<EntryId> {
        let below = self.row().map_or(&[][..], |row| &self.ids[row..]);
        below.iter().take(count).copied().collect()
    }

    /// Runs a command that only moves around; `false` if it's another kind.
    pub fn navigate(&mut self, view: &View, command: Command) -> bool {
        let row = self.row();
        let last = self.ids.len().saturating_sub(1);
        let to = |row: usize| self.ids.get(row).copied();
        let folder = |rows: &mut dyn Iterator<Item = usize>| {
            let mut folders = rows.filter(|row| view.nodes[self.rows[*row]].is_folder);
            folders.next().and_then(to)
        };
        let count = self.ids.len();
        let at = row.unwrap_or(0).min(count);
        let mut list_changed = false;
        let select = match command {
            // Every folder is open, and those without a match aren't there.
            Command::OnLeft | Command::JumpToParent if self.is_filtered() => (self.node(view))
                .and_then(|node| node.parent)
                .map(|index| view.nodes[index].id),
            Command::DownDirectory if self.is_filtered() => {
                folder(&mut ((at + 1).min(count)..count).chain(0..at))
            }
            Command::UpDirectory if self.is_filtered() => {
                folder(&mut (0..at).rev().chain((at..count).rev()))
            }
            Command::OnRight | Command::OpenAllFolds | Command::CloseAllFolds
                if self.is_filtered() =>
            {
                None
            }
            Command::OnDown => to(row.map_or(0, |row| if row == last { 0 } else { row + 1 })),
            Command::OnUp => to(row.map_or(last, |row| row.checked_sub(1).unwrap_or(last))),
            Command::SelectFirst => to(0),
            Command::SelectLast => to(last),
            Command::OnLeft => {
                let Some(node) = self.node(view) else {
                    return true;
                };
                let folder = if self.expanded.contains(&node.id) {
                    Some(node.id)
                } else {
                    node.parent.map(|index| view.nodes[index].id)
                };
                if let Some(folder) = folder {
                    list_changed = self.expanded.remove(&folder);
                }
                folder
            }
            Command::OnRight => {
                if let Some(node) = self.node(view).filter(|node| node.is_folder) {
                    let id = node.id;
                    list_changed = self.expanded.insert(id);
                }
                None
            }
            Command::JumpToParent => self
                .node(view)
                .and_then(|node| node.parent)
                .map(|index| view.nodes[index].id),
            Command::DownDirectory => self.folder_below(view),
            Command::UpDirectory => self.folder_above(view),
            Command::OpenAllFolds => {
                let before = self.expanded.len();
                self.expanded
                    .extend(view.nodes.iter().filter(|n| n.is_folder).map(|n| n.id));
                list_changed = self.expanded.len() != before;
                None
            }
            Command::CloseAllFolds => {
                list_changed = !self.expanded.is_empty();
                self.expanded.clear();
                self.selected.and_then(|id| {
                    let mut index = view.position(id)?;
                    while let Some(parent) = view.nodes[index].parent {
                        index = parent;
                    }
                    Some(view.nodes[index].id)
                })
            }
            Command::Reset => {
                self.marked.clear();
                None
            }
            Command::MarkEntry => {
                if let Some(id) = self.selected {
                    if !self.marked.remove(&id) {
                        self.marked.insert(id);
                    }
                    return self.navigate(view, Command::OnDown);
                }
                None
            }
            _ => return false,
        };
        if select.is_some() {
            self.selected = select;
        }
        if list_changed {
            self.list(view);
        }
        true
    }

    /// The folder after the selection among its siblings and those of the
    /// folders it's in, else the first top-level folder.
    fn folder_below(&self, view: &View) -> Option<EntryId> {
        let index = view.position(self.selected?)?;
        let found = (view.nodes[index].end..view.nodes.len()).find(|next| {
            let node = &view.nodes[*next];
            node.is_folder && self.is_shown_beside(view, index, *next)
        });
        found
            .or_else(|| view.nodes.iter().position(|n| n.is_folder && n.depth == 0))
            .map(|index| view.nodes[index].id)
    }

    fn folder_above(&self, view: &View) -> Option<EntryId> {
        let index = view.position(self.selected?)?;
        let found = (0..index).rev().find(|before| {
            let node = &view.nodes[*before];
            node.is_folder && (node.end > index || self.is_shown_beside(view, index, *before))
        });
        found
            .or_else(|| view.nodes.iter().rposition(|n| n.is_folder && n.depth == 0))
            .map(|index| view.nodes[index].id)
    }

    /// Whether `other` is a sibling of `index`, or of a folder `index` is in.
    fn is_shown_beside(&self, view: &View, index: usize, other: usize) -> bool {
        let parent = view.nodes[other].parent;
        let mut next = Some(index);
        while let Some(at) = next {
            if view.nodes[at].parent == parent {
                return true;
            }
            next = view.nodes[at].parent;
        }
        false
    }

    /// The marked entries, or the selected one if none is marked.
    pub fn targets(&self, view: &View) -> Vec<EntryId> {
        let marked = self.marked(view);
        if marked.is_empty() {
            return self.selected.into_iter().collect();
        }
        marked
    }

    /// The marked entries, from top to bottom, and only those a filter shows.
    pub fn marked(&self, view: &View) -> Vec<EntryId> {
        if self.marked.is_empty() {
            return Vec::new();
        }
        if self.is_filtered() {
            let shown = self.ids.iter().filter(|id| self.marked.contains(id));
            return shown.copied().collect();
        }
        let mut marked: Vec<_> = (self.marked.iter())
            .filter_map(|id| Some((view.position(*id)?, *id)))
            .collect();
        marked.sort_unstable_by_key(|(position, _)| *position);
        marked.into_iter().map(|(_, id)| id).collect()
    }

    /// Where new entries go: the selected folder, the selected save's folder,
    /// or the top level.
    pub fn context(&self, view: &View, top_level: bool) -> Option<Parent> {
        let top = Parent::Profile(view.profile?);
        let Some(node) = self.node(view).filter(|_| !top_level) else {
            return Some(top);
        };
        Some(if node.is_folder {
            Parent::Folder(node.id)
        } else {
            node.parent
                .map_or(top, |index| Parent::Folder(view.nodes[index].id))
        })
    }

    /// Where the marked entries go: into the selected folder, or after the
    /// selected save, or after its top-level folder.
    pub fn destination(&self, view: &View, top_level: bool) -> Option<Position> {
        let mut index = view.position(self.selected?)?;
        if top_level {
            while let Some(parent) = view.nodes[index].parent {
                index = parent;
            }
            return Some(Position::After(view.nodes[index].id));
        }
        let node = &view.nodes[index];
        Some(if node.is_folder {
            Position::First(Parent::Folder(node.id))
        } else {
            Position::After(node.id)
        })
    }

    /// Where `dragged` goes when it's dropped `y` rows down the tree, at the
    /// indentation of `depth`: next to a row, or into a folder. `None` if it
    /// can't go there, as a folder can't go into itself.
    pub fn drop_at(&self, view: &View, dragged: &[EntryId], y: f32, depth: f32) -> Option<DropAt> {
        let row = y.max(0.) as usize;
        let Some(&index) = self.rows.get(row) else {
            return Some(DropAt {
                to: Position::Last(Parent::Profile(view.profile?)),
                shown: DropShown::Line {
                    row: self.rows.len(),
                    depth: 0,
                },
            });
        };
        let node = &view.nodes[index];
        let part = y.max(0.) - row as f32;
        // A folder takes most of its row for what goes into it.
        let edge = if node.is_folder { 0.25 } else { 0.5 };
        let line = |row, depth| DropShown::Line { row, depth };
        // The entry it'll be next to, or the folder it'll be in.
        let (mut at, to, shown);
        if part < edge {
            at = index;
            to = Position::Before(node.id);
            shown = line(row, node.depth);
        } else if node.is_folder && self.is_open(node.id) && part >= 1. - edge {
            at = index;
            to = Position::First(Parent::Folder(node.id));
            shown = line(row + 1, node.depth + 1);
        } else if node.is_folder && part < 1. - edge {
            at = index;
            to = Position::First(Parent::Folder(node.id));
            shown = DropShown::Into(row);
        } else {
            // Below the last entry of a folder, the pointer says how far out.
            at = index;
            while let Some(parent) = view.nodes[at].parent
                && view.nodes[parent].end == view.nodes[at].end
                && depth < view.nodes[at].depth as f32
            {
                at = parent;
            }
            to = Position::After(view.nodes[at].id);
            shown = line(row + 1, view.nodes[at].depth);
        }
        loop {
            if dragged.contains(&view.nodes[at].id) {
                return None;
            }
            match view.nodes[at].parent {
                Some(parent) => at = parent,
                None => return Some(DropAt { to, shown }),
            }
        }
    }

    /// One step up or down among the siblings, wrapping around, or as many as
    /// the count says without that.
    pub fn shift(
        &self,
        view: &View,
        up: bool,
        count: Option<usize>,
    ) -> Option<(EntryId, Position)> {
        // The neighbours may not be shown.
        if self.is_filtered() {
            return None;
        }
        let index = view.position(self.selected?)?;
        let parent = view.nodes[index].parent;
        let (mut siblings, mut next) = (Vec::new(), parent.map_or(0, |p| p + 1));
        let end = parent.map_or(view.nodes.len(), |p| view.nodes[p].end);
        while next < end {
            siblings.push(next);
            next = view.nodes[next].end;
        }
        let at = siblings.iter().position(|sibling| *sibling == index)?;
        let id = |at: usize| view.nodes[siblings[at]].id;
        let last = siblings.len() - 1;
        if last == 0 {
            return None;
        }
        if let Some(count) = count {
            let to = if up {
                at.saturating_sub(count)
            } else {
                at.saturating_add(count).min(last)
            };
            let to = match to {
                to if to < at => Position::Before(id(to)),
                to if to > at => Position::After(id(to)),
                _ => return None,
            };
            return Some((view.nodes[index].id, to));
        }
        let to = match (up, at) {
            (true, 0) => Position::After(id(last)),
            (true, at) => Position::Before(id(at - 1)),
            (false, at) if at == last => Position::Before(id(0)),
            (false, at) => Position::After(id(at + 1)),
        };
        Some((view.nodes[index].id, to))
    }

    /// The next shown entry whose name contains `pattern`; an uppercase letter
    /// in it makes the search case-sensitive.
    pub fn search(
        &self,
        view: &View,
        pattern: &str,
        from: Option<EntryId>,
        backward: bool,
    ) -> Option<EntryId> {
        if pattern.is_empty() {
            return None;
        }
        let exact = pattern.chars().any(char::is_uppercase);
        let matches = |row: &usize| {
            let name = &view.nodes[self.rows[*row]].name;
            if exact {
                name.contains(pattern)
            } else {
                name.to_lowercase().contains(pattern)
            }
        };
        let count = self.rows.len();
        let start = from.and_then(|id| self.ids.iter().position(|row| *row == id));
        let row = if backward {
            let start = start.unwrap_or(count);
            (0..start).rev().chain((start..count).rev()).find(matches)
        } else {
            let start = start.map_or(0, |row| row + 1);
            (start..count).chain(0..start).find(matches)
        };
        row.map(|row| self.ids[row])
    }
}
