use crate::{app::Tab, config};
use anyhow::{Context, Result, bail, ensure};
use clap::{Subcommand, ValueEnum};
use iced::keyboard::{Key, Modifiers};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};

const FILE: &str = "keybinds.toml";

#[derive(Subcommand)]
pub enum Action {
    /// Print the effective tab shortcuts.
    List,
    /// Bind a tab to a modified ASCII letter or digit, such as Alt+P.
    Set {
        #[arg(value_enum)]
        tab: Tab,
        shortcut: Shortcut,
    },
    /// Restore the default bindings for one tab or all tabs.
    Reset {
        #[arg(value_enum)]
        tab: Option<Tab>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    modifiers: Modifiers,
    key: char,
}

impl FromStr for Shortcut {
    type Err = anyhow::Error;

    fn from_str(input: &str) -> Result<Self> {
        let (modifiers, key) = input
            .rsplit_once('+')
            .context("Use a shortcut such as Alt+P")?;
        let mut flags = Modifiers::empty();
        for modifier in modifiers.split('+') {
            let flag = match modifier.trim().to_ascii_lowercase().as_str() {
                "ctrl" => Modifiers::CTRL,
                "alt" => Modifiers::ALT,
                "shift" => Modifiers::SHIFT,
                "super" => Modifiers::LOGO,
                _ => bail!("Unknown modifier {modifier:?}. Use Ctrl, Alt, Shift or Super"),
            };
            ensure!(!flags.contains(flag), "Modifier {modifier:?} is repeated");
            flags.insert(flag);
        }
        ensure!(
            flags.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::LOGO),
            "Include Ctrl, Alt or Super"
        );
        let mut letters = key.trim().chars();
        let key = letters
            .next()
            .filter(char::is_ascii_alphanumeric)
            .context("Use one ASCII letter or digit as the key")?;
        ensure!(
            letters.next().is_none(),
            "Use one ASCII letter or digit as the key"
        );
        Ok(Self {
            modifiers: flags,
            key: key.to_ascii_lowercase(),
        })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (flag, name) in [
            (Modifiers::CTRL, "Ctrl"),
            (Modifiers::ALT, "Alt"),
            (Modifiers::SHIFT, "Shift"),
            (Modifiers::LOGO, "Super"),
        ] {
            if self.modifiers.contains(flag) {
                write!(f, "{name}+")?;
            }
        }
        write!(f, "{}", self.key.to_ascii_uppercase())
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Config {
    #[serde(default)]
    bindings: BTreeMap<Tab, String>,
}

pub struct Bindings(Vec<(Tab, Shortcut)>);

impl Default for Bindings {
    fn default() -> Self {
        Self(vec![
            (
                Tab::Home,
                Shortcut {
                    modifiers: Modifiers::ALT,
                    key: '1',
                },
            ),
            (
                Tab::Practice,
                Shortcut {
                    modifiers: Modifiers::ALT,
                    key: '2',
                },
            ),
            (
                Tab::Saves,
                Shortcut {
                    modifiers: Modifiers::ALT,
                    key: '3',
                },
            ),
            (
                Tab::Runs,
                Shortcut {
                    modifiers: Modifiers::ALT,
                    key: '4',
                },
            ),
        ])
    }
}

impl Bindings {
    pub fn load() -> Result<Self> {
        Self::resolve(&config::load(FILE)?)
    }

    fn resolve(config: &Config) -> Result<Self> {
        let defaults = Self::default();
        let mut bindings = Vec::new();
        for &tab in Tab::value_variants() {
            let shortcut = match config.bindings.get(&tab) {
                Some(shortcut) => Some(
                    shortcut
                        .parse()
                        .with_context(|| format!("Invalid {} shortcut", tab.label()))?,
                ),
                None => defaults.for_tab(tab),
            };
            if let Some(shortcut) = shortcut {
                if let Some((taken_by, _)) =
                    bindings.iter().find(|(_, binding)| binding == &shortcut)
                {
                    let taken_by: &Tab = taken_by;
                    bail!("{shortcut} is already used by {}", taken_by.label());
                }
                bindings.push((tab, shortcut));
            }
        }
        Ok(Self(bindings))
    }

    pub fn for_tab(&self, tab: Tab) -> Option<Shortcut> {
        self.0
            .iter()
            .find_map(|(entry, shortcut)| (*entry == tab).then_some(*shortcut))
    }

    pub fn find(&self, key: Key, modifiers: Modifiers) -> Option<Tab> {
        let Key::Character(key) = key else {
            return None;
        };
        let mut letters = key.chars();
        let key = letters.next()?.to_ascii_lowercase();
        if letters.next().is_some() {
            return None;
        }
        let pressed = Shortcut { key, modifiers };
        self.0
            .iter()
            .find_map(|(tab, shortcut)| (*shortcut == pressed).then_some(*tab))
    }
}

pub fn run(action: Action) -> Result<()> {
    match action {
        Action::List => {
            let bindings = Bindings::load()?;
            for (tab, shortcut) in bindings.0 {
                println!("{:<9} {shortcut}", tab.label());
            }
            Ok(())
        }
        Action::Set { tab, shortcut } => {
            let mut config: Config = config::load(FILE)?;
            config.bindings.insert(tab, shortcut.to_string());
            update(&config)
        }
        Action::Reset { tab: Some(tab) } => {
            let mut config: Config = config::load(FILE)?;
            config.bindings.remove(&tab);
            update(&config)
        }
        Action::Reset { tab: None } => update(&Config::default()),
    }
}

fn update(config: &Config) -> Result<()> {
    Bindings::resolve(config)?;
    crate::config::save(FILE, config)
}
