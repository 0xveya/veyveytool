//! How the controls on the pages look, in `looks.toml`, and passing on a look
//! together with how one's pages are arranged.
use crate::{
    config,
    controls::page_of,
    presets::{self, Page, Presets},
    share,
    workspace::Context,
};
use anyhow::{Context as _, Result, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub use veyveytool_looks::*;

pub const FILE: &str = "looks.toml";

/// What a shared look is called in its code.
pub const KIND: &str = "look";

pub fn load() -> Result<Looks> {
    config::load(FILE)
}

pub fn save(looks: &Looks) -> Result<()> {
    config::save(FILE, looks)
}

#[derive(Deserialize)]
struct Received {
    name: String,
    /// A later version may say more than this one knows.
    look: Map<String, Value>,
    #[serde(default)]
    pages: Vec<Value>,
}

/// A look somebody passed on, and what they did to their pages.
#[derive(Clone, Debug, PartialEq)]
pub struct Shared {
    pub name: String,
    pub look: Look,
    pub pages: Vec<(Context, Page)>,
}

/// What an import added.
#[derive(Clone, Debug, PartialEq)]
pub struct Added {
    pub name: String,
    /// The pages that got a layout with this name.
    pub pages: Vec<Context>,
}

impl Shared {
    fn value(&self) -> Value {
        let pages = self.pages.iter().map(|(context, (layout, page))| {
            json!({ "key": presets::key(*context), "layout": layout, "page": page })
        });
        let pages: Vec<_> = pages.collect();
        json!({ "name": self.name, "look": self.look, "pages": pages })
    }

    /// As text to pass on.
    pub fn code(&self) -> Result<String> {
        share::encode(KIND, &self.value())
    }

    /// What a file with it has in it.
    pub fn file(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.value())? + "\n")
    }

    /// Reads a code or a file. Pages and controls this version doesn't know
    /// are left out.
    pub fn read(text: &str) -> Result<Self> {
        let text = text.trim_start_matches('\u{feff}').trim();
        let received: Received = if text.starts_with('{') {
            ensure!(text.len() as u64 <= share::MAX_DECODED, "it is too long");
            serde_json::from_str(text).context("it isn't a look")?
        } else {
            share::decode(KIND, text)?
        };
        let mut pages: Vec<(Context, Page)> = Vec::new();
        for page in &received.pages {
            let Some(context) = page["key"].as_str().and_then(page_of) else {
                continue;
            };
            if pages.iter().all(|(other, _)| *other != context) {
                let page = presets::received(context, &page["layout"], &page["page"]);
                pages.push((context, page));
            }
        }
        // One that says nothing any more isn't worth a preset.
        pages.retain(|(context, page)| *page != presets::usual(*context));
        Ok(Self {
            name: share::clean_name(&received.name, NAME_LENGTH),
            look: share::known::<Look>(&received.look).checked(),
            pages,
        })
    }
}

/// Adds a look somebody passed on, and the layouts of their pages as presets
/// with its name. What is there already stays.
pub fn import(looks: &mut Looks, saved: &mut Presets, text: &str) -> Result<Added> {
    let shared = Shared::read(text)?;
    let is_taken = |name: &str| {
        looks.get(name).is_some() || (shared.pages.iter()).any(|(page, _)| saved.has(*page, name))
    };
    let name = presets::free_name(&shared.name, is_taken);
    let mut pages = Vec::new();
    for (context, page) in shared.pages {
        saved.store(context, &name, page)?;
        pages.push(context);
    }
    Ok(Added {
        name: looks.add(&name, shared.look),
        pages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        arrangement::Arrangement,
        controls::{self, Beside},
        domain::Section,
    };
    use veyveytool_games::Game;
    use veyveytool_placing::Own;

    const PLAYER: Context = Context {
        game: Game::EldenRing,
        section: Section::Player,
    };

    const BESIDE: Beside = Beside {
        values: true,
        actions: true,
    };

    fn rearranged() -> Page {
        let (layout, mut page) = presets::usual(PLAYER);
        controls::edit(PLAYER, &mut page, BESIDE, |placing, groups| {
            placing.put(groups, "no-damage", "Infinite", 0);
            placing.set_own(
                "no-damage",
                Own {
                    name: Some("Safe".into()),
                    span: 2,
                    ..Own::default()
                },
            );
        });
        (layout, page)
    }

    fn shared() -> Shared {
        Shared {
            name: "Mine".into(),
            look: Look {
                columns: 3,
                ..Look::default()
            },
            pages: vec![(PLAYER, rearranged())],
        }
    }

    #[test]
    fn a_look_and_its_pages_come_back_from_a_code_and_a_file() {
        let shared = shared();
        let code = shared.code().unwrap();
        assert!(code.starts_with("vey1-look-"));
        assert_eq!(Shared::read(&code).unwrap(), shared);
        let pasted = format!("```\n{code}\n```");
        assert_eq!(Shared::read(&pasted).unwrap(), shared);
        assert_eq!(Shared::read(&shared.file().unwrap()).unwrap(), shared);
    }

    #[test]
    fn an_import_never_writes_over_anything() {
        let (mut looks, mut saved) = (Looks::default(), Presets::default());
        let shared = shared();
        let code = shared.code().unwrap();
        // A layout with the name is as much in the way as a look.
        saved.store(PLAYER, "Mine", presets::usual(PLAYER)).unwrap();
        for name in ["Mine 2", "Mine 3"] {
            let added = import(&mut looks, &mut saved, &code).unwrap();
            let pages = vec![PLAYER];
            assert_eq!((added.name.as_str(), &added.pages), (name, &pages));
            assert_eq!(looks.get(name), Some(shared.look));
            let current = presets::usual(PLAYER);
            let page = saved.resolve(PLAYER, name, &current).unwrap();
            assert_eq!(page, rearranged());
        }
        assert_eq!(saved.entries.len(), 3);
        assert_eq!(looks.name_of(None), "Cards");
    }

    #[test]
    fn what_is_unknown_is_left_out() {
        let look = json!({
            "switch": "left", "press": "lever", "sparkles": 9, "height": 9000,
        });
        let mut page = json!({
            "key": presets::key(PLAYER),
            "layout": { "kind": "sideways" },
            "page": {
                "order": ["Infinite", 5, "x".repeat(5000), "Survive"],
                "hidden": ["Torrent"],
                "panes": ["Hologram"],
                "controls": {
                    "groups": { "Infinite": { "items": ["no-damage", "no-such-control"] } },
                    "controls": { "no-damage": { "name": "Safe", "flavor": "mint" } },
                },
            },
        });
        let pages = [
            json!({ "key": "dark-souls-9/Player", "page": {} }),
            json!({ "key": "elden-ring/Dance" }),
            page.clone(),
            page.clone(),
            json!(5),
        ];
        let value = json!({ "name": "New\n", "look": look, "pages": pages, "author": "?" });
        let read = Shared::read(&share::encode(KIND, &value).unwrap()).unwrap();
        assert_eq!(read.name, "New");
        let expected = Look {
            switch: Switch::Left,
            height: 60,
            ..Look::default()
        };
        assert_eq!(read.look, expected);
        let [(PLAYER, (layout, arranged))] = &read.pages[..] else {
            panic!("{:?}", read.pages);
        };
        assert_eq!(*layout, presets::usual(PLAYER).0);
        assert!(arranged.is_hidden("Torrent"));
        let groups = controls::groups(PLAYER, arranged, BESIDE);
        assert_eq!(&*groups[0].key, "Infinite");
        // Controls the list doesn't name are where they always were.
        let mut names = groups[0].items.iter().filter_map(|item| match item {
            controls::Shown::Control(control) => Some(&*control.name),
            _ => None,
        });
        assert!(names.any(|name| name == "Safe"));
        // A page that has nothing of its own left isn't there at all.
        page["page"] = json!({ "panes": ["Hologram"] });
        let value = json!({ "name": "New", "look": {}, "pages": [page] });
        assert!(Shared::read(&value.to_string()).unwrap().pages.is_empty());
    }

    #[test]
    fn a_page_without_any_pane_gets_them_back() {
        let hidden = |panes: &[crate::workspace::Pane]| {
            let mut page = Arrangement::default();
            for pane in panes {
                page.show_pane(*pane, false);
            }
            serde_json::to_value(page).unwrap()
        };
        let all = presets::usual(PLAYER).0.values();
        let (layout, page) = presets::received(PLAYER, &Value::Null, &hidden(&all));
        assert_eq!(
            (layout.values(), page.hidden_panes()),
            (all.clone(), &[][..])
        );
        let (layout, page) = presets::received(PLAYER, &Value::Null, &hidden(&all[..1]));
        assert_eq!(layout.values(), all[1..]);
        assert_eq!(page.hidden_panes(), &all[..1]);
    }

    #[test]
    fn nonsense_is_refused_and_changes_nothing() {
        let (mut looks, mut saved) = (Looks::default(), Presets::default());
        let code = shared().code().unwrap();
        let layout = Presets::export(PLAYER, "Layout", &presets::usual(PLAYER)).unwrap();
        let broken = [
            "",
            "nonsense",
            "{}",
            "{\"name\": 5}",
            "vey1-look-",
            &code[..code.len() / 2],
            &layout,
        ];
        for text in broken {
            assert!(import(&mut looks, &mut saved, text).is_err(), "{text}");
        }
        assert!(looks == Looks::default() && saved.entries.is_empty());
    }
}
