//! Moving saves by dragging them: in the tree, and between the splits of a run.
use super::{
    runs::{RunRow, pair_for},
    view::ROW,
    *,
};
use gpui::DragMoveEvent;
use veyveytool_saves::{
    meta::Edit,
    tree::{DropAt, DropShown},
};

/// Above the first row.
pub(super) const TOP: f32 = 4.;
/// How close to the end of the list it scrolls, and how far per step.
const EDGE: f32 = 28.;
const STEP: std::time::Duration = std::time::Duration::from_millis(16);
/// How long a closed folder waits before it opens.
const OPENS: std::time::Duration = std::time::Duration::from_millis(600);

/// What's being dragged.
#[derive(Clone)]
pub(in crate::app) struct Dragged {
    pub(super) what: What,
    pub(super) icon: Option<&'static str>,
    pub(super) label: SharedString,
    /// Where it was grabbed, from the left of its row.
    pub(super) grab: Pixels,
}

#[derive(Clone)]
pub(super) enum What {
    Entries(Rc<[EntryId]>),
    /// A split of the open run.
    Split(String),
    /// A save under this split, with its stored pair so deleted splits are removed cleanly.
    Paired(EntryId, veyveytool_saves::meta::Pair),
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let width = dp(280.);
        lifted()
            .mt(dp(ROW + 12.))
            .ml((self.grab - width + dp(24.)).max(px(0.)))
            .w(width)
            .h(dp(ROW))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .children(self.icon.map(|name| {
                icon(name)
                    .size(dp(16.))
                    .flex_shrink_0()
                    .text_color(MUTED.rgb())
            }))
            .child(label(self.label.clone()).truncate())
    }
}

impl Dragged {
    pub(in crate::app) fn includes(&self, id: EntryId) -> bool {
        match &self.what {
            What::Entries(entries) => entries.contains(&id),
            What::Paired(entry, _) => *entry == id,
            What::Split(_) => false,
        }
    }

    /// The row under the pointer, once it's dragged.
    pub(super) fn carried(&self, grab: Point<Pixels>, cx: &mut App) -> Entity<Self> {
        let carried = Self {
            grab: grab.x,
            ..self.clone()
        };
        cx.new(|_| carried)
    }
}

/// Where it would go now.
pub(super) struct Drop {
    pub(super) at: Option<Target>,
    /// The pointer in the list, whose height is the second.
    pointer: Point<Pixels>,
    height: Pixels,
    /// The closed folder it's over, and since when.
    over: Option<(EntryId, std::time::Instant)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Target {
    Tree(DropAt),
    /// Before the split in this place, shown above this row.
    Split {
        to: usize,
        row: usize,
    },
    /// Under this split, shown on its row.
    Pair {
        split: String,
        row: usize,
    },
}

impl Target {
    /// The line to draw, above which row and how far in, or the row to light.
    pub(super) fn shown(&self) -> DropShown {
        match self {
            Self::Tree(at) => at.shown,
            Self::Split { row, .. } => DropShown::Line {
                row: *row,
                depth: 0,
            },
            Self::Pair { row, .. } => DropShown::Into(*row),
        }
    }
}

/// Where a split goes when it's dropped `y` rows down the list.
pub(super) fn split_target(rows: &[RunRow], dragged: &str, y: f32) -> Option<Target> {
    let is_split = |row: &RunRow| matches!(row, RunRow::Split(key) if !key.is_empty());
    let splits: Vec<_> = (0..rows.len()).filter(|at| is_split(&rows[*at])).collect();
    // Its saves come with a split, so it goes between those of two.
    let end = (rows.iter())
        .position(|row| matches!(row, RunRow::Split(key) if key.is_empty()))
        .unwrap_or(rows.len());
    let edges = splits.iter().copied().chain([end]).collect::<Vec<_>>();
    let near = |row: usize| (row as f32 - y).abs();
    let to = (0..edges.len()).min_by(|a, b| near(edges[*a]).total_cmp(&near(edges[*b])))?;
    let from = (splits.iter())
        .position(|at| matches!(&rows[*at], RunRow::Split(key) if key == dragged))?;
    // Next to itself is where it is.
    (to != from && to != from + 1).then_some(Target::Split { to, row: edges[to] })
}

/// The split a save goes to when it's dropped `y` rows down the list.
pub(super) fn pair_target(rows: &[RunRow], from: &str, y: f32) -> Option<Target> {
    let over = (y.max(0.) as usize).min(rows.len().checked_sub(1)?);
    let (row, split) = (0..=over).rev().find_map(|at| match &rows[at] {
        RunRow::Split(key) => Some((at, key.clone())),
        RunRow::Save { .. } => None,
    })?;
    (split != from).then_some(Target::Pair { split, row })
}

impl Desktop {
    /// The list for a drag: in the tree, or in the open run.
    fn drag_list(&self) -> Option<UniformListScrollHandle> {
        let run = self.open_run().is_some();
        self.ui
            .lists
            .get(if run { "saves-run" } else { "saves" })
            .cloned()
    }

    pub(super) fn drag_moved(
        &mut self,
        event: &DragMoveEvent<Dragged>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
        if !event.bounds.contains(&event.event.position) {
            // Let go here, nothing happens.
            if self.saves.drop.take().is_some() {
                cx.notify();
            }
            return;
        }
        let started = self.saves.drop.is_none();
        let over = self.saves.drop.take().and_then(|drop| drop.over);
        self.saves.drop = Some(Drop {
            at: None,
            pointer: event.event.position - event.bounds.origin,
            height: event.bounds.size.height,
            over,
        });
        let dragged = event.drag(cx).clone();
        self.aim(&dragged, cx);
        if started {
            self.watch_drag(dragged, window, cx);
        }
    }

    /// Work out where it would go from where the pointer is.
    fn aim(&mut self, dragged: &Dragged, cx: &mut Context<Self>) {
        let offset =
            (self.drag_list()).map_or(px(0.), |list| list.0.borrow().base_handle.offset().y);
        let Some(drop) = &self.saves.drop else {
            return;
        };
        let y = (drop.pointer.y - offset - dp(TOP)) / dp(ROW);
        let view = self.saves.view.clone();
        let at = match &dragged.what {
            What::Entries(entries) => {
                let depth = view::depth_at(drop.pointer.x / dp(1.));
                (self.saves.tree.drop_at(&view, entries, y, depth)).map(Target::Tree)
            }
            What::Split(key) => split_target(&self.run_rows(), key, y),
            What::Paired(_, pair) => {
                let from = self
                    .open_run()
                    .and_then(|run| run.split(&pair.split))
                    .map_or("", |split| split.key.as_str());
                pair_target(&self.run_rows(), from, y)
            }
        };
        let closed = match &at {
            Some(Target::Tree(DropAt {
                to: Position::First(Parent::Folder(folder)),
                shown: DropShown::Into(_),
            })) if !self.saves.tree.is_open(*folder) => Some(*folder),
            _ => None,
        };
        if let Some(drop) = &mut self.saves.drop {
            let since = drop.over.filter(|(folder, _)| Some(*folder) == closed);
            drop.over = since.or(closed.map(|folder| (folder, std::time::Instant::now())));
            drop.at = at;
        }
        cx.notify();
    }

    /// While something is dragged over the list, the pointer may rest at its
    /// end, or on a closed folder.
    fn watch_drag(&self, dragged: Dragged, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let goes_on = this.update(cx, |this, cx| {
                    if !cx.has_active_drag() {
                        this.saves.drop = None;
                        cx.notify();
                    }
                    let Some(drop) = &this.saves.drop else {
                        return false;
                    };
                    if let Some((folder, _)) =
                        (drop.over).filter(|(_, since)| since.elapsed() >= OPENS)
                    {
                        let view = this.saves.view.clone();
                        this.saves.tree.toggle(&view, folder);
                        this.aim(&dragged, cx);
                        return true;
                    }
                    let (y, height) = (f32::from(drop.pointer.y), f32::from(drop.height));
                    // The closer to the end, the faster.
                    let by = if y < EDGE {
                        (EDGE - y) / 3.
                    } else if y > height - EDGE {
                        (height - EDGE - y) / 3.
                    } else {
                        return true;
                    };
                    let Some(list) = this.drag_list() else {
                        return true;
                    };
                    let list = list.0.borrow().base_handle.clone();
                    let before = list.offset();
                    let to = (before.y + px(by)).clamp(-list.max_offset().y, px(0.));
                    if to != before.y {
                        list.set_offset(point(before.x, to));
                        this.aim(&dragged, cx);
                    }
                    true
                });
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    pub(super) fn dropped(&mut self, dragged: &Dragged, cx: &mut Context<Self>) {
        let target = self.saves.drop.take().and_then(|drop| drop.at);
        cx.notify();
        match (&dragged.what, target) {
            (What::Entries(entries), Some(Target::Tree(at))) => {
                for entry in entries.iter() {
                    self.saves.tree.marked.remove(entry);
                }
                self.saves
                    .send(veyveytool_saves::Request::Move(entries.to_vec(), at.to));
                // What moved stays in sight.
                if let Position::First(Parent::Folder(folder)) = at.to {
                    self.saves.tree.expanded.insert(folder);
                }
                let view = self.saves.view.clone();
                self.saves.tree.select(&view, entries[0]);
                self.selected_save(cx);
            }
            (What::Split(key), Some(Target::Split { to, .. })) => self.move_split(key, to, cx),
            (What::Paired(save, from), Some(Target::Pair { split, .. })) => {
                let Some(run) = self.open_run() else {
                    return;
                };
                let to = pair_for(run, &split);
                if from == &to {
                    return;
                }
                let edits = [Edit::Pair(from.clone(), false), Edit::Pair(to, true)];
                self.edit_entries(&[*save], &edits);
                self.saves.run_list.follow = Some(*save);
            }
            _ => {}
        }
    }

    /// The line where it would go, over the list.
    pub(super) fn drop_line(&self) -> Option<impl IntoElement + use<>> {
        let target = self.saves.drop.as_ref()?.at.as_ref()?;
        let DropShown::Line { row, depth } = target.shown() else {
            return None;
        };
        let offset = (self.drag_list()?.0.borrow().base_handle.offset()).y;
        Some(
            div()
                .absolute()
                .top(dp(TOP + row as f32 * ROW - 1.) + offset)
                .left(dp(view::indent(depth)))
                .right_4()
                .h(dp(2.))
                .rounded_full()
                .bg(ACCENT.rgb()),
        )
    }

    /// Whether what's dragged would go into this row.
    pub(super) fn is_drop_row(&self, row: usize) -> bool {
        let target = self.saves.drop.as_ref().and_then(|drop| drop.at.as_ref());
        target.is_some_and(|target| target.shown() == DropShown::Into(row))
    }
}

#[cfg(test)]
mod tests {
    use super::{RunRow, Target, pair_target, split_target};

    fn split(key: &str) -> RunRow {
        RunRow::Split(key.into())
    }

    #[test]
    fn splits_go_between_splits() {
        let rows = [split("a"), split("b"), split("c"), split("")];
        let at = |key, y| match split_target(&rows, key, y) {
            Some(Target::Split { to, row }) => Some((to, row)),
            _ => None,
        };
        assert_eq!(at("c", 0.2), Some((0, 0)));
        assert_eq!(at("c", 0.9), Some((1, 1)));
        // Where it is already.
        assert_eq!(at("a", 0.4), None);
        assert_eq!(at("a", 1.2), None);
        assert_eq!(at("a", 1.8), Some((2, 2)));
        // Never among the saves without a split.
        assert_eq!(at("a", 9.), Some((3, 3)));
        assert_eq!(at("gone", 0.), None);
    }

    #[test]
    fn saves_go_to_the_split_they_are_over() {
        let rows = [split("a"), split("b"), split("")];
        let at = |from, y| match pair_target(&rows, from, y) {
            Some(Target::Pair { split, row }) => Some((split, row)),
            _ => None,
        };
        assert_eq!(at("a", 1.5), Some(("b".into(), 1)));
        assert_eq!(at("a", 0.5), None);
        assert_eq!(at("a", 7.), Some((String::new(), 2)));
        assert!(pair_target(&[], "a", 0.).is_none());
    }
}
