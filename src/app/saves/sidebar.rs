//! The games and profiles below "Saves" in the sidebar.
use super::*;
use veyveytool_core::sidebar::Group;
use views::below;

const ROW: f32 = 30.;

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
            let show = SavesAction::Game(game.id);
            let here = active && open && profiles.is_empty();
            rows.push(self.sidebar_saves_of(&game.name, 0., here, show, cx));
            for profile in profiles {
                let here = active && view.profile == Some(profile.id);
                let show = SavesAction::Profile(profile.id);
                rows.push(self.sidebar_saves_of(&profile.name, 14., here, show, cx));
            }
        }
        rows
    }

    fn sidebar_saves_of(
        &self,
        name: &str,
        inset: f32,
        here: bool,
        show: SavesAction,
        cx: &Context<Self>,
    ) -> AnyElement {
        let accent = self.ui.appearance.accent();
        row()
            .id(SharedString::from(format!("sidebar-{show:?}")))
            .h(dp(ROW))
            .pl(dp(8. + inset))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.bg(rgb(HOVER)))
            .when(here, |row| row.bg(rgb(HOVER)).text_color(rgb(accent)))
            .child(label(name.to_owned()).truncate())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.action(Action::Go(Destination::Tab(Tab::Saves)), window, cx);
                if !here {
                    this.action(Action::Saves(show.clone()), window, cx);
                }
            }))
            .into_any_element()
    }
}
