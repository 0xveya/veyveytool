//! App-shaped state stored as JSON items: one row per workspace, layout
//! preset, saved pane layout or map instance. The app owns the JSON shape (it
//! serializes its own types); this crate only keys, orders and diffs it.
use super::*;
use sqlx::{Row, SqliteConnection};
use std::collections::HashSet;

/// A group of items. The names are stored, so never rename one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Collection {
    /// One custom workspace per item, keyed by its id.
    Workspace,
    /// The workspace list's own fields (id counter) under the key `state`.
    WorkspaceState,
    /// Named layout presets, keyed by [`preset_key`].
    LayoutPreset,
    /// The last layout of each Travel/Items browser, keyed by feature.
    BrowserLayout,
    /// The last pane layout of each other feature, keyed by feature.
    PaneLayout,
    /// One saved layout of a page with its own panes (Map, Camera, Bosses &
    /// AI) per item, keyed by its `key`.
    FeatureLayout,
    /// One map instance per item, keyed by its id.
    MapInstance,
    /// The map instances' own fields (active instances, id counter) under the
    /// key `state`.
    MapState,
    /// One run with its splits per item, keyed by its `key`.
    Run,
    /// What was counted in a run, keyed by the run's `key`.
    Tally,
    /// What has an icon per item, keyed by its `key`.
    Icon,
}

impl Collection {
    pub const ALL: [Self; 11] = [
        Self::Workspace,
        Self::WorkspaceState,
        Self::LayoutPreset,
        Self::BrowserLayout,
        Self::PaneLayout,
        Self::FeatureLayout,
        Self::MapInstance,
        Self::MapState,
        Self::Run,
        Self::Tally,
        Self::Icon,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Workspace => "workspace",
            Self::WorkspaceState => "workspace-state",
            Self::LayoutPreset => "layout-preset",
            Self::BrowserLayout => "browser-layout",
            Self::PaneLayout => "pane-layout",
            Self::FeatureLayout => "feature-layout",
            Self::MapInstance => "map-instance",
            Self::MapState => "map-state",
            Self::Run => "run",
            Self::Tally => "hit-tally",
            Self::Icon => "icon",
        }
    }
}

/// The key of the single item in a `*State` collection.
pub const STATE: &str = "state";

/// The item key of a layout preset: its feature key and name, unambiguous
/// whatever characters either holds.
pub fn preset_key(feature: &str, name: &str) -> String {
    serde_json::to_string(&(feature, name)).expect("strings serialize")
}

/// One stored item: a key unique in its collection and JSON data.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Item {
    pub key: String,
    pub data: String,
}

impl Item {
    pub fn new(key: impl Into<String>, value: &impl serde::Serialize) -> Result<Self> {
        Ok(Self {
            key: key.into(),
            data: serde_json::to_string(value)?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// Only its position in the list moved.
    Position,
    /// Its data changed; `moved` when its position changed here too.
    Data { moved: bool },
    /// Not stored by this process before.
    New,
}

/// Position and data of an item as this process last loaded or saved it.
pub(crate) type Known = HashMap<String, (i64, String)>;

impl Storage {
    /// The items of `collection` in their saved order.
    pub fn items(&self, collection: Collection) -> Result<Vec<Item>> {
        let mut known = self.known();
        let pool = self.pool.clone();
        let rows = self.runtime.run(async move {
            let rows = sqlx::query(
                "SELECT key, position, data FROM item WHERE collection = ? ORDER BY position, key",
            )
            .bind(collection.name())
            .fetch_all(&pool)
            .await?;
            Ok(rows
                .into_iter()
                .map(|row| {
                    (
                        row.get::<String, _>("key"),
                        row.get::<i64, _>("position"),
                        row.get::<String, _>("data"),
                    )
                })
                .collect::<Vec<_>>())
        })?;
        known.items.insert(
            collection,
            rows.iter()
                .map(|(key, position, data)| (key.clone(), (*position, data.clone())))
                .collect(),
        );
        Ok(rows
            .into_iter()
            .map(|(key, _, data)| Item { key, data })
            .collect())
    }

    /// Store `items` as the whole of `collection`, in this order: write the
    /// items that changed since this process last loaded or saved it and
    /// delete the ones it removed, in one transaction.
    ///
    /// An item this process hasn't seen stored before never replaces one that
    /// another process stored under the same key meanwhile; those keys are
    /// returned (everything else is saved) so the caller can say so.
    pub fn save_items(&self, collection: Collection, items: &[Item]) -> Result<Vec<String>> {
        let mut known = self.known();
        let previous = known
            .items
            .get(&collection)
            .with_context(|| format!("Load the {} items before saving them", collection.name()))?;
        let mut keys = HashSet::with_capacity(items.len());
        for item in items {
            anyhow::ensure!(
                keys.insert(item.key.as_str()),
                "Two {} items share the key {:?}",
                collection.name(),
                item.key
            );
            serde_json::from_str::<serde::de::IgnoredAny>(&item.data).with_context(|| {
                format!("{} item {:?} is not JSON", collection.name(), item.key)
            })?;
        }
        // Only what this process changed is written: an item that merely moved
        // gets its position updated, so another process's edit of its data
        // survives a reorder here.
        let changed: Vec<(i64, Item, Change)> = items
            .iter()
            .enumerate()
            .filter_map(|(position, item)| {
                let position = position as i64;
                let change = match previous.get(&item.key) {
                    Some((p, data)) if *data == item.data => {
                        if *p == position {
                            return None;
                        }
                        Change::Position
                    }
                    Some((p, _)) => Change::Data {
                        moved: *p != position,
                    },
                    None => Change::New,
                };
                Some((position, item.clone(), change))
            })
            .collect();
        let removed: Vec<String> = previous
            .keys()
            .filter(|key| !keys.contains(key.as_str()))
            .cloned()
            .collect();
        let mut skipped = Vec::new();
        if !changed.is_empty() || !removed.is_empty() {
            let pool = self.pool.clone();
            let name = collection.name();
            skipped = self.runtime.run(async move {
                let mut tx = pool.begin().await?;
                for key in &removed {
                    sqlx::query("DELETE FROM item WHERE collection = ? AND key = ?")
                        .bind(name)
                        .bind(key)
                        .execute(&mut *tx)
                        .await?;
                }
                let mut skipped = Vec::new();
                for (position, item, change) in changed {
                    match change {
                        Change::Position => {
                            sqlx::query(
                                "UPDATE item SET position = ? WHERE collection = ? AND key = ?",
                            )
                            .bind(position)
                            .bind(name)
                            .bind(&item.key)
                            .execute(&mut *tx)
                            .await?;
                        }
                        Change::Data { moved } => {
                            // Keep a position another process set unless this
                            // one moved the item too.
                            let sql = if moved {
                                "INSERT INTO item (collection, key, position, data) VALUES (?, ?, ?, ?)
                                 ON CONFLICT DO UPDATE SET position = excluded.position, data = excluded.data"
                            } else {
                                "INSERT INTO item (collection, key, position, data) VALUES (?, ?, ?, ?)
                                 ON CONFLICT DO UPDATE SET data = excluded.data"
                            };
                            sqlx::query(sql)
                                .bind(name)
                                .bind(&item.key)
                                .bind(position)
                                .bind(&item.data)
                                .execute(&mut *tx)
                                .await?;
                        }
                        Change::New => {
                            if !put(&mut tx, name, position, &item, false).await? {
                                skipped.push(item.key);
                            }
                        }
                    }
                }
                tx.commit()
                    .await
                    .with_context(|| format!("Save {name} items"))?;
                Ok(skipped)
            })?;
        }
        known.items.insert(
            collection,
            items
                .iter()
                .enumerate()
                .filter(|(_, item)| !skipped.contains(&item.key))
                .map(|(position, item)| (item.key.clone(), (position as i64, item.data.clone())))
                .collect(),
        );
        Ok(skipped)
    }
}

/// Insert an item, replacing a stored one with its key when `replace` (else
/// a stored one wins). Returns whether it was written.
pub(crate) async fn put(
    conn: &mut SqliteConnection,
    collection: &str,
    position: i64,
    item: &Item,
    replace: bool,
) -> Result<bool> {
    let sql = if replace {
        "INSERT INTO item (collection, key, position, data) VALUES (?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET position = excluded.position, data = excluded.data"
    } else {
        "INSERT INTO item (collection, key, position, data) VALUES (?, ?, ?, ?)
         ON CONFLICT DO NOTHING"
    };
    let written = sqlx::query(sql)
        .bind(collection)
        .bind(&item.key)
        .bind(position)
        .bind(&item.data)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    Ok(written > 0)
}

/// How a `{ entries = [...], ..fields }` value maps onto items: one item per
/// entry, keyed by [`ListKey`], plus one state item holding the other fields.
/// The legacy TOML files and the app's saves use the same mapping.
#[derive(Clone, Copy, Debug)]
pub struct List {
    pub entries: Collection,
    pub state: Option<Collection>,
    pub key: ListKey,
}

/// What keys a list entry.
#[derive(Clone, Copy, Debug)]
pub enum ListKey {
    /// The entry's integer `id`.
    Id,
    /// The entry's string `key`.
    Key,
    /// The entry's `key` and `name` ([`preset_key`]).
    Preset,
}

impl ListKey {
    fn of(self, entry: &serde_json::Value) -> Option<String> {
        match self {
            Self::Id => entry.get("id")?.as_u64().map(|id| id.to_string()),
            Self::Key => entry.get("key")?.as_str().map(str::to_owned),
            Self::Preset => Some(preset_key(
                entry.get("key")?.as_str()?,
                entry.get("name")?.as_str()?,
            )),
        }
    }
}

pub const WORKSPACES: List = List {
    entries: Collection::Workspace,
    state: Some(Collection::WorkspaceState),
    key: ListKey::Id,
};
pub const LAYOUT_PRESETS: List = List {
    entries: Collection::LayoutPreset,
    state: None,
    key: ListKey::Preset,
};
pub const BROWSER_LAYOUTS: List = List {
    entries: Collection::BrowserLayout,
    state: None,
    key: ListKey::Key,
};
pub const PANE_LAYOUTS: List = List {
    entries: Collection::PaneLayout,
    state: None,
    key: ListKey::Key,
};
pub const FEATURE_LAYOUTS: List = List {
    entries: Collection::FeatureLayout,
    state: None,
    key: ListKey::Key,
};
pub const RUNS: List = List {
    entries: Collection::Run,
    state: None,
    key: ListKey::Key,
};
pub const TALLIES: List = List {
    entries: Collection::Tally,
    state: None,
    key: ListKey::Key,
};
pub const ICONS: List = List {
    entries: Collection::Icon,
    state: None,
    key: ListKey::Key,
};
pub const MAP_INSTANCES: List = List {
    entries: Collection::MapInstance,
    state: Some(Collection::MapState),
    key: ListKey::Id,
};

impl List {
    /// Split `value` (an object with an `entries` list) into rows.
    pub(crate) fn split(&self, value: serde_json::Value) -> Result<(Vec<Item>, Option<Item>)> {
        let serde_json::Value::Object(mut rest) = value else {
            bail!("not a table");
        };
        let entries = match rest.remove("entries") {
            None => Vec::new(),
            Some(serde_json::Value::Array(entries)) => entries,
            Some(_) => bail!("entries is not a list"),
        };
        let mut items = Vec::with_capacity(entries.len());
        let mut keys = HashSet::with_capacity(entries.len());
        for (position, entry) in entries.into_iter().enumerate() {
            let key = self
                .key
                .of(&entry)
                .with_context(|| format!("entry {} has no usable key", position + 1))?;
            anyhow::ensure!(
                keys.insert(key.clone()),
                "two entries share the key {key:?}"
            );
            items.push(Item {
                key,
                data: serde_json::to_string(&entry)?,
            });
        }
        let state = match self.state {
            Some(_) => Some(Item {
                key: STATE.into(),
                data: serde_json::to_string(&rest)?,
            }),
            None => {
                anyhow::ensure!(
                    rest.is_empty(),
                    "unexpected fields {:?}",
                    rest.keys().collect::<Vec<_>>()
                );
                None
            }
        };
        Ok((items, state))
    }
}

impl Storage {
    /// Read a list back as `T`: `{ entries = [items...], ..state }`.
    pub fn load_list<T: serde::de::DeserializeOwned>(&self, list: &List) -> Result<T> {
        let mut value = match list.state {
            Some(state) => match self.items(state)?.into_iter().find(|i| i.key == STATE) {
                Some(item) => serde_json::from_str(&item.data)
                    .with_context(|| format!("Read the stored {}", state.name()))?,
                None => serde_json::Map::new(),
            },
            None => serde_json::Map::new(),
        };
        let entries = self
            .items(list.entries)?
            .into_iter()
            .map(|item| {
                serde_json::from_str(&item.data)
                    .with_context(|| format!("Read stored {} {:?}", list.entries.name(), item.key))
            })
            .collect::<Result<Vec<serde_json::Value>>>()?;
        value.insert("entries".into(), serde_json::Value::Array(entries));
        serde_json::from_value(serde_json::Value::Object(value))
            .with_context(|| format!("Read the stored {} list", list.entries.name()))
    }

    /// Store `value` (which serializes to `{ entries = [...], .. }`) as a
    /// list, writing only what changed. Fails, after saving the other entries,
    /// when another process stored a new entry's key first; what goes with the
    /// list isn't saved then, since it can point to that entry.
    pub fn save_list<T: serde::Serialize>(&self, list: &List, value: &T) -> Result<()> {
        let (items, state) = list.split(serde_json::to_value(value)?)?;
        let mut skipped = self.save_items(list.entries, &items)?;
        if let (Some(collection), Some(state), true) = (list.state, state, skipped.is_empty()) {
            skipped = self.save_items(collection, &[state])?;
        }
        anyhow::ensure!(
            skipped.is_empty(),
            "another veyveytool window saved {} {} first, so this one's was not saved; restart to see it",
            list.entries.name(),
            skipped.join(", ")
        );
        Ok(())
    }
}
