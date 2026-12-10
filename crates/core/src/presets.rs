//! Named, shareable pane layouts per game feature.

use crate::{
    layout::Layout,
    route::game_id,
    share,
    workspace::{Context, Pane},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

const KIND: &str = "layout";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub key: String,
    pub name: String,
    pub layout: Layout<Pane>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Presets {
    #[serde(default)]
    pub entries: Vec<Preset>,
}

pub fn key(context: Context) -> String {
    format!("{}/{}", game_id(context.game), context.section.label())
}

fn same_panes(a: &Layout<Pane>, b: &Layout<Pane>) -> bool {
    let (a, b) = (a.values(), b.values());
    a.len() == b.len() && a.iter().all(|pane| b.contains(pane))
}

impl Presets {
    /// Stored in `data.sqlite` (earlier versions wrote `layout-presets.toml`).
    pub fn load() -> Result<Self> {
        veyveytool_storage::global()?.load_list(&veyveytool_storage::LAYOUT_PRESETS)
    }

    /// Blocks on the database; call it off the UI thread.
    pub fn save(&self) -> Result<()> {
        veyveytool_storage::global()?.save_list(&veyveytool_storage::LAYOUT_PRESETS, self)
    }

    pub fn for_context(&self, context: Context) -> impl Iterator<Item = &Preset> {
        let key = key(context);
        self.entries.iter().filter(move |p| p.key == key)
    }

    /// Save `layout` under `name`, replacing a preset with the same name.
    pub fn store(&mut self, context: Context, name: &str, layout: Layout<Pane>) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 40,
            "Name the layout with 1–40 characters"
        );
        let key = key(context);
        self.entries.retain(|p| !(p.key == key && p.name == name));
        self.entries.push(Preset {
            key,
            name: name.into(),
            layout,
        });
        Ok(())
    }

    pub fn remove(&mut self, context: Context, name: &str) {
        let key = key(context);
        self.entries.retain(|p| !(p.key == key && p.name == name));
    }

    /// A layout preset usable for `current`, or an explanation why not.
    pub fn resolve(
        &self,
        context: Context,
        name: &str,
        current: &Layout<Pane>,
    ) -> Result<Layout<Pane>> {
        let preset = self
            .for_context(context)
            .find(|p| p.name == name)
            .ok_or_else(|| anyhow::anyhow!("Layout “{name}” no longer exists"))?;
        ensure!(
            same_panes(&preset.layout, current),
            "“{name}” uses different panes; dock popped-out panes first"
        );
        let mut layout = preset.layout.clone();
        layout.normalize();
        Ok(layout)
    }

    pub fn export(context: Context, name: &str, layout: &Layout<Pane>) -> Result<String> {
        share::encode(
            KIND,
            &Preset {
                key: key(context),
                name: name.into(),
                layout: layout.clone(),
            },
        )
    }

    /// Import a shared layout for `context`; returns its name.
    pub fn import(
        &mut self,
        context: Context,
        code: &str,
        current: &Layout<Pane>,
    ) -> Result<String> {
        let preset: Preset = share::decode(KIND, code)?;
        ensure!(
            preset.key == key(context),
            "That layout is for {}, not {}",
            preset.key,
            key(context)
        );
        ensure!(
            same_panes(&preset.layout, current),
            "That layout uses different panes than this feature"
        );
        let name = preset.name.clone();
        self.store(context, &name, preset.layout)?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Section, workspace::Feature};
    use gubtool_bindings::Game;

    #[test]
    fn presets_store_resolve_and_share() {
        let context = Context {
            game: Game::EldenRing,
            section: Section::Player,
        };
        let layout = Feature::new(context).default_layout();
        let mut presets = Presets::default();
        presets.store(context, "Speedrun", layout.clone()).unwrap();
        assert!(presets.resolve(context, "Speedrun", &layout).is_ok());
        let code = Presets::export(context, "Shared", &layout).unwrap();
        let mut friend = Presets::default();
        assert_eq!(friend.import(context, &code, &layout).unwrap(), "Shared");
        let other = Context {
            section: Section::Target,
            ..context
        };
        assert!(
            friend
                .import(other, &code, &Feature::new(other).default_layout())
                .is_err()
        );
        presets.remove(context, "Speedrun");
        assert_eq!(presets.for_context(context).count(), 0);
    }
}
