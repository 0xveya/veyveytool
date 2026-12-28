//! Home as a workspace.
use super::*;

impl Desktop {
    pub(super) fn home_panes(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.home_workspace(cx) {
            Some(id) => column()
                .flex_1()
                .min_h_0()
                .px_4()
                .pb_4()
                .child(self.custom_layout_view(id, window, cx))
                .into_any_element(),
            None => column().flex_1().into_any_element(),
        }
    }

    /// Which workspace is Home, and a pane more in it.
    pub(super) fn home_panes_menu(&self, room: f32, cx: &Context<Self>) -> Div {
        let shown = (self.chosen_home_workspace())
            .and_then(|id| self.workspaces.store.get(id))
            .map(|workspace| (workspace.id, workspace.name.clone()));
        let Some((id, name)) = shown else {
            return div();
        };
        let is_narrow = room < WIDE;
        row()
            .flex_shrink_0()
            .gap_1()
            .child(
                self.button(
                    "home-workspace",
                    if is_narrow { String::new() } else { name },
                    Action::Home(HomeAction::PickWorkspace),
                    true,
                    cx,
                )
                .ghost()
                .small()
                .icon(icon("dashboard").size(dp(16.)))
                .tooltip("Use another workspace as Home"),
            )
            .child(
                self.icon_button(
                    "home-add-pane",
                    "add",
                    "Add a pane",
                    Action::PanePicker(id),
                    true,
                    cx,
                )
                .small(),
            )
    }
}
