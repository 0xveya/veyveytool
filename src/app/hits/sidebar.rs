//! The runs below "Hits" in the sidebar.
use super::*;
use picker::{PickerAction, game_name};
use std::collections::BTreeSet;
use veyveytool_core::sidebar::Group;
use views::{Entry, below};

/// More runs than this are in the list of all of them.
const RUNS: usize = 8;

impl Desktop {
    /// Hits with its runs below it, under their games if there are several.
    pub(in crate::app) fn hits_group(&self, active: bool, cx: &Context<Self>) -> AnyElement {
        let folded = self.ui.pins.is_rail() || self.ui.pins.is_collapsed(Group::Hits);
        let hits = Action::Go(Destination::Tab(Tab::Hits));
        let here = active && (folded || self.hit_run().is_none());
        let nav = self.nav("nav-Hits", Tab::Hits.label(), "hits", hits, here, cx);
        let heading = self.foldable(Group::Hits, "runs", nav, cx);
        column()
            .gap_0p5()
            .child(heading)
            .when(!folded, |group| {
                group.child(below(false).children(self.sidebar_runs(active, cx)))
            })
            .into_any_element()
    }

    fn sidebar_runs(&self, active: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let open = self.hit_run().map(|run| run.key.as_str());
        let games = self.runs_by_game();
        let one_game = games.len() == 1;
        let show = |run: &Run| HitsAction::Show(run.key.clone());
        let kept = &self.hits.kept;
        let mut rows = Vec::new();
        let mut add = |id: &str, name: &str, nested, here, show, thing| {
            let entry = Entry {
                id: id.to_owned(),
                name,
                nested,
                here: active && here,
                thing,
            };
            rows.push(self.sidebar_entry(Tab::Hits, entry, Action::Hits(show), cx));
        };
        for (id, runs) in games {
            let is_open = runs.iter().any(|run| Some(run.key.as_str()) == open);
            if !one_game {
                let last = (kept.recent.iter())
                    .find_map(|key| runs.iter().find(|run| run.key == *key))
                    .unwrap_or(&runs[0]);
                let game = game_name(id);
                add(&format!("game-{id}"), &game, false, false, show(last), None);
                if !is_open {
                    continue;
                }
            }
            let count = runs.len();
            for run in listed(runs, &kept.starred, &kept.recent, open) {
                let here = Some(run.key.as_str()) == open;
                add(
                    &run.key,
                    &run.name,
                    !one_game,
                    here,
                    show(run),
                    Some(icons::run(&run.key)),
                );
            }
            if count > RUNS {
                let all = HitsAction::Runs(PickerAction::Open);
                add("all", "All runs…", !one_game, false, all, None);
            }
        }
        rows
    }
}

/// The runs worth a place in the sidebar: the open one, favorites and those
/// that were open last. Favorites come first, but nothing moves when another
/// one is opened.
fn listed<'a>(
    runs: Vec<&'a Run>,
    starred: &BTreeSet<String>,
    recent: &[String],
    open: Option<&str>,
) -> Vec<&'a Run> {
    let is_starred = |run: &Run| starred.contains(&run.key);
    let mut best: Vec<_> = runs.iter().enumerate().collect();
    best.sort_by_key(|(_, run)| {
        let opened = recent.iter().position(|key| *key == run.key);
        (
            Some(run.key.as_str()) != open,
            !is_starred(run),
            opened.unwrap_or(usize::MAX),
        )
    });
    best.truncate(RUNS);
    best.sort_by_key(|(at, run)| (!is_starred(run), *at));
    best.into_iter().map(|(_, run)| *run).collect()
}

#[cfg(test)]
mod tests {
    use super::{RUNS, Run, listed};

    #[test]
    fn long_lists_keep_favorites_and_what_was_open_last() {
        let runs: Vec<_> = (0..12).map(|at| Run::new(format!("{at}"), [])).collect();
        let key = |at: usize| runs[at].key.clone();
        let names = |recent: &[String], open: usize| {
            let open = key(open);
            let runs = listed(runs.iter().collect(), &[key(9)].into(), recent, Some(&open));
            runs.iter().map(|run| run.name.clone()).collect::<Vec<_>>()
        };
        let shown = names(&[key(11), key(3)], 10);
        assert_eq!(shown.len(), RUNS);
        assert_eq!(shown[0], "9");
        assert_eq!(shown[1..4], ["0", "1", "2"]);
        assert_eq!(shown[RUNS - 2..], ["10", "11"]);
        // Opening another one of them changes nothing.
        assert_eq!(names(&[key(10), key(11), key(3)], 3), shown);
    }
}
