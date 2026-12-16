use super::*;

impl Desktop {
    pub(super) fn open_palette(
        &mut self,
        query: &str,
        history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .snapshot
            .search
            .clone()
            .unwrap_or_else(|| std::sync::Arc::new(search::Index::empty()));
        let matched = if history {
            (0..self.workspace.history.len()).rev().collect()
        } else {
            index.search(query)
        };
        let items = if history {
            Vec::new()
        } else {
            self.workspace_items()
        };
        let mut palette = Palette {
            index,
            query: query.into(),
            matched,
            selected: 0,
            history,
            first_visible: 0,
            items,
            picked: Vec::new(),
            only_items: false,
            placeholder: "Search features, games, commands, workspaces…",
        };
        palette.pick();
        self.palette = Some(palette);
        self.focus_field(Field::Palette, window, cx);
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
            index: std::sync::Arc::new(search::Index::empty()),
            query: String::new(),
            matched: Vec::new(),
            selected: 0,
            history: false,
            first_visible: 0,
            items,
            picked: Vec::new(),
            only_items: true,
            placeholder,
        };
        palette.pick();
        self.palette = Some(palette);
        self.focus_field(Field::Palette, window, cx);
    }

    /// Workspaces for the current game first, then the rest.
    pub(super) fn workspace_items(&self) -> Vec<PickItem> {
        let game = self.context().game;
        let mut items: Vec<_> = self
            .custom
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
            Action::OpenCustom(id) => !self.custom.get(id).is_some_and(|w| w.for_game(game)),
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
        let mut items = vec![PickItem {
            title: "Notes".into(),
            detail: "Free-form text for this workspace".into(),
            action: Action::AddSlot(id, Slot::Notes),
            game: None,
        }];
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
