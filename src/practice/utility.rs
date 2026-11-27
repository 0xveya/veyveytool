use anyhow::{Context, Result};
use gubtool_bindings::{Game, darksouls2, darksouls3, eldenring};
use iced::{
    Element, Fill,
    widget::{button, column, combo_box, row, text},
};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Menu,
    Shop,
    Trade,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice(usize, String);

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
    groups: Vec<Group>,
}

struct Group {
    tool: Tool,
    choices: combo_box::State<Choice>,
    selected: Option<Choice>,
}

impl Tool {
    fn label(self) -> &'static str {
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
                choices: combo_box::State::new(choices),
                selected: None,
            });
        };
        match game {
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

    pub fn view(&self, ready: bool) -> Option<Element<'_, Action>> {
        if self.groups.is_empty() {
            return None;
        }
        let mut view = column![text("Menus and shops").size(17)].spacing(8);
        for Group {
            tool,
            choices,
            selected,
        } in &self.groups
        {
            let tool = *tool;
            view = view.push(
                row![
                    combo_box(choices, tool.label(), selected.as_ref(), move |choice| {
                        Action::Select(tool, choice)
                    })
                    .width(Fill),
                    button("Open").on_press_maybe(
                        selected
                            .as_ref()
                            .filter(|_| ready)
                            .map(|choice| Action::Open(tool, choice.0))
                    ),
                ]
                .spacing(6)
                .align_y(iced::Center),
            );
        }
        Some(view.into())
    }
}

pub fn open(game: Game, tool: Tool, index: usize) -> Result<()> {
    use Tool::*;
    use darksouls2::resources::menus;
    match (game, tool) {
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
