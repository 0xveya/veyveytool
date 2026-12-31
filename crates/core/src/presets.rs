//! Named, shareable pane layouts per game feature.

use crate::{
    arrangement::Arrangement,
    controls::page_of,
    layout::Layout,
    route::game_id,
    share,
    workspace::{Context, Feature, Pane},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const KIND: &str = "layout";
/// Names have at most this many characters.
const NAME_LENGTH: usize = 40;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub key: String,
    pub name: String,
    pub layout: Layout<Pane>,
    /// The order of its groups, and what is hidden.
    #[serde(default)]
    pub page: Arrangement,
}

/// A layout somebody passed on.
#[derive(Deserialize)]
struct Received {
    key: String,
    name: String,
    layout: Layout<Pane>,
    /// A later version may say more than this one knows.
    #[serde(default)]
    page: Value,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Presets {
    #[serde(default)]
    pub entries: Vec<Preset>,
}

pub fn key(context: Context) -> String {
    format!("{}/{}", game_id(context.game), context.section.label())
}

/// A layout with what else was rearranged.
pub type Page = (Layout<Pane>, Arrangement);

/// Whether both have the same panes, shown or hidden.
pub fn same_panes((a, page): &Page, (b, other): &Page) -> bool {
    let all = |layout: &Layout<Pane>, page: &Arrangement| {
        let mut panes = layout.values();
        panes.extend(page.hidden_panes());
        panes.sort_by_key(|pane| format!("{pane:?}"));
        panes
    };
    all(a, page) == all(b, other)
}

/// A page as it comes.
pub fn usual(context: Context) -> Page {
    let layout = Feature::new(context).default_layout();
    (layout, Arrangement::default())
}

/// A page somebody passed on. Without a layout that goes with the page, its
/// panes are where they usually are.
pub fn received(context: Context, layout: &Value, page: &Value) -> Page {
    let usual = usual(context);
    let mut page = Arrangement::received(page, context, &usual.0.values());
    let layout = Layout::<Pane>::deserialize(layout).ok();
    if let Some(mut layout) = layout.filter(|layout| layout.validate().is_ok()) {
        layout.normalize();
        let page = (layout, page.clone());
        if same_panes(&page, &usual) {
            return page;
        }
    }
    if let Some(layout) = Feature::new(context).default_without(page.hidden_panes()) {
        return (layout, page);
    }
    // One without any pane would have no way back.
    for pane in page.hidden_panes().to_vec() {
        page.show_pane(pane, true);
    }
    (usual.0, page)
}

/// `name`, or with a number after it if that's taken. Names stay short enough
/// for a preset.
pub fn free_name(name: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let name = match share::clean_name(name, NAME_LENGTH) {
        name if name.is_empty() => "Shared".to_owned(),
        name => name,
    };
    if !is_taken(&name) {
        return name;
    }
    let mut numbered = (2..).map(|count: usize| {
        let count = format!(" {count}");
        let start = share::clean_name(&name, NAME_LENGTH - count.len());
        start + &count
    });
    numbered.find(|name| !is_taken(name)).unwrap_or_default()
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

    /// Save `page` under `name`, replacing a preset with the same name.
    pub fn store(&mut self, context: Context, name: &str, page: Page) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= NAME_LENGTH,
            "Name the layout with 1–40 characters"
        );
        let key = key(context);
        self.entries.retain(|p| !(p.key == key && p.name == name));
        self.entries.push(Preset {
            key,
            name: name.into(),
            layout: page.0,
            page: page.1,
        });
        Ok(())
    }

    pub fn has(&self, context: Context, name: &str) -> bool {
        self.for_context(context).any(|preset| preset.name == name)
    }

    /// The pages with controls that have a preset with this name.
    pub fn pages_named(&self, name: &str) -> Vec<Context> {
        let named = self.entries.iter().filter(|preset| preset.name == name);
        named.filter_map(|preset| page_of(&preset.key)).collect()
    }

    /// Gives every preset with a name another one, unless its page has one
    /// that is called that.
    pub fn rename(&mut self, name: &str, new: &str) {
        for page in self.pages_named(name) {
            if self.has(page, new) {
                continue;
            }
            let key = key(page);
            let mut named = self.entries.iter_mut();
            if let Some(preset) = named.find(|p| p.key == key && p.name == name) {
                new.clone_into(&mut preset.name);
            }
        }
    }

    /// Keeps how a page is, unless a preset is the same.
    pub fn keep(&mut self, context: Context, name: &str, page: Page) -> Result<()> {
        let is_kept = |preset: &Preset| (&preset.layout, &preset.page) == (&page.0, &page.1);
        if page == usual(context) || self.for_context(context).any(is_kept) {
            return Ok(());
        }
        let name = free_name(name, |name| self.has(context, name));
        self.store(context, &name, page)
    }

    pub fn remove(&mut self, context: Context, name: &str) {
        let key = key(context);
        self.entries.retain(|p| !(p.key == key && p.name == name));
    }

    /// A layout preset usable for `current`, or an explanation why not.
    pub fn resolve(&self, context: Context, name: &str, current: &Page) -> Result<Page> {
        let preset = self
            .for_context(context)
            .find(|p| p.name == name)
            .ok_or_else(|| anyhow::anyhow!("Layout “{name}” no longer exists"))?;
        let mut page = (preset.layout.clone(), preset.page.clone());
        ensure!(
            same_panes(&page, current),
            "“{name}” uses different panes; dock popped-out panes first"
        );
        page.0.normalize();
        Ok(page)
    }

    pub fn export(context: Context, name: &str, page: &Page) -> Result<String> {
        share::encode(
            KIND,
            &Preset {
                key: key(context),
                name: name.into(),
                layout: page.0.clone(),
                page: page.1.clone(),
            },
        )
    }

    /// Import a shared layout for `context`; returns its name.
    pub fn import(&mut self, context: Context, code: &str, current: &Page) -> Result<String> {
        let shared: Received = share::decode(KIND, code)?;
        shared.layout.validate()?;
        ensure!(
            shared.key == key(context),
            "That layout is for {}, not {}",
            shared.key,
            key(context)
        );
        let panes = usual(context).0.values();
        let page = Arrangement::received(&shared.page, context, &panes);
        let page = (shared.layout, page);
        ensure!(
            same_panes(&page, current),
            "That layout uses different panes than this feature"
        );
        let name = free_name(&shared.name, |name| self.has(context, name));
        self.store(context, &name, page)?;
        Ok(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Section, workspace::Feature};
    use veyveytool_games::Game;

    #[test]
    fn presets_store_resolve_and_share() {
        let context = Context {
            game: Game::EldenRing,
            section: Section::Player,
        };
        let layout = (
            Feature::new(context).default_layout(),
            Arrangement::default(),
        );
        let mut presets = Presets::default();
        presets.store(context, "Speedrun", layout.clone()).unwrap();
        assert!(presets.resolve(context, "Speedrun", &layout).is_ok());
        let code = Presets::export(context, "Shared", &layout).unwrap();
        let mut friend = Presets::default();
        assert_eq!(friend.import(context, &code, &layout).unwrap(), "Shared");
        // Nothing is written over.
        assert_eq!(friend.import(context, &code, &layout).unwrap(), "Shared 2");
        assert_eq!(friend.pages_named("Shared"), [context]);
        friend.rename("Shared", "Mine");
        friend.rename("Shared 2", "Mine");
        assert!(friend.has(context, "Mine") && friend.has(context, "Shared 2"));
        let other = Context {
            section: Section::Target,
            ..context
        };
        assert!(
            friend
                .import(
                    other,
                    &code,
                    &(Feature::new(other).default_layout(), Arrangement::default())
                )
                .is_err()
        );
        // One with a hidden pane goes with a page that shows it, and back.
        let stats = Pane::Control(crate::workspace::ControlPane::Stats);
        let mut page = Arrangement::default();
        page.show_pane(stats, false);
        let less = (layout.0.clone().without(stats).unwrap(), page);
        presets.store(context, "Less", less.clone()).unwrap();
        let resolved = presets.resolve(context, "Less", &layout).unwrap();
        assert_eq!(resolved.1.hidden_panes(), [stats]);
        assert!(presets.resolve(context, "Speedrun", &less).is_ok());
        presets.remove(context, "Less");
        presets.remove(context, "Speedrun");
        assert_eq!(presets.for_context(context).count(), 0);
    }

    #[test]
    fn names_stay_short_and_are_never_the_same() {
        let long = "n".repeat(60);
        let first = free_name(&long, |_| false);
        let second = free_name(&long, |name| name == first);
        assert_eq!((first.len(), second.len()), (40, 40));
        assert!(second.ends_with("n 2"));
        assert_eq!(free_name(" \n", |_| false), "Shared");
    }
}
