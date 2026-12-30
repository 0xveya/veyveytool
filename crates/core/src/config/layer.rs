//! Settings that are on top of what the files say, like those of `init.lua`.
//! They count when settings are read, and aren't written into the files.
use anyhow::{Context as _, Result};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock, PoisonError, RwLock},
};
use toml::{Table, Value};

/// The parts settings are in are called like their files, without `.toml`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    parts: BTreeMap<String, Table>,
    /// Where each value was set, by its path.
    places: BTreeMap<String, String>,
}

impl Layer {
    /// Sets what's at the end of `path`, which starts with the part.
    pub fn set(&mut self, path: &[String], value: Value, place: String) {
        let [part, folders @ .., name] = path else {
            return;
        };
        let mut table = self.parts.entry(part.clone()).or_default();
        for folder in folders {
            let entry = table.entry(folder.clone());
            let entry = entry.or_insert_with(|| Value::Table(Table::new()));
            if !entry.is_table() {
                *entry = Value::Table(Table::new());
            }
            let Value::Table(inner) = entry else {
                return;
            };
            table = inner;
        }
        table.insert(name.clone(), value);
        self.places.insert(path.join("."), place);
    }

    /// Leaves out what's at `path`, and says whether something was.
    pub fn remove(&mut self, path: &[String]) -> bool {
        let shown = path.join(".");
        let inside = format!("{shown}.");
        self.places
            .retain(|place, _| *place != shown && !place.starts_with(&inside));
        let [part, folders @ .., name] = path else {
            return false;
        };
        let mut table = self.parts.get_mut(part);
        for folder in folders {
            table = table.and_then(|table| table.get_mut(folder)?.as_table_mut());
        }
        table.is_some_and(|table| table.remove(name).is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn part(&self, name: &str) -> Option<&Table> {
        self.parts.get(name)
    }

    /// Where the value at `path` was set, or one it's in or that's in it.
    pub fn place(&self, path: &str) -> Option<&str> {
        let inside = format!("{path}.");
        let mut after = self.places.range(inside.clone()..);
        if let Some((_, place)) = after.next().filter(|(at, _)| at.starts_with(&inside)) {
            return Some(place);
        }
        let mut path = path;
        loop {
            if let Some(place) = self.places.get(path) {
                return Some(place);
            }
            path = path.rsplit_once('.')?.0;
        }
    }

    /// The parts that aren't the same in `other`.
    pub fn changed(&self, other: &Self) -> Vec<String> {
        let names = self.parts.keys().chain(other.parts.keys());
        let mut names: Vec<_> = names
            .filter(|name| self.part(name) != other.part(name))
            .cloned()
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// `value` with what's set here. It stays as it is if that doesn't fit.
    pub fn over<T: Serialize + DeserializeOwned>(&self, part: &str, value: T) -> T {
        let Some(set) = self.part(part) else {
            return value;
        };
        let with = || {
            let mut table = Table::try_from(&value).ok()?;
            merge(&mut table, set);
            T::deserialize(Value::Table(table)).ok()
        };
        with().unwrap_or(value)
    }

    /// Where something was set that isn't the same in `value`.
    pub fn against<T: Serialize + DeserializeOwned>(&self, part: &str, value: &T) -> Option<&str> {
        let set = self.part(part)?;
        let now = Table::try_from(value).ok()?;
        let mut both = now.clone();
        merge(&mut both, set);
        // Written the way `value` is, however it says it here.
        let both = Table::try_from(T::deserialize(Value::Table(both)).ok()?).ok()?;
        self.place(&different(part.to_owned(), &now, &both)?)
    }

    /// `value` with what `stored` has in the places that are set here.
    pub fn without<T: Serialize + DeserializeOwned>(
        &self,
        part: &str,
        value: T,
        stored: &T,
    ) -> Result<T> {
        let Some(set) = self.part(part) else {
            return Ok(value);
        };
        let mut table = Table::try_from(&value)?;
        restore(&mut table, set, &Table::try_from(stored)?);
        T::deserialize(Value::Table(table)).context("Leave out what isn't kept")
    }
}

/// The path of the first value in `new` that `old` doesn't have.
fn different(path: String, old: &Table, new: &Table) -> Option<String> {
    new.iter().find_map(|(name, new)| {
        let path = format!("{path}.{name}");
        match (old.get(name), new) {
            (Some(old), new) if old == new => None,
            (Some(Value::Table(old)), Value::Table(new)) => different(path, old, new),
            _ => Some(path),
        }
    })
}

/// Puts `set` on top. Tables are gone through, everything else is replaced.
pub fn merge(table: &mut Table, set: &Table) {
    for (name, value) in set {
        match (table.get_mut(name), value) {
            (Some(Value::Table(inner)), Value::Table(set)) => merge(inner, set),
            _ => {
                table.insert(name.clone(), value.clone());
            }
        }
    }
}

/// Puts back what `stored` has for everything in `set`.
pub(super) fn restore(table: &mut Table, set: &Table, stored: &Table) {
    for (name, value) in set {
        if let Value::Table(set) = value
            && let Some(Value::Table(inner)) = table.get_mut(name)
        {
            let nothing = Table::new();
            let before = stored.get(name).and_then(Value::as_table);
            restore(inner, set, before.unwrap_or(&nothing));
            if inner.is_empty() && before.is_none() {
                table.remove(name);
            }
            continue;
        }
        match stored.get(name) {
            Some(before) => table.insert(name.clone(), before.clone()),
            None => table.remove(name),
        };
    }
}

static LAYER: RwLock<Option<Arc<Layer>>> = RwLock::new(None);
static SOURCE: OnceLock<fn() -> Layer> = OnceLock::new();

/// What makes the layer when settings are read for the first time, unless
/// [`set_layer`] comes before.
pub fn read_layer_with(source: fn() -> Layer) {
    let _ = SOURCE.set(source);
}

pub fn set_layer(layer: Layer) {
    *LAYER.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(layer));
}

pub fn layer() -> Arc<Layer> {
    if let Some(layer) = &*LAYER.read().unwrap_or_else(PoisonError::into_inner) {
        return layer.clone();
    }
    let new = Arc::new(SOURCE.get().map_or_else(Layer::default, |source| source()));
    let mut layer = LAYER.write().unwrap_or_else(PoisonError::into_inner);
    layer.get_or_insert(new).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Table {
        toml::from_str(text).unwrap()
    }

    fn layer(values: &[(&str, Value)]) -> Layer {
        let mut layer = Layer::default();
        for (line, (path, value)) in values.iter().enumerate() {
            let path: Vec<_> = path.split('.').map(str::to_owned).collect();
            layer.set(&path, value.clone(), format!("init.lua:{}", line + 1));
        }
        layer
    }

    #[test]
    fn what_is_set_covers_the_file_and_stays_out_of_it() {
        let layer = layer(&[
            ("look.colors.hit", "red".into()),
            ("look.columns", vec!["time"].into()),
            ("look.new.one", 1.into()),
        ]);
        let file = table("rows = 2\ncolumns = ['hits', 'best']\n[colors]\nhit = 'blue'\nrow = 'x'");
        let mut now = file.clone();
        merge(&mut now, layer.part("look").unwrap());
        assert_eq!(
            now,
            table(
                "rows = 2\ncolumns = ['time']\nnew = { one = 1 }\n[colors]\nhit = 'red'\nrow = 'x'"
            )
        );
        // Something else is changed, and the file gets only that.
        now.insert("rows".into(), 3.into());
        restore(&mut now, layer.part("look").unwrap(), &file);
        assert_eq!(
            now,
            table("rows = 3\ncolumns = ['hits', 'best']\n[colors]\nhit = 'blue'\nrow = 'x'")
        );
    }

    #[test]
    fn places_are_known_for_what_is_in_a_value() {
        let layer = layer(&[("hits.apart-ms", 1.into()), ("keys.all", "x".into())]);
        assert_eq!(layer.place("hits.apart-ms"), Some("init.lua:1"));
        assert_eq!(layer.place("hits.splits"), None);
        assert_eq!(layer.place("hits"), Some("init.lua:1"));
        assert_eq!(layer.place("hit"), None);
        assert_eq!(layer.place("keys.all.quitout"), Some("init.lua:2"));
        assert_eq!(layer.changed(&Layer::default()), ["hits", "keys"]);
        assert!(layer.changed(&layer.clone()).is_empty());
        let mut less = layer.clone();
        assert!(less.remove(&["hits".into(), "apart-ms".into()]));
        assert!(!less.remove(&["hits".into(), "apart-ms".into()]));
        assert_eq!(less.place("hits.apart-ms"), None);
        assert_eq!(less.changed(&layer), ["hits"]);
    }

    #[test]
    fn a_change_of_what_is_set_is_found() {
        let layer = layer(&[
            ("size.scale", 110.into()),
            ("size.names", vec!["b", "a"].into()),
            ("size.colors.hit", "red".into()),
        ]);
        #[derive(Clone, serde::Deserialize, Serialize)]
        struct Size {
            scale: f32,
            names: std::collections::BTreeSet<String>,
            colors: BTreeMap<String, String>,
            other: bool,
        }
        let mut size = Size {
            scale: 110.,
            names: ["a", "b"].map(str::to_owned).into(),
            colors: BTreeMap::from([("hit".to_owned(), "red".to_owned())]),
            other: false,
        };
        // It says the same in other words.
        assert_eq!(layer.against("size", &size), None);
        size.other = true;
        size.colors.insert("row".into(), "blue".into());
        assert_eq!(layer.against("size", &size), None);
        size.colors.insert("hit".into(), "blue".into());
        assert_eq!(layer.against("size", &size), Some("init.lua:3"));
        size.scale = 90.;
        size.colors.clear();
        assert!(layer.against("size", &size).is_some());
        assert_eq!(layer.against("other", &size), None);
    }

    #[test]
    fn values_that_do_not_fit_change_nothing() {
        let layer = layer(&[("part.on", "maybe".into()), ("part.off", true.into())]);
        let value = BTreeMap::from([("on".to_owned(), false)]);
        assert_eq!(layer.over("part", value.clone()), value);
        assert_eq!(layer.over("other", 5), 5);
    }
}
