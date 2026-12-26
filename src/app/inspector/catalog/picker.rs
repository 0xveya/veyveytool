//! The boss's name as a button that drops down the enemy list, and the search
//! field over the list.
use super::super::*;
use gpui::component::VirtualListScrollHandle;

/// Where an enemy list is shown. Each has its own search.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(in crate::app::inspector) enum Place {
    Pane,
    Dropdown,
}

/// What is typed over an enemy list, and the row Enter picks.
pub(in crate::app::inspector) struct Search {
    /// The field and the window it was made in, which drives it.
    input: Option<(gpui::WindowId, Entity<InputState>, Subscription)>,
    query: String,
    cursor: usize,
    /// The cursor went somewhere the list has to follow.
    moved: bool,
    focus: bool,
    scroll: VirtualListScrollHandle,
}

impl Default for Search {
    fn default() -> Self {
        Self {
            input: None,
            query: String::new(),
            cursor: 0,
            moved: false,
            focus: false,
            scroll: VirtualListScrollHandle::new(),
        }
    }
}

/// The row above or below in a list of `count`, going around at the ends.
fn next_row(row: usize, count: usize, down: bool) -> usize {
    match (count, down) {
        (0, _) => 0,
        (_, true) => (row + 1) % count,
        (_, false) => row.checked_sub(1).unwrap_or(count - 1),
    }
}

impl state::EnemyState {
    pub(super) fn query(&self, title: Title, place: Place) -> &str {
        let search = self.searches.get(&(title, place));
        search.map_or("", |search| &search.query)
    }

    pub(super) fn cursor(&self, title: Title, place: Place) -> usize {
        let search = self.searches.get(&(title, place));
        search.map_or(0, |search| search.cursor)
    }

    pub(super) fn scroll(&mut self, title: Title, place: Place) -> VirtualListScrollHandle {
        (self.searches.entry((title, place)).or_default().scroll).clone()
    }

    /// The scroll handle, if the list has to follow the cursor.
    pub(super) fn take_moved(
        &mut self,
        title: Title,
        place: Place,
    ) -> Option<VirtualListScrollHandle> {
        let search = self.searches.get_mut(&(title, place))?;
        std::mem::take(&mut search.moved).then(|| search.scroll.clone())
    }
}

impl Desktop {
    /// The boss's name, with the list to pick another under it when open.
    pub(in crate::app::inspector) fn boss_picker(
        &mut self,
        title: Title,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(chr) = self.inspector.enemies.selected.get(&title).copied() else {
            return div();
        };
        let name = match self.inspector.enemies.catalogs.get(&title) {
            Some(Load::Ready(catalog)) => (catalog.encounter(chr)).map_or_else(
                || format!("c{chr:04}"),
                |enemy| enemy.names.first().cloned().unwrap_or(enemy.model()),
            ),
            _ => return div(),
        };
        let here = (title, window.window_handle().window_id());
        let open = self.inspector.enemies.open == Some(here);
        let button = Button::new("boss-picker")
            .label(name)
            .icon(icon("target"))
            .dropdown_caret(true)
            .selected(open)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.toggle_boss_list(here);
                cx.notify();
            }));
        let list = open.then(|| {
            let list = self.enemy_list(title, Place::Dropdown, window, cx);
            gpui::deferred(
                div()
                    .id("boss-list")
                    .occlude()
                    .absolute()
                    .top(dp(38.))
                    .left_0()
                    .w(dp(420.))
                    .h(dp(560.))
                    .rounded_lg()
                    .overflow_hidden()
                    .bg(SURFACE.rgb())
                    .border_1()
                    .border_color(BORDER_STRONG.rgb())
                    .shadow_xl()
                    // The button closes it by itself.
                    .on_mouse_down_out(cx.listener(|this, e: &MouseDownEvent, _, cx| {
                        if !this.inspector.enemies.button.get().contains(&e.position) {
                            this.inspector.enemies.open = None;
                            cx.notify();
                        }
                    }))
                    .child(list),
            )
            .with_priority(1)
        });
        let bounds = self.inspector.enemies.button.clone();
        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .on_prepaint(move |area, _, _| bounds.set(area))
                    .child(button),
            )
            .children(list)
    }

    pub(in crate::app::inspector) fn toggle_boss_list(&mut self, here: (Title, gpui::WindowId)) {
        let enemies = &mut self.inspector.enemies;
        if enemies.open == Some(here) {
            enemies.open = None;
            return;
        }
        enemies.open = Some(here);
        // It opens empty, with the keys in the search.
        let search = enemies
            .searches
            .entry((here.0, Place::Dropdown))
            .or_default();
        search.input = None;
        search.query.clear();
        search.cursor = 0;
        search.focus = true;
    }

    /// The search field of a list. Up, Down and Enter pick from the list.
    pub(super) fn enemy_search(
        &mut self,
        title: Title,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = window.window_handle().window_id();
        let search = self.inspector.enemies.searches.entry((title, place));
        let search = search.or_default();
        search.input.take_if(|(made_in, ..)| *made_in != id);
        let query = search.query.clone();
        let (_, input, _) =
            search.input.get_or_insert_with(|| {
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("Search")
                        .default_value(query)
                });
                let typed =
                    cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                        match event {
                            InputEvent::Change => {
                                let searches = &mut this.inspector.enemies.searches;
                                let search = searches.entry((title, place)).or_default();
                                search.query = input.read(cx).value().to_string();
                                search.cursor = 0;
                                search.moved = true;
                                cx.notify();
                            }
                            InputEvent::PressEnter { .. } => {
                                let at = this.inspector.enemies.cursor(title, place);
                                if let Some(enemy) = this.listed_enemies(title, place).get(at) {
                                    let select = EncounterAction::Select(*enemy).of(title);
                                    this.inspector_action(select, window, cx);
                                }
                            }
                            _ => {}
                        }
                    });
                (id, input, typed)
            });
        let input = input.clone();
        if std::mem::take(&mut search.focus) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        div()
            .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                match e.keystroke.key.as_str() {
                    "escape" if place == Place::Dropdown => this.inspector.enemies.open = None,
                    key @ ("down" | "up") => {
                        let count = this.listed_enemies(title, place).len();
                        let searches = &mut this.inspector.enemies.searches;
                        let search = searches.entry((title, place)).or_default();
                        search.cursor = next_row(search.cursor, count, key == "down");
                        search.moved = true;
                    }
                    _ => return,
                }
                cx.stop_propagation();
                cx.notify();
            }))
            .child(
                Input::new(&input)
                    .small()
                    .prefix(icon("search").text_color(MUTED.rgb())),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::next_row;

    #[test]
    fn arrow_keys_go_around() {
        assert_eq!(next_row(0, 3, true), 1);
        assert_eq!(next_row(2, 3, true), 0);
        assert_eq!(next_row(0, 3, false), 2);
        assert_eq!(next_row(0, 0, true), 0);
    }
}
