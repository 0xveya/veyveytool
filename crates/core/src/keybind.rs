use crate::{config, domain::Tab};
use anyhow::{Context, Result, bail, ensure};
use clap::{Subcommand, ValueEnum};
bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Modifiers: u8 {
        const CTRL = 1;
        const ALT = 2;
        const SHIFT = 4;
        const LOGO = 8;
    }
}
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};

pub(crate) const FILE: &str = "keybinds.toml";

#[derive(Subcommand)]
pub enum Action {
    /// Print the effective tab shortcuts.
    List,
    /// Bind a tab to a modified ASCII letter, digit or comma, such as Alt+P.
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

impl Shortcut {
    pub fn matches_modifiers(self, held: Modifiers) -> bool {
        self.modifiers == held
    }

    pub fn matches(self, key: &str, modifiers: Modifiers) -> bool {
        self.matches_modifiers(modifiers)
            && key.len() == 1
            && key.starts_with(|c: char| c.eq_ignore_ascii_case(&self.key))
    }

    fn opens_palette(self) -> bool {
        self.modifiers == Modifiers::CTRL && self.key == 'k'
    }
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
            .filter(|key| key.is_ascii_alphanumeric() || *key == ',')
            .context("Use one ASCII letter, digit or comma as the key")?;
        ensure!(
            letters.next().is_none(),
            "Use one ASCII letter, digit or comma as the key"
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

#[derive(Default, Serialize, Deserialize, schemars::JsonSchema)]
pub(crate) struct Config {
    #[serde(default)]
    #[schemars(schema_with = "by_tab")]
    bindings: BTreeMap<String, String>,
}

fn by_tab(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
    let tabs = Tab::value_variants().iter().map(|tab| tab_id(*tab));
    crate::settings::by_name::<String>(tabs, generator)
}

/// What's wrong with the shortcuts, if anything.
pub(crate) fn check(settings: toml::Table) -> Result<(), String> {
    let config: Config =
        (settings.try_into()).map_err(|error: toml::de::Error| error.message().to_owned())?;
    let bindings = Bindings::resolve(&config).map(|_| ());
    bindings.map_err(|error| format!("{error:#}"))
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
                Tab::Hits,
                Shortcut {
                    modifiers: Modifiers::ALT,
                    key: '4',
                },
            ),
            (
                Tab::Settings,
                Shortcut {
                    modifiers: Modifiers::CTRL,
                    key: ',',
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
        let mut bindings = Vec::with_capacity(Tab::value_variants().len());
        for &tab in Tab::value_variants() {
            let shortcut = match config.bindings.get(tab_id(tab)) {
                Some(shortcut) => Some(
                    shortcut
                        .parse()
                        .with_context(|| format!("Invalid {} shortcut", tab.label()))?,
                ),
                // It came later than the others, so a key that one of them
                // was given stays theirs.
                None if tab == Tab::Hits => defaults.for_tab(tab).filter(|shortcut| {
                    let mut set = config.bindings.values();
                    set.all(|taken| taken.parse().ok() != Some(*shortcut))
                }),
                None => defaults.for_tab(tab),
            };
            let shortcut = match shortcut {
                Some(shortcut) if shortcut.opens_palette() => defaults.for_tab(tab),
                shortcut => shortcut,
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

    pub fn find(&self, key: &str, modifiers: Modifiers) -> Option<Tab> {
        self.0
            .iter()
            .find_map(|(tab, shortcut)| shortcut.matches(key, modifiers).then_some(*tab))
    }

    pub fn pin(&self, index: usize) -> Option<Shortcut> {
        let key = *b"123456789".get(index)?;
        let shortcut = Shortcut {
            modifiers: Modifiers::CTRL,
            key: char::from(key),
        };
        (!self.0.iter().any(|(_, bound)| *bound == shortcut)).then_some(shortcut)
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
            ensure!(
                !shortcut.opens_palette(),
                "Ctrl+K opens the command palette"
            );
            check_place(tab)?;
            let mut config: Config = config::load(FILE)?;
            config
                .bindings
                .insert(tab_id(tab).into(), shortcut.to_string());
            update(&config)
        }
        Action::Reset { tab: Some(tab) } => {
            check_place(tab)?;
            let mut config: Config = config::load(FILE)?;
            config.bindings.remove(tab_id(tab));
            update(&config)
        }
        Action::Reset { tab: None } => update(&Config::default()),
    }
}

/// One that's set in Lua is changed there.
fn check_place(tab: Tab) -> Result<()> {
    let path = format!(
        "{}.bindings.{}",
        FILE.trim_end_matches(".toml"),
        tab_id(tab)
    );
    if let Some(place) = config::layer().place(&path) {
        anyhow::bail!("{} is set in {place}", tab.label());
    }
    Ok(())
}

fn tab_id(tab: Tab) -> &'static str {
    match tab {
        Tab::Home => "home",
        Tab::Practice => "practice",
        Tab::Saves => "saves",
        Tab::Hits => "hits",
        #[cfg(feature = "unpacker")]
        Tab::Unpack => "unpack",
        Tab::Settings => "settings",
    }
}

fn update(config: &Config) -> Result<()> {
    Bindings::resolve(config)?;
    crate::config::save(FILE, config)
}

pub fn feature(section: crate::domain::Section) -> Shortcut {
    use crate::domain::Section;
    // These have letters of their own, so existing feature numbers stay stable.
    let letter = |section| match section {
        Section::Camera => Some('c'),
        Section::Fights => Some('b'),
        _ => None,
    };
    if let Some(key) = letter(section) {
        return Shortcut {
            modifiers: Modifiers::ALT | Modifiers::SHIFT,
            key,
        };
    }
    let index = Section::ALL
        .into_iter()
        .filter(|section| letter(*section).is_none())
        .position(|entry| entry == section)
        .expect("known feature");
    Shortcut {
        modifiers: Modifiers::ALT | Modifiers::SHIFT,
        // Alt+Shift+1..9, then 0 for the tenth feature.
        key: if index == 9 {
            '0'
        } else {
            char::from(b'1' + index as u8)
        },
    }
}
