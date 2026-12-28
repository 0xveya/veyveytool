//! One item of a loadout.
use crate::library::{Action, Library, Operation, items};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use veyveytool_games::{Game, eldenring as er};

/// One loadout item. The fields are named as TarnishedTool and SilkySouls
/// name them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Item {
    pub item_name: String,
    /// Which one it is where the game has several of the same name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<u32>,
    /// 0 means a full stack.
    #[serde(default)]
    pub quantity: i64,
    #[serde(default)]
    pub upgrade: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub infusion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ash_of_war_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affinity_name: Option<String>,
}

fn named(value: &Option<String>, default: &str) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != default)
        .map(str::to_owned)
}

impl Item {
    fn index(&self, game: Game) -> Result<usize> {
        items::find(game, &self.item_name, self.item_id)
            .with_context(|| format!("Unknown item: {}", self.item_name))
    }

    /// The spawn this entry describes, rejecting values the game would
    /// silently change.
    pub(super) fn action(&self, game: Game) -> Result<Action> {
        let index = self.index(game)?;
        let name = &self.item_name;
        let options = items::options(game, Library::Items, index, None);
        let modifier = named(&self.infusion, "Normal")
            .map(|infusion| {
                (options.modifiers.iter())
                    .position(|choice| choice.label == infusion)
                    .with_context(|| format!("{name} can't be {infusion}"))
            })
            .transpose()?;
        let limits = items::limits(game, index, modifier);
        let quantity = match self.quantity {
            0 => i64::from(limits.stack),
            quantity => quantity,
        };
        ensure!(
            (1..=i64::from(limits.quantity)).contains(&quantity),
            "{name}: quantity must be 1–{}",
            limits.quantity
        );
        ensure!(
            (0..=i64::from(limits.upgrade)).contains(&self.upgrade),
            "{name}: upgrade must be at most +{}",
            limits.upgrade
        );
        Ok(Action {
            game,
            library: Library::Items,
            index,
            operation: Operation::Spawn,
            quantity: quantity.to_string(),
            upgrade: self.upgrade.to_string(),
            modifier,
            affinity: None,
        })
    }

    /// The same for Elden Ring, whose weapons take an Ash of War and through
    /// it an affinity.
    pub(super) fn request(&self) -> Result<er::item::ItemSpawnRequest> {
        let item = er::resources::items::ITEMS[self.index(Game::EldenRing)?];
        let mut request = er::item::ItemSpawnRequest::new(item);
        let stack = i64::from(item.stack_size.max(1));
        request.quantity = if self.quantity == 0 {
            stack
        } else {
            self.quantity
        };
        ensure!(
            (1..=stack).contains(&request.quantity),
            "{}: quantity must be 1–{stack}",
            item.name
        );
        ensure!(
            self.upgrade >= 0,
            "{}: upgrade can't be negative",
            item.name
        );
        request.upgrade = self.upgrade;
        if let Some(name) = named(&self.ash_of_war_name, "None") {
            request.aow = item
                .valid_aows()
                .into_iter()
                .find(|aow| aow.name == name)
                .with_context(|| format!("{} can't take {name}", item.name))?;
        }
        if let Some(name) = named(&self.affinity_name, "Standard") {
            let key = name.replace(' ', "");
            request.affinity = (er::resources::aow::AFFINITIES.iter().copied())
                .find(|affinity| affinity.name.replace(' ', "") == key)
                .filter(|affinity| request.supports_affinity(*affinity))
                .with_context(|| format!("{} can't be {name}", item.name))?;
        }
        let wanted = request.upgrade;
        request.clamp_values();
        ensure!(
            request.upgrade == wanted,
            "{}: upgrade must be at most +{}",
            item.name,
            request.upgrade
        );
        Ok(request)
    }

    /// Whether the game can spawn this entry as it is written.
    pub(super) fn check(&self, game: Game) -> Result<()> {
        if game == Game::EldenRing {
            self.request().map(drop)
        } else {
            self.action(game).map(drop)
        }
    }

    pub(super) fn spawn(&self, game: Game) -> Result<()> {
        if game == Game::EldenRing {
            self.request()?.spawn()
        } else {
            items::execute(&self.action(game)?)
        }
    }

    /// The entry for the item and options selected in the Items browser.
    pub fn from_action(action: &Action) -> Result<Self> {
        let (name, id) = items::identity(action.game, action.index).context("Select an item")?;
        let mut entry = if action.game == Game::EldenRing {
            Self::from_elden_ring(action)?
        } else {
            Self::from_souls(action)?
        };
        entry.item_name = name.into();
        // Only where the name alone would find another item.
        entry.item_id = (items::find(action.game, name, None)
            .and_then(|index| items::identity(action.game, index)))
        .is_some_and(|(_, first)| first != id)
        .then_some(id);
        entry.check(action.game)?;
        Ok(entry)
    }

    fn from_souls(action: &Action) -> Result<Self> {
        let options = items::options(action.game, Library::Items, action.index, action.modifier);
        let infusion = (action.modifier).and_then(|index| options.modifiers.get(index));
        Ok(Self {
            quantity: if options.quantity {
                items::number(&action.quantity, 1)
                    .context("Invalid quantity")?
                    .into()
            } else {
                1
            },
            upgrade: if options.upgrade {
                items::number(&action.upgrade, 0)
                    .context("Invalid upgrade")?
                    .into()
            } else {
                0
            },
            infusion: named(&infusion.map(|choice| choice.label.clone()), "Normal"),
            ..Self::default()
        })
    }

    fn from_elden_ring(action: &Action) -> Result<Self> {
        let item = er::resources::items::ITEMS[action.index];
        let mut request = er::item::ItemSpawnRequest::new(item);
        if request.can_quantity() && !action.quantity.trim().is_empty() {
            request.quantity = action.quantity.trim().parse().context("Invalid quantity")?;
        }
        if request.can_upgrade() && !action.upgrade.trim().is_empty() {
            request.upgrade = action.upgrade.trim().parse().context("Invalid upgrade")?;
        }
        if request.can_aow()
            && let Some(index) = action.modifier
        {
            request.aow = *item
                .valid_aows()
                .get(index)
                .context("Select an Ash of War")?;
        }
        if let Some(index) = action.affinity {
            request.affinity = *request
                .aow
                .valid_affinities()
                .get(index)
                .context("Select an affinity")?;
        }
        Ok(Self {
            quantity: request.quantity,
            upgrade: request.upgrade,
            ash_of_war_name: request.can_aow().then(|| request.aow.name.into()),
            affinity_name: request
                .can_aow()
                .then(|| request.affinity.name.replace(' ', "")),
            ..Self::default()
        })
    }

    pub fn label(&self) -> String {
        let mut label = self.item_name.clone();
        if self.upgrade > 0 {
            label.push_str(&format!(" +{}", self.upgrade));
        }
        match self.quantity {
            0 => label.push_str(" ×max"),
            1 => {}
            n => label.push_str(&format!(" ×{n}")),
        }
        let infusion = named(&self.infusion, "Normal");
        let ash = named(&self.ash_of_war_name, "None");
        let affinity = named(&self.affinity_name, "Standard");
        for detail in [infusion, affinity, ash].into_iter().flatten() {
            label.push_str(" · ");
            label.push_str(&detail);
        }
        label
    }
}
