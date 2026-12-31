use crate::{config, domain::Section};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use veyveytool_games::Game;

pub(crate) const FILE: &str = "sidebar.toml";

#[derive(Debug, Clone, Copy)]
pub enum Edit {
    /// Show or hide a page of Practice.
    Toggle(Section),
    /// Move a page up or down among the shown ones of the game.
    Move(Section, isize),
    /// Fold or unfold a group.
    Collapse(Group),
    /// Collapse the whole sidebar to icons, or expand it again.
    ToggleRail,
}

/// The parts of the sidebar that fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Group {
    /// The pages of Practice.
    #[serde(alias = "pinned")]
    Practice,
    /// The games and profiles with saves, folded at first.
    Saves,
    /// The runs whose hits are counted, folded at first.
    Hits,
    /// The games to unpack, folded at first.
    Unpack,
    Workspaces,
}

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Sidebar {
    /// Every page in the user's order.
    pages: Vec<Section>,
    hidden: Vec<Section>,
    collapsed: Vec<Group>,
    /// Saves is unfolded.
    saves: bool,
    /// Hits is unfolded.
    hits: bool,
    /// Unpack is unfolded.
    unpack: bool,
    /// The sidebar is collapsed to icons only.
    rail: bool,
}

impl Default for Sidebar {
    fn default() -> Self {
        Self {
            pages: Section::ALL.into(),
            hidden: Vec::new(),
            collapsed: Vec::new(),
            saves: false,
            hits: false,
            unpack: false,
            rail: false,
        }
    }
}

impl Sidebar {
    pub fn load() -> Result<Self> {
        Ok(config::load::<Self>(FILE)?.with_all_pages())
    }

    /// The same with the layer from now instead of `before`.
    pub fn load_again(&self, before: &config::Layer) -> Result<Self> {
        Ok(config::load_again(FILE, self, before)?.with_all_pages())
    }

    /// Adds the pages this version has and the file doesn't, and drops those
    /// it names twice.
    fn with_all_pages(mut self) -> Self {
        let mut pages: Vec<Section> = Vec::new();
        for page in self.pages.into_iter().chain(Section::ALL) {
            if !pages.contains(&page) {
                pages.push(page);
            }
        }
        self.pages = pages;
        self
    }

    pub fn is_collapsed(&self, group: Group) -> bool {
        match group {
            Group::Saves => !self.saves,
            Group::Hits => !self.hits,
            Group::Unpack => !self.unpack,
            _ => self.collapsed.contains(&group),
        }
    }

    /// Whether the sidebar is collapsed to icons.
    pub fn is_rail(&self) -> bool {
        self.rail
    }

    /// Every page of the game, also hidden ones.
    pub fn all_pages(&self, game: Game) -> impl Iterator<Item = Section> + Clone {
        (self.pages.iter().copied()).filter(move |page| page.available(game))
    }

    /// The pages the sidebar shows for the game.
    pub fn pages(&self, game: Game) -> impl Iterator<Item = Section> + Clone {
        (self.all_pages(game)).filter(|page| !self.is_hidden(*page))
    }

    pub fn is_hidden(&self, page: Section) -> bool {
        self.hidden.contains(&page)
    }

    pub fn edit(&mut self, edit: Edit, game: Game) {
        match edit {
            Edit::Toggle(page) => {
                if self.is_hidden(page) {
                    self.hidden.retain(|other| *other != page);
                } else {
                    self.hidden.push(page);
                }
            }
            Edit::Move(page, by) => {
                let shown: Vec<_> = self.pages(game).collect();
                let place = |page| self.pages.iter().position(|other| *other == page);
                if let Some(from) = shown.iter().position(|other| *other == page)
                    && let Some(target) = from.checked_add_signed(by)
                    && let Some(target) = shown.get(target)
                    && let (Some(from), Some(to)) = (place(page), place(*target))
                {
                    self.pages.remove(from);
                    self.pages.insert(to, page);
                }
            }
            Edit::Collapse(Group::Saves) => self.saves = !self.saves,
            Edit::Collapse(Group::Hits) => self.hits = !self.hits,
            Edit::Collapse(Group::Unpack) => self.unpack = !self.unpack,
            Edit::Collapse(group) => {
                if self.collapsed.contains(&group) {
                    self.collapsed.retain(|other| *other != group);
                } else {
                    self.collapsed.push(group);
                }
            }
            Edit::ToggleRail => self.rail = !self.rail,
        }
    }

    pub fn save(&self) -> Result<()> {
        config::save(FILE, self)
    }
}

/// With every page, as the app shows them.
pub(crate) fn to_export() -> Result<toml::Table> {
    Ok(toml::Table::try_from(Sidebar::load()?)?)
}

#[cfg(test)]
mod tests {
    use super::{Edit, Game, Group, Section, Sidebar};

    fn sidebar(text: &str) -> Sidebar {
        toml::from_str::<Sidebar>(text).unwrap().with_all_pages()
    }

    #[test]
    fn an_older_file_gets_every_page_and_keeps_what_was_folded() {
        let old = sidebar(
            r#"
            pins = ["Player", "Items"]
            groups = ["workspaces", "pinned"]
            collapsed = ["pinned"]
            rail = true
            "#,
        );
        assert!(old.is_rail());
        assert!(old.is_collapsed(Group::Practice));
        assert!(old.is_collapsed(Group::Saves));
        assert!(
            old.pages(Game::EldenRing).eq(Section::ALL
                .into_iter()
                .filter(|page| page.available(Game::EldenRing)))
        );
    }

    #[test]
    fn saves_hits_and_unpack_stay_unfolded() {
        for group in [Group::Saves, Group::Hits, Group::Unpack] {
            let mut sidebar = Sidebar::default();
            assert!(sidebar.is_collapsed(group));
            sidebar.edit(Edit::Collapse(group), Game::EldenRing);
            let again: Sidebar = toml::from_str(&toml::to_string(&sidebar).unwrap()).unwrap();
            for other in [Group::Practice, Group::Saves, Group::Hits, Group::Unpack] {
                let is_folded = other != Group::Practice && other != group;
                assert_eq!(again.is_collapsed(other), is_folded, "{other:?}");
            }
            sidebar.edit(Edit::Collapse(group), Game::EldenRing);
            assert!(sidebar.is_collapsed(group));
        }
    }

    #[test]
    fn pages_move_past_the_shown_ones_only() {
        let mut sidebar = Sidebar::default();
        let game = Game::Bloodborne;
        sidebar.edit(Edit::Toggle(Section::Travel), game);
        let first = |sidebar: &Sidebar| sidebar.pages(game).take(3).collect::<Vec<_>>();
        assert_eq!(
            first(&sidebar),
            [Section::Player, Section::Target, Section::Map]
        );
        sidebar.edit(Edit::Move(Section::Player, 2), game);
        assert_eq!(
            first(&sidebar),
            [Section::Target, Section::Map, Section::Player]
        );
        sidebar.edit(Edit::Move(Section::Player, -1), game);
        assert_eq!(
            first(&sidebar),
            [Section::Target, Section::Player, Section::Map]
        );
        // There is nothing above the first one.
        sidebar.edit(Edit::Move(Section::Target, -1), game);
        assert_eq!(first(&sidebar)[0], Section::Target);
        assert!(sidebar.all_pages(game).any(|page| page == Section::Travel));
    }
}
