use super::*;

/// A row the palette can offer besides the search index, such as a custom
/// workspace or a pane to add to one.
#[derive(Clone)]
pub(super) struct PickItem {
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) action: Action,
    /// Game the row belongs to, for `@game` filtering like Ctrl+K.
    pub(super) game: Option<Game>,
}

/// Makes a row of typed text, or none if it's of no use.
pub(super) type Typed = std::rc::Rc<dyn Fn(&str) -> Option<PickItem>>;

/// What a row of the palette does.
pub(super) enum Chosen {
    /// One of its own rows, which closes it first.
    Item(Action),
    /// A result of the search, or a stop in the jump history.
    Result(Action),
}

pub(super) struct Palette {
    /// What the service offers, and that with every setting.
    known: std::sync::Arc<search::Index>,
    pub(super) index: std::sync::Arc<search::Index>,
    settings: Vec<search::Entry>,
    pub(super) query: String,
    pub(super) matched: Vec<usize>,
    pub(super) selected: usize,
    pub(super) history: bool,
    /// Extra rows shown before index results.
    pub(super) items: Vec<PickItem>,
    decoded: usize,
    pub(super) picked: Vec<usize>,
    /// Ranks `items`, once something is typed.
    pub(super) finder: Option<veyveytool_fuzzy::Finder>,
    /// Show only `items` (a focused picker instead of global search).
    pub(super) only_items: bool,
    pub(super) placeholder: &'static str,
    /// Offers what was typed as a row of its own, after this many others.
    pub(super) typed: Option<(usize, Typed)>,
    /// It picks an icon, so its rows come from [`Desktop::search_icons`].
    pub(super) icons: bool,
    /// One of bawa's windows, which takes its keys until a search is typed.
    pub(super) window: Option<veyveytool_saves::keys::Window>,
    /// It looks for notes, which are shown beside the list.
    pub(super) notes: Option<notes::NoteSearch>,
    /// The window of the app that it's in.
    pub(super) place: Option<gpui::WindowId>,
}

impl Palette {
    pub(super) fn rows(&self) -> usize {
        self.picked.len()
            + if self.only_items {
                0
            } else {
                self.matched.len()
            }
    }

    /// The signs a search can start with here, with what each one finds.
    pub(super) fn prefixes(&self) -> &'static [(&'static str, &'static str)] {
        if self.history {
            return &[];
        }
        if !self.only_items {
            return &[("@", "Games"), ("#", "Library"), (">", "Commands")];
        }
        // Rows that are all for one game leave nothing to narrow.
        let mut games = self.items.iter().map(|item| item.game);
        let first = games.next().flatten();
        if games.any(|game| game != first) {
            &[("@", "Games")]
        } else {
            &[]
        }
    }

    /// Move the selection, around the ends if it's by one row.
    pub(super) fn step(&mut self, amount: isize) {
        let last = self.rows().saturating_sub(1);
        self.selected = match amount {
            1 if self.selected == last => 0,
            -1 if self.selected == 0 => last,
            _ => self.selected.saturating_add_signed(amount).min(last),
        };
    }

    /// What choosing the row at `index` does. The rows of its own come first.
    pub(super) fn chosen(&self, index: usize) -> Option<Chosen> {
        if let Some(item) = self.picked.get(index) {
            return Some(Chosen::Item(self.items.get(*item)?.action.clone()));
        }
        let entry = *self.matched.get(index - self.picked.len())?;
        Some(Chosen::Result(if self.history {
            Action::History(entry)
        } else {
            Action::Go(self.index.entries.get(entry)?.destination.clone())
        }))
    }

    /// Search a new index, unless it's the one already used or the palette
    /// shows something else.
    pub(super) fn use_index(&mut self, index: &std::sync::Arc<search::Index>) {
        if !self.history && !self.only_items && !std::sync::Arc::ptr_eq(index, &self.known) {
            self.known = index.clone();
            self.index = index.with(&self.settings).into();
            self.matched = self.index.search(&self.query);
        }
    }

    pub(super) fn pick(&mut self) {
        self.items
            .truncate(self.items.len().saturating_sub(self.decoded));
        self.decoded = 0;
        if !self.only_items
            && !self.history
            && self
                .query
                .trim()
                .starts_with(veyveytool_status_code::PREFIX)
        {
            let start = self.items.len();
            let row = |title: String, detail: String| PickItem {
                title,
                detail,
                action: Action::ClosePalette,
                game: None,
            };
            const WHAT: &str = "Practice status";
            match crate::status_code::read(&self.query) {
                Ok((game, entries)) => {
                    self.items.push(row(game, WHAT.into()));
                    let entries = entries.into_iter();
                    (self.items).extend(entries.map(|(name, state)| row(name, state.into())));
                }
                Err(problem) => self.items.push(row(problem.into(), WHAT.into())),
            }
            self.decoded = self.items.len() - start;
            self.picked = (start..self.items.len()).collect();
            self.matched.clear();
            return;
        }
        // `@game` narrows rows to a game, the same syntax as Ctrl+K.
        let typed = self.query.clone();
        let (games, words): (Vec<_>, Vec<_>) = typed
            .split_whitespace()
            .partition(|word| word.starts_with('@'));
        let query = words.join(" ");
        if typed.trim().is_empty() && !self.only_items {
            self.picked = Vec::new();
            return;
        }
        if let Some((count, _)) = &self.typed {
            self.items.truncate(*count);
        }
        self.picked = if query.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.finder().search(&query)
        };
        if let Some((_, item)) = &self.typed
            && let Some(item) = item(typed.trim())
            && !(self.items.iter()).any(|other| other.title.eq_ignore_ascii_case(typed.trim()))
        {
            self.picked.push(self.items.len());
            self.items.push(item);
            return;
        }
        if games.is_empty() {
            return;
        }
        let games: Vec<_> = games.iter().map(|game| game[1..].to_lowercase()).collect();
        let wanted: Vec<_> = veyveytool_core::custom::GAMES
            .into_iter()
            .filter(|game| {
                let names = format!(
                    "{game} {} {}",
                    veyveytool_core::custom::game_label(*game),
                    veyveytool_core::route::game_id(*game)
                )
                .to_lowercase();
                games
                    .iter()
                    .all(|wanted| wanted.is_empty() || search::label_filter(wanted)(&names))
            })
            .collect();
        let items = &self.items;
        self.picked
            .retain(|item| items[*item].game.is_some_and(|game| wanted.contains(&game)));
    }

    /// Show these rows as they are, whatever is typed.
    pub(super) fn show_items(&mut self, items: Vec<PickItem>) {
        self.picked = (0..items.len()).collect();
        self.items = items;
        self.selected = 0;
    }

    fn finder(&mut self) -> &mut veyveytool_fuzzy::Finder {
        let items = &self.items;
        self.finder.get_or_insert_with(|| {
            let mut finder = veyveytool_fuzzy::Finder::default();
            finder.set_rows(items.iter().map(|item| {
                let game = match item.game {
                    None => "",
                    Some(Game::DarkSouls1) => " ds1 dsr dark souls 1 remastered",
                    Some(Game::DarkSouls2) => " ds2 sotfs dark souls 2 scholar",
                    Some(Game::DarkSouls3) => " ds3 dark souls 3",
                    Some(Game::EldenRing) => " er elden ring",
                    Some(Game::Bloodborne) => " bb bloodborne",
                };
                (&item.title, format!("{}{game}", item.detail))
            }));
            finder
        })
    }
}

impl Desktop {
    fn setting_entries(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<search::Entry> {
        (self.named_settings(window, cx).into_iter())
            .map(|(page, setting)| {
                search::Entry::setting(
                    setting.name.to_string(),
                    page.label(),
                    setting.section.to_string(),
                )
            })
            .collect()
    }

    pub(super) fn open_palette(
        &mut self,
        query: &str,
        history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = self
            .snapshot
            .search
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(search::Index::empty()));
        let settings = if history {
            Vec::new()
        } else {
            self.setting_entries(window, cx)
        };
        let index = std::sync::Arc::new(known.with(&settings));
        let matched = if history {
            (0..self.workspace.history.len()).rev().collect()
        } else {
            index.search(query)
        };
        let items = if history {
            Vec::new()
        } else {
            let mut items = self.workspace_items();
            #[cfg(feature = "launch")]
            items.extend(self.launch_palette_items());
            #[cfg(feature = "unpacker")]
            items.extend(self.unpack_palette_items());
            items.extend(self.save_items(true));
            items.push(Self::theme_item());
            items.push(Self::look_item());
            items.extend(notes::files::commands());
            #[cfg(feature = "lua")]
            items.extend(self.lua_items());
            items
        };
        let mut palette = Palette {
            known,
            index,
            settings,
            query: query.into(),
            matched,
            selected: 0,
            history,
            items,
            picked: Vec::new(),
            decoded: 0,
            finder: None,
            only_items: false,
            placeholder: "Search features, games, commands, workspaces, saves…",
            typed: None,
            icons: false,
            window: None,
            notes: None,
            place: Some(window.window_handle().window_id()),
        };
        palette.pick();
        self.saves.clear_count();
        self.ui.palette = Some(palette);
        self.show_picked(ScrollStrategy::Top);
        self.focus_field(Field::Palette, window, cx);
    }

    /// Whether the palette belongs in this window. It goes to the main one when
    /// its own was closed.
    pub(super) fn has_palette(&self, window: &Window, cx: &App) -> bool {
        let place = (self.ui.palette.as_ref())
            .and_then(|palette| palette.place)
            .filter(|place| cx.windows().iter().any(|open| open.window_id() == *place))
            .unwrap_or(self.ui.main_window.window_id());
        place == window.window_handle().window_id()
    }

    /// Open the palette as a focused fuzzy picker over `items`.
    pub(super) fn open_picker(
        &mut self,
        items: Vec<PickItem>,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut palette = Palette {
            known: Default::default(),
            index: Default::default(),
            settings: Vec::new(),
            query: String::new(),
            matched: Vec::new(),
            selected: 0,
            history: false,
            items,
            picked: Vec::new(),
            decoded: 0,
            finder: None,
            only_items: true,
            placeholder,
            typed: None,
            icons: false,
            window: None,
            notes: None,
            place: Some(window.window_handle().window_id()),
        };
        palette.pick();
        self.saves.clear_count();
        self.ui.palette = Some(palette);
        self.show_picked(ScrollStrategy::Top);
        self.focus_field(Field::Palette, window, cx);
    }

    /// [`open_picker`](Self::open_picker) that also takes what isn't listed.
    pub(super) fn open_combo(
        &mut self,
        items: Vec<PickItem>,
        placeholder: &'static str,
        typed: impl Fn(&str) -> Option<PickItem> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let count = items.len();
        self.open_picker(items, placeholder, window, cx);
        if let Some(palette) = &mut self.ui.palette {
            palette.typed = Some((count, std::rc::Rc::new(typed)));
        }
    }

    /// Scroll to the selected row.
    pub(super) fn show_picked(&self, strategy: ScrollStrategy) {
        if let (Some(palette), Some(scroll)) = (&self.ui.palette, self.ui.lists.get("palette")) {
            scroll.scroll_to_item(palette.selected, strategy);
        }
    }

    /// Workspaces for the current game first, then the rest.
    pub(super) fn workspace_items(&self) -> Vec<PickItem> {
        let game = self.context().game;
        let mut items: Vec<_> = self
            .workspaces
            .store
            .entries
            .iter()
            .map(|w| {
                let scope = w
                    .game()
                    .map(|g| g.to_string())
                    .unwrap_or_else(|| "Any game".into());
                PickItem {
                    title: w.name.clone(),
                    detail: if w.run.is_empty() {
                        format!("Workspace · {scope}")
                    } else {
                        format!("Workspace · {scope} · {}", w.run)
                    },
                    action: Action::OpenCustom(w.id),
                    game: w.game(),
                }
            })
            .collect();
        items.sort_by_key(|item| match item.action {
            Action::OpenCustom(id) => !self
                .workspaces
                .store
                .get(id)
                .is_some_and(|w| w.for_game(game)),
            _ => true,
        });
        items
    }

    /// Every pane that can be added to a workspace, current game first.
    pub(super) fn pane_items(&self, id: u64) -> Vec<PickItem> {
        use veyveytool_core::{custom::Slot, workspace::Feature};
        let current = self.context().game;
        let mut games = vec![current];
        games.extend(
            veyveytool_core::custom::GAMES
                .into_iter()
                .filter(|g| *g != current),
        );
        let shared = |title: &str, detail: &str, slot| PickItem {
            title: title.into(),
            detail: detail.into(),
            action: Action::AddSlot(id, slot),
            game: None,
        };
        let mut items = vec![
            shared("Notes", "Free-form text for this workspace", Slot::Notes),
            shared("Saves", "Load, import and sort saves", Slot::Saves),
            shared("Hits", "Splits with hits, best and attempts", Slot::Hits),
        ];
        for game in games {
            for section in Section::ALL
                .into_iter()
                .filter(|s| s.available(game) && !matches!(s, Section::Help | Section::Diagnostics))
            {
                let context = FeatureContext { game, section };
                for pane in Feature::new(context).default_layout().values() {
                    items.push(PickItem {
                        title: format!("{} · {}", section.label(), pane.label()),
                        detail: game.to_string(),
                        action: Action::AddSlot(id, Slot::pane(context, pane)),
                        game: Some(game),
                    });
                }
            }
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Chosen, Destination, Palette, PickItem, Tab, search};
    use std::sync::Arc;

    fn index() -> Arc<search::Index> {
        Arc::new(search::Index::new(super::Game::DarkSouls3))
    }

    fn palette(titles: &[&str], index: Arc<search::Index>) -> Palette {
        Palette {
            known: index.clone(),
            index,
            settings: Vec::new(),
            query: String::new(),
            matched: Vec::new(),
            selected: 0,
            history: false,
            items: (titles.iter().zip(0..))
                .map(|(title, id)| PickItem {
                    title: (*title).into(),
                    detail: String::new(),
                    action: Action::OpenCustom(id),
                    game: None,
                })
                .collect(),
            picked: Vec::new(),
            decoded: 0,
            finder: None,
            only_items: false,
            placeholder: "",
            typed: None,
            icons: false,
            window: None,
            notes: None,
            place: None,
        }
    }

    #[test]
    fn the_selection_goes_around_only_by_single_rows() {
        let mut palette = palette(&["a", "b", "c"], index());
        palette.picked = vec![0, 1, 2];
        let mut step = |from, amount| {
            palette.selected = from;
            palette.step(amount);
            palette.selected
        };
        assert_eq!(step(2, 1), 0);
        assert_eq!(step(0, -1), 2);
        assert_eq!(step(1, 7), 2);
        assert_eq!(step(1, -7), 0);
        palette.picked.clear();
        palette.step(-1);
        assert_eq!(palette.selected, 0);
    }

    #[test]
    fn rows_of_its_own_come_before_the_results() {
        let mut palette = palette(&["a", "b"], index());
        palette.picked = vec![1];
        palette.matched = vec![1, 0];
        assert!(matches!(
            palette.chosen(0),
            Some(Chosen::Item(Action::OpenCustom(1)))
        ));
        assert!(matches!(
            palette.chosen(1),
            Some(Chosen::Result(Action::Go(Destination::Tab(Tab::Practice))))
        ));
        assert!(palette.chosen(3).is_none());
        palette.history = true;
        assert!(matches!(
            palette.chosen(2),
            Some(Chosen::Result(Action::History(0)))
        ));
    }

    #[test]
    fn only_signs_that_find_something_are_shown() {
        use super::Game;
        let signs = |palette: &Palette| -> Vec<_> {
            palette.prefixes().iter().map(|(sign, _)| *sign).collect()
        };
        let mut palette = palette(&["a", "b"], index());
        assert_eq!(signs(&palette), ["@", "#", ">"]);
        for sign in signs(&palette) {
            assert!(!palette.index.search(sign).is_empty(), "{sign}");
        }
        palette.only_items = true;
        assert!(signs(&palette).is_empty());
        palette.items[0].game = Some(Game::EldenRing);
        assert_eq!(signs(&palette), ["@"]);
        palette.items[1].game = Some(Game::EldenRing);
        assert!(signs(&palette).is_empty());
        palette.items[1].game = Some(Game::DarkSouls3);
        assert_eq!(signs(&palette), ["@"]);
        (palette.history, palette.only_items) = (true, false);
        assert!(signs(&palette).is_empty());
    }

    #[test]
    fn a_new_index_is_searched_for_what_was_typed() {
        let mut palette = palette(&[], Arc::new(search::Index::empty()));
        palette.query = "practice".into();
        let index = index();
        palette.use_index(&index);
        assert!(!palette.matched.is_empty());
        // The same one again keeps the results.
        palette.matched = vec![3];
        palette.use_index(&index);
        assert_eq!(palette.matched, [3]);
        // The rows of the history are stops, not entries of an index.
        palette.history = true;
        palette.use_index(&self::index());
        assert_eq!(palette.matched, [3]);
        // A list of its own shows no results either.
        (palette.history, palette.only_items) = (false, true);
        palette.use_index(&self::index());
        assert_eq!(palette.matched, [3]);
    }
}
