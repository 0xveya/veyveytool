use anyhow::{Context, Result};
use gubtool_bindings::{Game, darksouls1, darksouls2, darksouls3, eldenring};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Menu,
    Shop,
    Trade,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice(pub usize, pub String);

impl fmt::Display for Choice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.1.fmt(formatter)
    }
}

#[derive(Clone, Debug)]
pub enum Action {
    Select(Tool, Choice),
    Open(Tool, usize),
}

#[derive(Default)]
pub struct Utility {
    pub groups: Vec<Group>,
}

pub struct Group {
    pub tool: Tool,
    pub choices: Vec<Choice>,
    pub selected: Option<Choice>,
}

impl Tool {
    pub fn label(self) -> &'static str {
        match self {
            Self::Menu => "Menu",
            Self::Shop => "Shop",
            Self::Trade => "Trade",
        }
    }
}

impl Utility {
    pub fn new(game: Game) -> Self {
        use Tool::*;
        use darksouls2::resources::menus;
        let mut groups = Vec::new();
        let mut add = |tool, labels: Vec<String>| {
            let choices = labels
                .into_iter()
                .enumerate()
                .map(|(index, label)| Choice(index, label))
                .collect();
            groups.push(Group {
                tool,
                choices,
                selected: None,
            });
        };
        match game {
            Game::DarkSouls1 => {
                add(Menu, DS1_MENUS.iter().map(ToString::to_string).collect());
            }
            Game::DarkSouls2 => {
                add(Menu, menus::MENUS.iter().map(ToString::to_string).collect());
                add(Shop, menus::SHOPS.iter().map(ToString::to_string).collect());
                add(
                    Trade,
                    menus::TRADES.iter().map(ToString::to_string).collect(),
                );
            }
            Game::DarkSouls3 => {
                use darksouls3::resources::talk_commands::{MENUS, SHOPS};
                add(Menu, MENUS.iter().map(|menu| menu.name.into()).collect());
                add(Shop, SHOPS.iter().map(|shop| shop.name.into()).collect());
            }
            Game::EldenRing => {
                use eldenring::resources::talk_commands::{MENUS, SHOPS};
                add(Menu, MENUS.iter().map(|menu| menu.name.into()).collect());
                add(Shop, SHOPS.iter().map(|shop| shop.name.into()).collect());
            }
            Game::Bloodborne => {}
        }
        Self { groups }
    }

    pub fn select(&mut self, tool: Tool, choice: Choice) {
        if let Some(group) = self.groups.iter_mut().find(|group| group.tool == tool) {
            group.selected = Some(choice);
        }
    }
}

pub fn open(game: Game, tool: Tool, index: usize) -> Result<()> {
    use Tool::*;
    use darksouls2::resources::menus;
    match (game, tool) {
        (Game::DarkSouls1, Menu) => DS1_MENUS.get(index).context("Choose a menu")?.execute(),
        (Game::DarkSouls2, Menu) => {
            darksouls2::menu::open_menu(*menus::MENUS.get(index).context("Choose a menu")?)
        }
        (Game::DarkSouls2, Shop) => {
            darksouls2::menu::open_shop(*menus::SHOPS.get(index).context("Choose a shop")?)
        }
        (Game::DarkSouls2, Trade) => {
            darksouls2::menu::open_trade(*menus::TRADES.get(index).context("Choose a trade")?)
        }
        (Game::DarkSouls3, Menu) => darksouls3::resources::talk_commands::MENUS
            .get(index)
            .context("Choose a menu")?
            .execute(),
        (Game::DarkSouls3, Shop) => darksouls3::resources::talk_commands::SHOPS
            .get(index)
            .context("Choose a shop")?
            .execute(),
        (Game::EldenRing, Menu) => eldenring::resources::talk_commands::MENUS
            .get(index)
            .context("Choose a menu")?
            .execute(),
        (Game::EldenRing, Shop) => eldenring::resources::talk_commands::SHOPS
            .get(index)
            .context("Choose a shop")?
            .execute(),
        _ => anyhow::bail!("That tool is unavailable for this game"),
    }
}

const DS1_MENUS: &[&dyn shared::command::UnitCommand] = &[
    &darksouls1::utility::BottomlessBox,
    &darksouls1::utility::BonfireMenu,
    &darksouls1::utility::LevelUpMenu,
    &darksouls1::utility::FeedMenu,
];
