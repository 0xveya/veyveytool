//! The games and profiles below "Saves" in the sidebar.
use super::*;
use veyveytool_core::sidebar::Group;
use views::{Entry, below};

impl Desktop {
    /// Saves with its games below it, and the profiles of the open one.
    pub(in crate::app) fn saves_group(
        &mut self,
        active: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folded = self.ui.pins.is_rail() || self.ui.pins.is_collapsed(Group::Saves);
        if !folded {
            self.start_saves(cx);
        }
        let saves = Action::Go(Destination::Tab(Tab::Saves));
        let here = active && (folded || self.saves.view.games.is_empty());
        let nav = self.nav("nav-Saves", Tab::Saves.label(), "saves", saves, here, cx);
        let heading = self.foldable(Group::Saves, "games", nav, cx);
        column()
            .gap_0p5()
            .child(heading)
            .when(!folded, |group| {
                group.child(below(false).children(self.sidebar_games(active, cx)))
            })
            .into_any_element()
    }

    fn sidebar_games(&self, active: bool, cx: &Context<Self>) -> Vec<AnyElement> {
        let view = &self.saves.view;
        let mut rows = Vec::new();
        for game in &view.games {
            let open = view.game == Some(game.id);
            // A single profile is all there is to a game.
            let profiles = if open && view.profiles.len() > 1 {
                &view.profiles[..]
            } else {
                &[]
            };
            let mut add = |name: &str, thing: Option<_>, here, show: SavesAction| {
                let entry = Entry {
                    id: format!("{show:?}"),
                    name,
                    nested: thing.is_some(),
                    here: active && here,
                    thing,
                };
                rows.push(self.sidebar_entry(Tab::Saves, entry, Action::Saves(show), cx));
            };
            let here = open && profiles.is_empty();
            add(&game.name, None, here, SavesAction::Game(game.id));
            for profile in profiles {
                let here = view.profile == Some(profile.id);
                let thing = veyveytool_saves::icons::profile(view, profile.id);
                add(&profile.name, thing, here, SavesAction::Profile(profile.id));
            }
        }
        rows
    }
}
